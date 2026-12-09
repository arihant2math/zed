//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/MoveTypeConstraintToParameterListIntention.kt

use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::{PsiElement, PsiNode};
use rover_core::psi::ext::{
    AnyRsGenericDeclaration, AnyRsGenericParameter, RsGenericDeclaration, RsLifetimeParameterExt,
    RsNamedElement, RsReferenceElement, RsTypeParameterExt, RsTypeParameterListExt,
    RsTypeReferenceExt,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_db::edit::PsiTransactionError;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsConstParameter, RsLifetimeParameter, RsPathType, RsTypeParameter, RsTypeParameterList,
    RsWhereClause, RsWherePred,
};
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::red::{SyntaxNode, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;
use rustc_hash::FxHashSet;

use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::framework::editor_ext::EditorExt;
use crate::framework::{CommonCodeStyleSettings, format_ranges};
use crate::intentions::RsElementBaseIntentionAction;

/// Moves the bounds of a `where` clause to the generic parameters they constrain.
#[derive(Debug, Clone, Copy, Default)]
pub struct MoveTypeConstraintToParameterListIntention;

impl RsElementBaseIntentionAction for MoveTypeConstraintToParameterListIntention {
    type Ctx = PsiNode<RsWhereClause>;

    fn text(&self) -> String {
        RsBundle::message("intention.name.move.type.constraint.to.parameter.list", &[])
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
    ) -> Option<PsiNode<RsWhereClause>> {
        let where_clause = PsiNode::new(element.parent_ancestors().find_map(RsWhereClause::cast)?);
        let where_pred_list = where_clause.where_pred_list(db);
        if where_pred_list.is_empty() {
            return None;
        }

        let type_parameter_list = where_clause
            .ancestor_strict::<AnyRsGenericDeclaration>(db)?
            .type_parameter_list(db)?;
        let lifetimes = type_parameter_list.lifetime_parameter_list(db);
        let types = type_parameter_list.type_parameter_list(db);
        let is_declared_parameter = |pred: &PsiNode<RsWherePred>| {
            let lifetime = pred
                .lifetime(db)
                .and_then(|lifetime| lifetime.reference(db))
                .and_then(|reference| reference.resolve(db))
                .map(|resolved| resolved.node_key());
            if lifetime.is_some_and(|key| lifetimes.iter().any(|it| it.node_key() == key)) {
                return true;
            }
            let ty = pred
                .type_reference(db)
                .and_then(|type_reference| type_reference.skip_parens(db).cast::<RsPathType>())
                .and_then(|path_type| path_type.path(db))
                .and_then(|path| path.reference(db))
                .and_then(|reference| reference.resolve(db))
                .map(|resolved| resolved.node_key());
            ty.is_some_and(|key| types.iter().any(|it| it.node_key() == key))
        };
        if !where_pred_list.iter().all(is_declared_parameter) {
            return None;
        }
        Some(where_clause)
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: PsiNode<RsWhereClause>) {
        let db = ctx.db;
        let Some(declaration) = applicable.ancestor_strict::<AnyRsGenericDeclaration>(db) else {
            return;
        };
        let Some(type_parameter_list) = declaration.type_parameter_list(db) else {
            return;
        };
        let generics: Vec<String> = type_parameter_list
            .get_generic_parameters(db, true, true, true)
            .into_iter()
            .filter(|param| param.name(db).is_some())
            .map(|param| match param {
                AnyRsGenericParameter::TypeParameter(param) => {
                    Self::type_parameter_text(db, &param)
                }
                AnyRsGenericParameter::LifetimeParameter(param) => {
                    Self::lifetime_parameter_text(db, &param)
                }
                AnyRsGenericParameter::ConstParameter(param) => {
                    Self::const_parameter_text(db, &param)
                }
            })
            .collect();

        let new_element = RsPsiFactory::new().create_type_parameter_list_iterable(generics);
        let old_list = type_parameter_list.syntax(db);
        let where_clause = applicable.syntax(db);
        let Some(file_id) = old_list.file_id() else {
            return;
        };
        let declaration_syntax = declaration.psi().syntax(db);
        let declaration_start = declaration_syntax.text_range().start();
        let declaration_kind = declaration_syntax.kind();
        let list_start = old_list.text_range().start();
        let new_len = new_element.syntax().text_range().len();

        let mut editor = SyntaxEditor::new(old_list.clone());
        editor.replace(old_list, new_element.syntax().clone());
        delete_with_preceding_whitespace(&mut editor, &where_clause);
        let result = ctx
            .add_syntax_edit(editor)
            .and_then(|()| ctx.commit())
            .and_then(|()| reformat(ctx, file_id, TextRange::at(list_start, new_len)));
        if let Err(error) = result {
            tracing::error!("cannot move type constraints to the parameter list: {error}");
            return;
        }

        let end = find_node(db, file_id, declaration_start, declaration_kind)
            .and_then(|declaration| {
                declaration
                    .children()
                    .find(|child| RsTypeParameterList::can_cast(child.kind()))
            })
            .map(|list| list.text_range().end());
        if let (Some(editor), Some(end)) = (ctx.editor(), end) {
            editor.move_caret_to_offset_with_context(db, &applicable, end);
        }
    }
}

impl MoveTypeConstraintToParameterListIntention {
    /// `T: Bound1+Bound2=Default`, with duplicate bounds removed.
    fn type_parameter_text(db: &RoverDb, param: &PsiNode<RsTypeParameter>) -> String {
        let mut text = param.name(db).unwrap_or_default().to_string();
        let bounds = param.bounds(db).iter().map(|it| it.text(db)).collect();
        push_bounds(&mut text, bounds);
        if let Some(type_reference) = param.type_reference(db) {
            text.push('=');
            text.push_str(&type_reference.text(db));
        }
        text
    }

    /// `'a: 'b+'c`, with duplicate bounds removed.
    fn lifetime_parameter_text(db: &RoverDb, param: &PsiNode<RsLifetimeParameter>) -> String {
        let mut text = param.name(db).unwrap_or_default().to_string();
        let bounds = param.bounds(db).iter().map(|it| it.text(db)).collect();
        push_bounds(&mut text, bounds);
        text
    }

    /// `const N: Type`.
    fn const_parameter_text(db: &RoverDb, param: &PsiNode<RsConstParameter>) -> String {
        let mut text = String::from("const ");
        text.push_str(&param.name(db).unwrap_or_default());
        if let Some(type_reference) = param.type_reference(db) {
            text.push_str(": ");
            text.push_str(&type_reference.text(db));
        }
        text
    }
}

/// Appends `:` and the bounds joined by `+`, each text once, if there are any.
fn push_bounds(text: &mut String, bounds: Vec<String>) {
    let mut seen = FxHashSet::default();
    let bounds: Vec<String> = bounds
        .into_iter()
        .filter(|bound| seen.insert(bound.clone()))
        .collect();
    if !bounds.is_empty() {
        text.push(':');
        text.push_str(&bounds.join("+"));
    }
}

/// Deletes `node` together with the whitespace before it.
fn delete_with_preceding_whitespace(editor: &mut SyntaxEditor, node: &SyntaxNode) {
    if let Some(whitespace) = node
        .prev_sibling_or_token()
        .filter(|it| it.kind() == SyntaxKind::WHITE_SPACE.raw())
    {
        editor.delete(whitespace);
    }
    editor.delete(node.clone());
}

/// The node of `kind` starting at `start` in the current version of `file_id`.
fn find_node(
    db: &RoverDb,
    file_id: FileId,
    start: TextSize,
    kind: RawSyntaxKind,
) -> Option<SyntaxNode> {
    let root = db.rust_syntax(file_id)?;
    let token = root.token_at_offset(start).right_biased()?;
    token
        .parent_ancestors()
        .find(|node| node.kind() == kind && node.text_range().start() == start)
}

fn reformat(
    ctx: &mut ActionContext<'_>,
    file_id: FileId,
    range: TextRange,
) -> Result<(), PsiTransactionError> {
    let db = ctx.db;
    let (Some(root), Some(text)) = (db.rust_syntax(file_id), db.file_text(file_id)) else {
        return Ok(());
    };
    let settings = CodeStyleSettings::new(
        CommonCodeStyleSettings::default(),
        RsCodeStyleSettings::default(),
    );
    let model = RsFormattingModelBuilder.create_model(&root, &settings);
    let edit = format_ranges(&*model, &text, &[range], settings.common_settings());
    ctx.transaction.add_file_edit(file_id, edit)?;
    ctx.commit()
}
