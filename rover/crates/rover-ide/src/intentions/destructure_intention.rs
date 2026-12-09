//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/DestructureIntention.kt

use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::text::TextSize;
use rover_core::import::RsImportHelper;
use rover_core::presentation::type_rendering::TypeRenderingExt;
use rover_core::psi::element::{AnyRsElement, AnyRsMod, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{RsElementExt, RsFieldsOwnerExt, RsNamedElement, RsStructItemExt};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::extensions::ExtensionsRsPatBindingExt;
use rover_core::types::ty::ty::AnyRsStructOrEnumItemElement;
use rover_core::types::ty::{Ty, TyAdt, TyKind, TyTuple};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsBlock, RsDotExpr, RsFunction, RsPatBinding, RsPatIdent, RsPatStruct, RsPath, RsPathExpr,
    RsStructItem,
};
use rover_syntax::literal::unescape_identifier;
use rover_syntax::red::{SyntaxNode, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;
use rustc_hash::{FxHashMap, FxHashSet};

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;
use crate::utils::import::ImportUtilsImportCandidateExt;
use crate::utils::template::editor_ext::EditorExtExt;

/// Replaces a binding of a struct or tuple type with a destructuring pattern and its field
/// accesses with the new bindings.
#[derive(Debug, Clone, Copy, Default)]
pub struct DestructureIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DestructureIntentionContext {
    pub pat_ident: PsiNode<RsPatIdent>,
    pub kind: DestructureIntentionContextKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DestructureIntentionContextKind {
    Struct {
        struct_: PsiNode<RsStructItem>,
        type_: TyAdt,
    },
    Tuple {
        tuple: TyTuple,
    },
}

impl RsElementBaseIntentionAction for DestructureIntention {
    type Ctx = DestructureIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.use.destructuring.declaration", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<DestructureIntentionContext> {
        let pat_ident = PsiNode::new(element.parent_ancestors().find_map(RsPatIdent::cast)?);
        let pat_binding = PsiNode::new(pat_ident.syntax_node(db).pat_binding()?);
        let ty = pat_binding.type_(db);
        match ty.kind() {
            TyKind::Adt(type_) => {
                let AnyRsStructOrEnumItemElement::StructItem(struct_) = &type_.item else {
                    return None;
                };
                let mod_ = pat_ident.context_strict::<AnyRsMod>(db)?;
                if !struct_.can_be_instantiated_in(db, &mod_) {
                    return None;
                }
                Some(DestructureIntentionContext {
                    pat_ident,
                    kind: DestructureIntentionContextKind::Struct {
                        struct_: struct_.clone(),
                        type_: type_.clone(),
                    },
                })
            }
            TyKind::Tuple(tuple) => Some(DestructureIntentionContext {
                pat_ident,
                kind: DestructureIntentionContextKind::Tuple {
                    tuple: tuple.clone(),
                },
            }),
            _ => None,
        }
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: DestructureIntentionContext) {
        let db = ctx.db;
        let pat_ident = applicable.pat_ident.syntax(db);
        let Some(file_id) = pat_ident.file_id() else {
            return;
        };
        let Some(pat_binding) = RsPatIdent::cast(pat_ident.clone())
            .and_then(|it| it.pat_binding())
            .map(PsiNode::new)
        else {
            return;
        };
        let factory = RsPsiFactory::new();
        let usages: Vec<PsiNode<RsPath>> = search_local_references(db, &pat_binding)
            .iter()
            .filter(|usage| usage.tree_id() == applicable.pat_ident.tree_id())
            .filter_map(|usage| PsiNode::from_psi_node(usage.psi()))
            .collect();

        let mut bindings = Self::find_bindings(db, &usages, &pat_binding);

        let mut editor = SyntaxEditor::new(pat_ident.clone());
        let (new_pat_kind, replace_context) =
            Self::create_destructured_pat(db, &mut editor, &applicable, &factory, &mut bindings);

        if let DestructureIntentionContextKind::Struct { type_, .. } = &applicable.kind {
            let ty = Ty::new(TyKind::Adt(type_.clone()));
            RsImportHelper::import_type_references_from_ty(
                db,
                &applicable.pat_ident,
                &ty,
                true,
                true,
                &mut |candidate| candidate.import(db, &mut editor, &applicable.pat_ident),
            );
        }

        match &replace_context {
            ReplaceContext::Tuple {
                field_count,
                field_names,
                struct_name,
            } => replace_tuple_usages(
                db,
                &mut editor,
                &factory,
                *field_count,
                field_names,
                struct_name.as_deref(),
                &usages,
            ),
            ReplaceContext::Struct {
                struct_,
                field_names,
            } => replace_struct_usages(db, &mut editor, &factory, struct_, field_names, &usages),
        }

        let edit = match editor.finish() {
            Ok(edit) => edit,
            Err(error) => {
                tracing::error!("invalid destructuring edit: {error}");
                return;
            }
        };
        let new_pat_start = edit
            .text_edit
            .apply_to_offset(pat_ident.text_range().start());
        if let Err(error) = ctx.transaction.add_file_edit(file_id, edit.text_edit) {
            tracing::error!("invalid destructuring edit: {error}");
            return;
        }

        let Some(new_pat_start) = new_pat_start else {
            return;
        };
        if ctx.editor.is_none() {
            return;
        }
        if let Err(error) = ctx.commit() {
            tracing::error!("cannot commit destructuring edit: {error}");
            return;
        }
        let Some(new_pat) = find_destructured_pat(db, file_id, new_pat_start, new_pat_kind) else {
            return;
        };
        let to_rename = bindings_to_rename(&new_pat);
        if to_rename.is_empty() {
            return;
        }
        let Some(context) = AnyRsElement::from_psi_node(PsiNode::new(RsNode::from(new_pat))) else {
            return;
        };
        Self::rename_new_bindings(ctx, &context, &to_rename);
    }
}

impl DestructureIntention {
    /// The names of all bindings visible at any of `usages`, except the destructured binding.
    fn find_bindings(
        db: &RoverDb,
        usages: &[PsiNode<RsPath>],
        pat_binding: &PsiNode<RsPatBinding>,
    ) -> FxHashSet<String> {
        let mut bindings = FxHashSet::default();
        for usage in usages {
            bindings.extend(usage.get_all_visible_bindings(db));
        }
        if let Some(identifier) = pat_binding.syntax_node(db).identifier() {
            bindings.remove(identifier.text());
        }
        bindings
    }

    /// Records the replacement of the destructured pattern by its destructuring pattern, with
    /// freshly allocated names for the fields. Returns the kind of the new pattern.
    fn create_destructured_pat(
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        applicable: &DestructureIntentionContext,
        factory: &RsPsiFactory,
        bindings: &mut FxHashSet<String>,
    ) -> (SyntaxKind, ReplaceContext) {
        let pat_ident = applicable.pat_ident.syntax(db);
        match &applicable.kind {
            DestructureIntentionContextKind::Struct { struct_, type_ } => {
                let ty = Ty::new(TyKind::Adt(type_.clone()));
                let type_name = ty.render(
                    db,
                    None,
                    usize::MAX,
                    "<unknown>",
                    "<anonymous>",
                    "'<unknown>",
                    "<unknown>",
                    "{integer}",
                    "{float}",
                    &FxHashSet::default(),
                    false,
                    false,
                    true,
                    true,
                );
                let struct_item = struct_.syntax_node(db);

                if struct_.is_tuple_struct(db) {
                    let new_pat = factory
                        .create_pat_tuple_struct_rs_struct_item(&struct_item, Some(&type_name));
                    let field_count = struct_.positional_fields(db).len();
                    let field_names = allocate_tuple_field_names(
                        editor,
                        factory,
                        bindings,
                        new_pat.syntax(),
                        field_count,
                    );
                    editor.replace(pat_ident, new_pat.syntax().clone());
                    (
                        SyntaxKind::PAT_TUPLE_STRUCT,
                        ReplaceContext::Tuple {
                            field_count,
                            field_names,
                            struct_name: struct_.name(db).map(|name| name.to_string()),
                        },
                    )
                } else {
                    let new_pat =
                        factory.create_pat_struct_rs_struct_item(&struct_item, Some(&type_name));
                    let field_names_list: Vec<String> = struct_
                        .block_fields(db)
                        .map(|fields| fields.named_field_decl_list(db))
                        .unwrap_or_default()
                        .iter()
                        .filter_map(|field| field.name(db))
                        .map(|name| name.to_string())
                        .collect();
                    let field_names = allocate_struct_field_names(
                        editor,
                        factory,
                        bindings,
                        &new_pat,
                        &field_names_list,
                    );
                    editor.replace(pat_ident, new_pat.syntax().clone());
                    (
                        SyntaxKind::PAT_STRUCT,
                        ReplaceContext::Struct {
                            struct_: struct_.clone(),
                            field_names,
                        },
                    )
                }
            }
            DestructureIntentionContextKind::Tuple { tuple } => {
                let field_count = tuple.types.len();
                let new_pat = factory.create_pat_tuple(field_count);
                let field_names = allocate_tuple_field_names(
                    editor,
                    factory,
                    bindings,
                    new_pat.syntax(),
                    field_count,
                );
                editor.replace(pat_ident, new_pat.syntax().clone());
                (
                    SyntaxKind::PAT_TUP,
                    ReplaceContext::Tuple {
                        field_count,
                        field_names,
                        struct_name: None,
                    },
                )
            }
        }
    }

    /// Runs a template over the new bindings that had to be renamed so that the user can choose
    /// their names.
    fn rename_new_bindings(
        ctx: &mut ActionContext<'_>,
        context: &AnyRsElement,
        to_be_renamed: &[PsiNode<RsPatBinding>],
    ) {
        let db = ctx.db;
        let Some(editor) = ctx.editor() else {
            return;
        };
        let Some(mut template) = editor.new_template_builder(db, context) else {
            return;
        };
        for binding in to_be_renamed {
            let variable = template.introduce_variable(db, binding, None);
            for usage in search_local_references(db, binding) {
                variable.replace_element_with_variable(db, &mut template, &usage);
            }
        }
        template.run_inline(db);
    }
}

/// The scope to search the usages of `element` in: its block or function.
fn get_search_scope(db: &RoverDb, element: &impl PsiElement) -> PsiNode<RsNode> {
    element
        .ancestor_strict::<PsiNode<RsBlock>>(db)
        .map(|it| it.psi())
        .or_else(|| {
            element
                .ancestor_strict::<PsiNode<RsFunction>>(db)
                .map(|it| it.psi())
        })
        .unwrap_or_else(|| element.psi())
}

/// The elements referencing `binding` inside its search scope.
fn search_local_references(db: &RoverDb, binding: &PsiNode<RsPatBinding>) -> Vec<AnyRsElement> {
    let scope = get_search_scope(db, binding);
    binding
        .search_references(db, None)
        .iter()
        .map(|reference| reference.element())
        .filter(|element| scope.is_ancestor_of(db, element))
        .collect()
}

/// The destructuring pattern of `kind` the edit inserted at `offset` of the committed file.
fn find_destructured_pat(
    db: &RoverDb,
    file_id: FileId,
    offset: TextSize,
    kind: SyntaxKind,
) -> Option<SyntaxNode> {
    let token = db
        .rust_syntax(file_id)?
        .token_at_offset(offset)
        .right_biased()?;
    token
        .parent_ancestors()
        .find(|node| node.kind() == kind.raw() && node.text_range().start() == offset)
}

/// The bindings of the destructuring pattern `pat` that got new names.
fn bindings_to_rename(pat: &SyntaxNode) -> Vec<PsiNode<RsPatBinding>> {
    let bindings: Vec<RsPatBinding> = match RsPatStruct::cast(pat.clone()) {
        Some(pat_struct) => pat_struct
            .pat_field_list()
            .filter_map(|field| field.pat_field_full())
            .filter_map(|full| {
                full.syntax()
                    .descendants()
                    .skip(1)
                    .find_map(RsPatBinding::cast)
            })
            .collect(),
        None => pat
            .children()
            .filter_map(RsPatIdent::cast)
            .filter_map(|field| field.pat_binding())
            .collect(),
    };
    bindings.into_iter().map(PsiNode::new).collect()
}

/// Allocates a fresh name for every field of the struct pattern `destructured_element` and
/// renames its bindings accordingly. Returns the allocated names by field name.
fn allocate_struct_field_names(
    editor: &mut SyntaxEditor,
    factory: &RsPsiFactory,
    bindings: &mut FxHashSet<String>,
    destructured_element: &RsPatStruct,
    field_names: &[String],
) -> FxHashMap<String, String> {
    let allocated_names: FxHashMap<String, String> = field_names
        .iter()
        .map(|name| (name.clone(), allocate_name(bindings, name)))
        .collect();

    for field in destructured_element.pat_field_list() {
        let Some(binding) = field.pat_binding() else {
            continue;
        };
        let Some(identifier) = binding.identifier() else {
            continue;
        };
        let name = unescape_identifier(identifier.text());
        let new_name = allocated_names.get(&*name).map_or(&*name, String::as_str);
        if name != new_name {
            let pat_field = factory.create_pat_field_full(&name, new_name);
            editor.replace(binding.syntax().clone(), pat_field.syntax().clone());
        }
    }
    allocated_names
}

/// Allocates a fresh name `_0`, `_1`, ... for every field of the tuple (struct) pattern
/// `destructured_element` and renames its bindings accordingly.
fn allocate_tuple_field_names(
    editor: &mut SyntaxEditor,
    factory: &RsPsiFactory,
    bindings: &mut FxHashSet<String>,
    destructured_element: &SyntaxNode,
    field_count: usize,
) -> Vec<String> {
    let field_names: Vec<String> = (0..=field_count)
        .map(|index| allocate_name(bindings, &format!("_{index}")))
        .collect();
    let fields = destructured_element.children().filter_map(RsPatIdent::cast);
    for (field, name) in fields.zip(&field_names) {
        if let Some(identifier) = field.pat_binding().and_then(|it| it.identifier()) {
            editor.replace(identifier, factory.create_identifier(name));
        }
    }
    field_names
}

fn replace_struct_usages(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    factory: &RsPsiFactory,
    struct_: &PsiNode<RsStructItem>,
    field_names: &FxHashMap<String, String>,
    usages: &[PsiNode<RsPath>],
) {
    for usage in usages {
        let path = usage.syntax(db);
        let dot = path
            .parent()
            .and_then(|it| it.parent())
            .and_then(RsDotExpr::cast);
        if dot.as_ref().is_some_and(|it| it.method_call().is_some()) {
            continue;
        }

        let field = dot
            .as_ref()
            .and_then(|it| it.field_lookup())
            .and_then(|it| it.identifier());
        if let (Some(dot), Some(field)) = (&dot, field) {
            let name = field.text();
            let replacement = field_names.get(name).map_or(name, String::as_str);
            editor.replace(
                dot.syntax().clone(),
                factory.create_expression(replacement).syntax().clone(),
            );
        } else if let Some(path_expr) = path.parent().and_then(RsPathExpr::cast) {
            let Some(name) = struct_.name(db) else {
                continue;
            };
            let Some(block_fields) = struct_.block_fields(db) else {
                continue;
            };
            let fields: Vec<String> = block_fields
                .named_field_decl_list(db)
                .iter()
                .filter_map(|field| {
                    let name = field.name(db)?;
                    let field_name = field_names.get(&*name).map_or(&*name, String::as_str);
                    Some(if field_name == name {
                        name.to_string()
                    } else {
                        format!("{name}: {field_name}")
                    })
                })
                .collect();
            let struct_literal = factory
                .create_struct_literal_with_fields(&name, &format!("{{ {} }}", fields.join(", ")));
            editor.replace(path_expr.syntax().clone(), struct_literal.syntax().clone());
        }
    }
}

fn replace_tuple_usages(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    factory: &RsPsiFactory,
    field_count: usize,
    field_names: &[String],
    struct_name: Option<&str>,
    usages: &[PsiNode<RsPath>],
) {
    for usage in usages {
        let path = usage.syntax(db);
        let dot = path
            .parent()
            .and_then(|it| it.parent())
            .and_then(RsDotExpr::cast);
        if dot.as_ref().is_some_and(|it| it.method_call().is_some()) {
            continue;
        }

        let index = dot
            .as_ref()
            .and_then(|it| it.field_lookup())
            .and_then(|it| it.integer_literal());
        let index_number = index.as_ref().and_then(|it| it.text().parse::<i32>().ok());
        if let (Some(dot), Some(index), Some(index_number)) = (&dot, &index, index_number) {
            let field_name = usize::try_from(index_number)
                .ok()
                .and_then(|it| field_names.get(it).cloned())
                .unwrap_or_else(|| format!("_{}", index.text()));
            editor.replace(
                dot.syntax().clone(),
                factory.create_expression(&field_name).syntax().clone(),
            );
        } else if let Some(path_expr) = path.parent().and_then(RsPathExpr::cast) {
            let fields: Vec<String> = (0..field_count)
                .map(|i| {
                    field_names
                        .get(i)
                        .cloned()
                        .unwrap_or_else(|| format!("_{i}"))
                })
                .collect();
            let tuple_expr = factory.create_expression(&format!(
                "{}({})",
                struct_name.unwrap_or_default(),
                fields.join(", ")
            ));
            editor.replace(path_expr.syntax().clone(), tuple_expr.syntax().clone());
        }
    }
}

/// `base_name`, or `base_name` followed by the first index making it distinct from `bindings`;
/// the result is added to `bindings`.
fn allocate_name(bindings: &mut FxHashSet<String>, base_name: &str) -> String {
    let mut name = base_name.to_owned();
    let mut index = 0;
    while bindings.contains(&name) {
        name = format!("{base_name}{index}");
        index += 1;
    }
    bindings.insert(name.clone());
    name
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ReplaceContext {
    Struct {
        struct_: PsiNode<RsStructItem>,
        field_names: FxHashMap<String, String>,
    },
    Tuple {
        field_count: usize,
        field_names: Vec<String>,
        struct_name: Option<String>,
    },
}
