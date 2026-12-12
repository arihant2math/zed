//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/createFromUsage/CreateFunctionIntention.kt

use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_cargo::project::workspace::PackageOrigin;
use rover_core::import::RsImportHelper;
use rover_core::presentation::TypeRenderingExt;
use rover_core::psi::element::{AnyRsMod, PsiElement, PsiNode, RsElement, RsNode};
use rover_core::psi::ext::{
    AnyRsTraitOrImpl, PathResolveStatus, PsiElementExt, RsBlockExt, RsElementExt,
    RsElementPsiElementExt, RsFieldLookupExt, RsFunctionExt, RsGenericDeclaration,
    RsGenericDeclarationExt, RsMethodOrFieldExt, RsNamedElement, RsPathExt, RsReferenceElement,
    RsReferenceElementBase,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::extensions::{ExtensionsRsExprExt, ExtensionsRsTypeReferenceExt};
use rover_core::types::ty::{AnyRsStructOrEnumItemElement, Ty, TyKind};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsCallExpr, RsDotExpr, RsExpr, RsFunction, RsImplItem, RsMethodCall, RsPath,
    RsValueArgumentList,
};
use rover_syntax::red::{SyntaxNode, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::{Indel, TextEdit};
use smol_str::SmolStr;

use super::utils::{get_target_item_for_function_call, get_visibility};
use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use crate::framework::{
    ActionContext, CommonCodeStyleSettings, Editor, RsElementBaseIntentionAction, format_ranges,
};
use crate::utils::import::import_candidates;
use crate::utils::template::EditorExtExt;
use crate::utils::{GenericConstraints, PsiInsertionPlace};

#[derive(Debug, Clone, Copy, Default)]
pub struct CreateFunctionIntention;

/// What [`CreateFunctionIntention`] is applied to. `text` is the name of the intention shown
/// for this context.
pub struct CreateFunctionIntentionContext {
    pub name: SmolStr,
    pub place: FunctionInsertionPlace,
    pub text: String,
    pub kind: CreateFunctionIntentionContextKind,
}

pub enum CreateFunctionIntentionContextKind {
    Function {
        call_element: PsiNode<RsCallExpr>,
        module: AnyRsMod,
    },
    Method {
        call_element: PsiNode<RsMethodCall>,
        item: AnyRsStructOrEnumItemElement,
    },
}

impl CreateFunctionIntentionContext {
    pub fn call_element(&self) -> PsiNode<RsNode> {
        match &self.kind {
            CreateFunctionIntentionContextKind::Function { call_element, .. } => {
                call_element.upcast()
            }
            CreateFunctionIntentionContextKind::Method { call_element, .. } => {
                call_element.upcast()
            }
        }
    }

    pub fn is_method(&self) -> bool {
        matches!(self.kind, CreateFunctionIntentionContextKind::Method { .. })
    }

    pub fn arguments(&self, db: &RoverDb) -> Option<PsiNode<RsValueArgumentList>> {
        let arguments = match &self.kind {
            CreateFunctionIntentionContextKind::Function { call_element, .. } => {
                call_element.syntax_node(db).value_argument_list()
            }
            CreateFunctionIntentionContextKind::Method { call_element, .. } => {
                call_element.syntax_node(db).value_argument_list()
            }
        };
        arguments.map(PsiNode::new)
    }

    pub fn return_type(&self, db: &RoverDb) -> ReturnType {
        let expr = match &self.kind {
            CreateFunctionIntentionContextKind::Function { call_element, .. } => {
                call_element.cast::<RsExpr>()
            }
            CreateFunctionIntentionContextKind::Method { call_element, .. } => {
                call_element.parent_dot_expr(db).cast::<RsExpr>()
            }
        }
        .expect("invariant: calls and dot expressions are expressions");
        ReturnType::create(db, &expr)
    }

    pub fn visibility(&self, db: &RoverDb) -> String {
        match &self.kind {
            CreateFunctionIntentionContextKind::Function {
                call_element,
                module,
            } => match call_element.containing_mod(db) {
                Some(source) => get_visibility(db, module, &source).to_owned(),
                None => String::new(),
            },
            CreateFunctionIntentionContextKind::Method { call_element, item } => {
                let parent_impl = call_element.context_strict::<PsiNode<RsImplItem>>(db);
                let inside_impl_of_item = parent_impl.is_some_and(|parent_impl| {
                    parent_impl.trait_ref(db).is_none()
                        && parent_impl.type_reference(db).is_some_and(|it| {
                            match it.raw_type(db).kind() {
                                TyKind::Adt(adt) => adt.item == *item,
                                _ => false,
                            }
                        })
                });
                if inside_impl_of_item {
                    String::new()
                } else if call_element.containing_crate(db) != item.containing_crate(db) {
                    "pub ".to_owned()
                } else {
                    "pub(crate)".to_owned()
                }
            }
        }
    }

    pub fn is_async(&self, db: &RoverDb) -> bool {
        let call_element = self.call_element();
        if !call_element.is_at_least_edition_2018(db) {
            return false;
        }
        let awaited = match &self.kind {
            CreateFunctionIntentionContextKind::Function { call_element, .. } => {
                call_element.upcast()
            }
            CreateFunctionIntentionContextKind::Method { call_element, .. } => {
                call_element.parent_dot_expr(db).upcast()
            }
        };
        is_awaited(db, &awaited)
    }
}

/// Whether `expr` is the receiver of an `.await`.
fn is_awaited(db: &RoverDb, expr: &PsiNode<RsNode>) -> bool {
    expr.parent(db)
        .and_then(|parent| parent.cast::<RsDotExpr>())
        .and_then(|dot_expr| dot_expr.syntax_node(db).field_lookup())
        .is_some_and(|lookup| PsiNode::new(lookup).is_async(db))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReturnType {
    pub type_: Ty,
    pub needs_template: bool,
}

impl ReturnType {
    pub fn create(db: &RoverDb, expr: &PsiNode<RsExpr>) -> ReturnType {
        let expected = expr.expected_type(db).unwrap_or_else(Ty::unknown);

        // Show template if the type is unknown and there is something that expects the return value
        let needs_template = expected.is_unknown()
            && match expr.parent(db) {
                Some(parent) => match parent.kind() {
                    SyntaxKind::EXPR_STMT => false,
                    SyntaxKind::DOT_EXPR => {
                        let identifier = parent
                            .cast::<RsDotExpr>()
                            .and_then(|it| it.syntax_node(db).field_lookup())
                            .and_then(|it| it.identifier());
                        identifier.is_none_or(|it| it.text() != "await")
                    }
                    _ => true,
                },
                None => true,
            };
        if needs_template {
            ReturnType {
                type_: expected,
                needs_template: true,
            }
        } else {
            let type_ = if expected.is_unknown() {
                Ty::unit()
            } else {
                expected
            };
            ReturnType {
                type_,
                needs_template: false,
            }
        }
    }
}

pub enum FunctionInsertionPlace {
    In(PsiInsertionPlace),
    InNewImplIn {
        place_for_impl: PsiInsertionPlace,
        item_name: SmolStr,
        item: AnyRsStructOrEnumItemElement,
    },
}

impl RsElementBaseIntentionAction for CreateFunctionIntention {
    type Ctx = CreateFunctionIntentionContext;

    fn text(&self) -> String {
        self.family_name()
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.create.function", &[])
    }

    fn text_for(&self, ctx: &CreateFunctionIntentionContext) -> String {
        ctx.text.clone()
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<CreateFunctionIntentionContext> {
        let parent = PsiNode::new(RsNode::from(element.parent()?));
        let path = parent.context_or_self::<PsiNode<RsPath>>(db);
        let function_call = path
            .as_ref()
            .and_then(|path| path.context_strict::<PsiNode<RsCallExpr>>(db));
        if let (Some(path), Some(function_call)) = (path, function_call) {
            if !function_call.expr(db)?.is_context_of(db, &path) {
                return None;
            }
            if path.resolve_status(db) != PathResolveStatus::Unresolved {
                return None;
            }

            let target = get_target_item_for_function_call(db, &path)?;
            let name = RsReferenceElementBase::reference_name(&path, db)?;

            if let Some(module) = target.cast::<AnyRsMod>() {
                let place = FunctionInsertionPlace::In(PsiInsertionPlace::for_item_in_mod_after(
                    db,
                    &module,
                    &function_call,
                )?);
                let text = RsBundle::message("intention.name.create.function", &[&name.as_str()]);
                return Some(CreateFunctionIntentionContext {
                    name,
                    place,
                    text,
                    kind: CreateFunctionIntentionContextKind::Function {
                        call_element: function_call,
                        module,
                    },
                });
            }
            if let Some(item) = target.cast::<AnyRsStructOrEnumItemElement>() {
                let item_name = item.name(db)?;
                let place = FunctionInsertionPlace::InNewImplIn {
                    place_for_impl: PsiInsertionPlace::for_item_after(db, &item)?,
                    item_name: item_name.clone(),
                    item: item.clone(),
                };
                let text = RsBundle::message(
                    "intention.name.create.associated.function",
                    &[&item_name.as_str(), &name.as_str()],
                );
                let module = item.containing_mod(db)?;
                return Some(CreateFunctionIntentionContext {
                    name,
                    place,
                    text,
                    kind: CreateFunctionIntentionContextKind::Function {
                        call_element: function_call,
                        module,
                    },
                });
            }
            if let Some(impl_) = target.cast::<PsiNode<RsImplItem>>() {
                let place =
                    FunctionInsertionPlace::In(PsiInsertionPlace::for_trait_or_impl_member(
                        db,
                        &AnyRsTraitOrImpl::from(impl_.clone()),
                    )?);
                let text = RsBundle::message(
                    "intention.name.create.associated.function.self",
                    &[&name.as_str()],
                );
                let module = impl_.containing_mod(db)?;
                return Some(CreateFunctionIntentionContext {
                    name,
                    place,
                    text,
                    kind: CreateFunctionIntentionContextKind::Function {
                        call_element: function_call,
                        module,
                    },
                });
            }
            return None;
        }

        let method_call = parent.context_or_self::<PsiNode<RsMethodCall>>(db)?;
        if method_call
            .reference(db)
            .is_some_and(|reference| !reference.multi_resolve(db).is_empty())
        {
            return None;
        }
        if method_call.syntax_node(db).identifier().as_ref() != Some(element) {
            return None;
        }

        let name = SmolStr::new(element.text());
        let receiver_type = method_call.receiver(db).type_(db).strip_references();
        let TyKind::Adt(adt) = receiver_type.kind() else {
            return None;
        };
        let item = adt.item.clone();
        if item.containing_cargo_package(db)?.origin() != PackageOrigin::Workspace {
            return None;
        }

        let ancestor_impl = method_call
            .context_strict::<PsiNode<RsImplItem>>(db)
            .filter(|ancestor_impl| {
                ancestor_impl.trait_ref(db).is_none()
                    && ancestor_impl.type_reference(db).is_some_and(
                        |it| matches!(it.norm_type(db).kind(), TyKind::Adt(it) if it.item == item),
                    )
            });
        let place = match ancestor_impl {
            Some(ancestor_impl) => {
                FunctionInsertionPlace::In(PsiInsertionPlace::for_trait_or_impl_member(
                    db,
                    &AnyRsTraitOrImpl::from(ancestor_impl),
                )?)
            }
            None => FunctionInsertionPlace::InNewImplIn {
                place_for_impl: PsiInsertionPlace::for_item_after(db, &item)?,
                item_name: item.name(db)?,
                item: item.clone(),
            },
        };

        let text = RsBundle::message("intention.name.create.method", &[&name.as_str()]);
        Some(CreateFunctionIntentionContext {
            name,
            place,
            text,
            kind: CreateFunctionIntentionContextKind::Method {
                call_element: method_call,
                item,
            },
        })
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: CreateFunctionIntentionContext) {
        let db = ctx.db;
        let function = Self::build_callable(db, &applicable);
        let mut types = argument_types(db, &applicable);
        types.push(applicable.return_type(db).type_);

        let Some(inserted) = Self::insert_callable(ctx, &applicable, function) else {
            return;
        };
        let Some(inserted) = import_types(ctx, inserted, &types) else {
            return;
        };

        let Some(function) = inserted.function(db) else {
            return;
        };
        let Some(editor) = ctx.editor.as_deref_mut() else {
            return;
        };
        if !editor.can_run_template_for(db, &function) {
            return;
        }

        let mut to_be_replaced: Vec<PsiNode<RsNode>> = Vec::new();
        for parameter in function.raw_value_parameters(db) {
            if let Some(pat) = parameter.syntax_node(db).pat() {
                to_be_replaced.push(PsiNode::new(pat).upcast());
            }
            if let Some(type_reference) = parameter.type_reference(db) {
                to_be_replaced.push(type_reference.upcast());
            }
        }
        if applicable.return_type(db).needs_template
            && let Some(type_reference) = function
                .ret_type(db)
                .and_then(|ret_type| ret_type.type_reference(db))
        {
            to_be_replaced.push(type_reference.upcast());
        }
        if let Some(tail) = function
            .block(db)
            .and_then(|block| block.syntax_tail_stmt(db))
        {
            to_be_replaced.push(tail.upcast());
        }
        editor.build_and_run_template(db, &function, to_be_replaced, None);
    }
}

fn argument_exprs(db: &RoverDb, ctx: &CreateFunctionIntentionContext) -> Vec<PsiNode<RsExpr>> {
    ctx.arguments(db)
        .map(|arguments| {
            arguments
                .syntax_node(db)
                .expr_list()
                .map(PsiNode::new)
                .collect()
        })
        .unwrap_or_default()
}

fn argument_types(db: &RoverDb, ctx: &CreateFunctionIntentionContext) -> Vec<Ty> {
    argument_exprs(db, ctx)
        .iter()
        .map(|expr| expr.type_(db))
        .collect()
}

struct CallableConfig {
    parameters: Vec<String>,
    return_type: Ty,
    generic_constraints: GenericConstraints,
}

impl CreateFunctionIntention {
    fn build_callable(db: &RoverDb, ctx: &CreateFunctionIntentionContext) -> PsiNode<RsFunction> {
        let config = Self::get_callable_config(db, ctx);

        let generic_params = config.generic_constraints.build_type_parameters(db);
        let where_clause = config.generic_constraints.build_where_clause(db);
        let visibility = ctx.visibility(db);
        let mut parameters = config.parameters;
        if ctx.is_method() {
            parameters.insert(0, "&self".to_owned());
        }
        let return_type = if config.return_type.is_unit() {
            String::new()
        } else {
            format!(
                " -> {}",
                config.return_type.render_insertion_safe_default(db)
            )
        };
        let signature = format!(
            "fn {}{generic_params}({}){return_type}",
            ctx.name,
            parameters.join(", ")
        );
        let modifiers = [
            visibility.trim(),
            if ctx.is_async(db) { "async" } else { "" },
            &signature,
            where_clause.trim(),
        ];
        let header = modifiers
            .iter()
            .filter(|it| !it.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" ");
        let function =
            RsPsiFactory::new().create_function(&format!("{header} {{\n    {TODO_MACRO_CALL}\n}}"));
        PsiNode::new(function)
    }

    fn get_callable_config(db: &RoverDb, ctx: &CreateFunctionIntentionContext) -> CallableConfig {
        let call_element = ctx.call_element();
        let types = argument_types(db, ctx);

        let parameters = types
            .iter()
            .enumerate()
            .map(|(index, ty)| format!("p{index}: {}", ty.render_insertion_safe_default(db)))
            .collect();

        let return_type = ctx.return_type(db).type_;
        let mut constrained_types = types;
        constrained_types.push(if return_type.is_unknown() {
            Ty::unit()
        } else {
            return_type.clone()
        });
        let generic_constraints =
            GenericConstraints::create(db, &call_element).filter_by_types(db, &constrained_types);

        let generic_constraints = if ctx.is_method() {
            let params = call_element
                .context_strict::<PsiNode<RsImplItem>>(db)
                .map(|it| it.type_parameters(db))
                .unwrap_or_default();
            generic_constraints.without_types(&params)
        } else {
            generic_constraints
        };

        CallableConfig {
            parameters,
            return_type,
            generic_constraints,
        }
    }

    fn insert_callable(
        ctx: &mut ActionContext<'_>,
        applicable: &CreateFunctionIntentionContext,
        function: PsiNode<RsFunction>,
    ) -> Option<InsertedElement> {
        let db = ctx.db;
        let function = function.syntax_node(db);
        let (place, element) = match &applicable.place {
            FunctionInsertionPlace::In(place) => (place, function.syntax().clone()),
            FunctionInsertionPlace::InNewImplIn {
                place_for_impl,
                item_name,
                item,
            } => (
                place_for_impl,
                new_impl_with_function(db, item_name, item, &function)?,
            ),
        };

        let mut editor = SyntaxEditor::new(place.root());
        let file_id = editor.root().file_id()?;
        place.insert(&mut editor, element.clone());
        let edit = match editor.finish() {
            Ok(edit) => edit.text_edit,
            Err(error) => {
                tracing::error!("cannot insert a function: {error}");
                return None;
            }
        };
        let range = inserted_range(&edit, &element.text())?;
        commit(ctx, file_id, edit)?;

        let text = db.file_text(file_id)?;
        let top_level = is_top_level(&db.rust_syntax(file_id)?, range);
        let edit = spacing_edit(&text, range, top_level)?;
        let range = shift_range(&edit, range);
        commit(ctx, file_id, edit)?;

        let text = db.file_text(file_id)?;
        let settings = CodeStyleSettings::new(
            CommonCodeStyleSettings::default(),
            RsCodeStyleSettings::default(),
        );
        let model = RsFormattingModelBuilder.create_model(&db.rust_syntax(file_id)?, &settings);
        let edit = format_ranges(&*model, &text, &[range], settings.common_settings());
        let range = shift_range(&edit, range);
        commit(ctx, file_id, edit)?;

        Some(InsertedElement { file_id, range })
    }
}

const TODO_MACRO_CALL: &str = concat!("todo", "!()");

/// An element inserted into a file by the intention, identified by its range.
#[derive(Clone, Copy)]
struct InsertedElement {
    file_id: FileId,
    range: TextRange,
}

impl InsertedElement {
    /// The inserted function, or the function of the inserted impl.
    fn function(&self, db: &RoverDb) -> Option<PsiNode<RsFunction>> {
        let root = db.rust_syntax(self.file_id)?;
        let element = root.covering_element(self.range);
        let node = element.as_node().cloned().or_else(|| element.parent())?;
        let node = node.ancestors().find(|it| it.text_range() == self.range)?;
        node.descendants()
            .find_map(RsFunction::cast)
            .map(PsiNode::new)
    }
}

/// `impl Name<..> { function }` for the type parameters and the where clause of `item`.
fn new_impl_with_function(
    db: &RoverDb,
    name: &str,
    item: &AnyRsStructOrEnumItemElement,
    function: &RsFunction,
) -> Option<SyntaxNode> {
    let factory = RsPsiFactory::new();
    let type_parameter_list = item.type_parameter_list(db).map(|it| it.syntax_node(db));
    let where_clause = item.where_clause(db).map(|it| it.syntax_node(db));
    let impl_ = factory.create_inherent_impl_item(
        name,
        type_parameter_list.as_ref(),
        where_clause.as_ref(),
    );
    let members = impl_.members()?;
    let rbrace = members.rbrace()?;

    let mut editor = SyntaxEditor::new(impl_.syntax().clone());
    for element in members.syntax().children_with_tokens() {
        if element.kind() == SyntaxKind::WHITE_SPACE.raw() {
            editor.delete(element);
        }
    }
    editor.insert_all_before(
        rbrace,
        vec![
            factory.create_newline().into(),
            function.syntax().clone().into(),
            factory.create_newline().into(),
        ],
    );
    let edit = editor.finish().ok()?;
    edit.new_root
        .descendants()
        .find_map(RsImplItem::cast)
        .map(|it| it.syntax().clone())
}

fn commit(ctx: &mut ActionContext<'_>, file_id: FileId, edit: TextEdit) -> Option<()> {
    if edit.is_empty() {
        return Some(());
    }
    let result = ctx
        .transaction
        .add_file_edit(file_id, edit)
        .map_err(Into::into)
        .and_then(|()| ctx.commit());
    if let Err(error) = result {
        tracing::error!("cannot create a function: {error}");
        return None;
    }
    Some(())
}

/// Where `text` ends up after applying `edit`, if it is a part of the text inserted by `edit`.
fn inserted_range(edit: &TextEdit, text: &str) -> Option<TextRange> {
    let mut shift = 0i64;
    for indel in edit {
        if let Some(position) = indel.insert.find(text) {
            let start = i64::from(u32::from(indel.delete.start())) + shift + position as i64;
            return Some(TextRange::at(
                TextSize::new(u32::try_from(start).ok()?),
                TextSize::of(text),
            ));
        }
        shift += i64::from(u32::from(TextSize::of(&indel.insert)))
            - i64::from(u32::from(indel.delete.len()));
    }
    None
}

/// Where `range` ends up after applying `edit` which does not replace the text at its bounds,
/// but may insert text before the range and change whitespace around it and inside of it.
fn shift_range(edit: &TextEdit, range: TextRange) -> TextRange {
    let delta = |indel: &Indel| {
        i64::from(u32::from(TextSize::of(&indel.insert))) - i64::from(u32::from(indel.delete.len()))
    };
    let mut start = i64::from(u32::from(range.start()));
    let mut len = i64::from(u32::from(range.len()));
    for indel in edit {
        if indel.delete.end() <= range.start() {
            start += delta(indel);
        } else if indel.delete.start() >= range.start()
            && indel.delete.start() < range.end()
            && indel.delete.end() <= range.end()
        {
            len += delta(indel);
        }
    }
    TextRange::at(
        TextSize::new(u32::try_from(start).unwrap_or_default()),
        TextSize::new(u32::try_from(len).unwrap_or_default()),
    )
}

/// Whether the item at `range` is an item of a module rather than of a block or an impl.
fn is_top_level(root: &SyntaxNode, range: TextRange) -> bool {
    let element = root.covering_element(range);
    let Some(node) = element.as_node().cloned().or_else(|| element.parent()) else {
        return false;
    };
    node.ancestors()
        .find(|it| it.text_range() == range)
        .and_then(|it| it.parent())
        .is_some_and(|parent| AnyRsMod::can_cast(parent.kind()))
}

/// Puts the item at `range` on its own lines. Module items are separated from the neighbouring
/// items with blank lines, other items with line breaks. Existing line breaks are kept, and so
/// is the end of the file.
fn spacing_edit(text: &str, range: TextRange, top_level: bool) -> Option<TextEdit> {
    const WHITESPACE: [char; 4] = [' ', '\t', '\n', '\r'];
    let start = usize::from(range.start());
    let end = usize::from(range.end());
    let line_feeds = |whitespace: &str, min: usize| whitespace.matches('\n').count().max(min);
    let mut indels = Vec::new();

    let before = text[..start].trim_end_matches(WHITESPACE);
    let min_before = match before {
        "" => 0,
        _ if before.ends_with('{') || !top_level => 1,
        _ => 2,
    };
    let before_range = TextRange::new(TextSize::of(before), range.start());
    let newlines_before = line_feeds(&text[before.len()..start], min_before);
    indels.push(Indel::replace(before_range, "\n".repeat(newlines_before)));

    let after = text[end..].trim_start_matches(WHITESPACE);
    if !after.is_empty() {
        let min_after = if after.starts_with('}') || !top_level {
            1
        } else {
            2
        };
        let after_range = TextRange::new(range.end(), TextSize::of(text) - TextSize::of(after));
        let newlines_after = line_feeds(&text[end..text.len() - after.len()], min_after);
        indels.push(Indel::replace(after_range, "\n".repeat(newlines_after)));
    }
    TextEdit::from_indels(indels).ok()
}

/// Imports the items the `types` refer to to the module of the inserted function.
fn import_types(
    ctx: &mut ActionContext<'_>,
    inserted: InsertedElement,
    types: &[Ty],
) -> Option<InsertedElement> {
    let db = ctx.db;
    let function = inserted.function(db)?;
    let mut candidates = Vec::new();
    RsImportHelper::import_type_references_from_tys(
        db,
        &function,
        types,
        true,
        true,
        &mut |candidate| candidates.push(candidate.clone()),
    );
    let mut editor = SyntaxEditor::new(db.rust_syntax(inserted.file_id)?);
    import_candidates(db, &mut editor, &candidates, &function);
    let edit = match editor.finish() {
        Ok(edit) => edit.text_edit,
        Err(error) => {
            tracing::error!("cannot import types: {error}");
            return None;
        }
    };
    let range = shift_range(&edit, inserted.range);
    commit(ctx, inserted.file_id, edit)?;
    Some(InsertedElement { range, ..inserted })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(start: u32, end: u32) -> TextRange {
        TextRange::new(TextSize::new(start), TextSize::new(end))
    }

    #[test]
    fn inserted_range_accounts_for_previous_indels() {
        let edit = TextEdit::from_indels(vec![
            Indel::insert(TextSize::new(0), "use a;\n"),
            Indel::insert(TextSize::new(10), "\nfn foo() {}"),
        ])
        .unwrap();
        assert_eq!(inserted_range(&edit, "fn foo() {}"), Some(range(18, 29)));
        assert_eq!(inserted_range(&edit, "fn bar() {}"), None);
    }

    #[test]
    fn spacing_separates_items_with_blank_lines() {
        let text = "fn a() {}fn foo() {}fn b() {}";
        let edit = spacing_edit(text, range(9, 20), true).unwrap();
        assert_eq!(edit.apply(text), "fn a() {}\n\nfn foo() {}\n\nfn b() {}");
    }

    #[test]
    fn spacing_separates_members_with_line_breaks() {
        let text = "fn a() {}fn foo() {}\n\nfn b() {}";
        let edit = spacing_edit(text, range(9, 20), false).unwrap();
        assert_eq!(edit.apply(text), "fn a() {}\nfn foo() {}\n\nfn b() {}");
    }

    #[test]
    fn spacing_at_block_bounds() {
        let text = "impl S {\n    fn foo() {}}";
        let edit = spacing_edit(text, range(13, 24), false).unwrap();
        assert_eq!(edit.apply(text), "impl S {\nfn foo() {}\n}");

        let text = "fn a() {}\nfn foo() {}";
        let edit = spacing_edit(text, range(10, 21), true).unwrap();
        assert_eq!(edit.apply(text), "fn a() {}\n\nfn foo() {}");
    }

    #[test]
    fn shift_range_follows_edits() {
        let text = "fn a() {}\n\nfn   foo() {}\n";
        let edit = TextEdit::from_indels(vec![
            Indel::insert(TextSize::new(0), "use a;\n"),
            Indel::replace(range(13, 16), " "),
        ])
        .unwrap();
        assert_eq!(shift_range(&edit, range(11, 24)), range(18, 29));
        assert_eq!(edit.apply(text), "use a;\nfn a() {}\n\nfn foo() {}\n");
    }
}
