//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/MoveTypeConstraintToWhereClauseIntention.kt

use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsGenericDeclaration, PsiElementSyntaxElementExt, RsFunctionExt, RsGenericDeclaration,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_db::edit::PsiTransactionError;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsTypeParameterList, RsWhereClause};
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::red::{Direction, SyntaxElement, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::framework::editor_ext::EditorExt;
use crate::framework::{CommonCodeStyleSettings, format_ranges};
use crate::intentions::RsElementBaseIntentionAction;

/// Moves the bounds of generic parameters to a `where` clause.
#[derive(Debug, Clone, Copy, Default)]
pub struct MoveTypeConstraintToWhereClauseIntention;

impl RsElementBaseIntentionAction for MoveTypeConstraintToWhereClauseIntention {
    type Ctx = PsiNode<RsTypeParameterList>;

    fn text(&self) -> String {
        RsBundle::message("intention.name.move.type.constraint.to.where.clause", &[])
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
    ) -> Option<PsiNode<RsTypeParameterList>> {
        let generic_params = PsiNode::new(RsNode::from(element.parent()?))
            .context_or_self::<PsiNode<RsTypeParameterList>>(db)?;
        let syntax = generic_params.syntax_node(db);
        let has_type_bounds = syntax
            .type_parameter_list()
            .any(|param| param.type_param_bounds().is_some());
        let has_lifetime_bounds = syntax
            .lifetime_parameter_list()
            .any(|param| param.lifetime_param_bounds().is_some());

        (has_type_bounds || has_lifetime_bounds).then_some(generic_params)
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: PsiNode<RsTypeParameterList>) {
        let db = ctx.db;
        let list = applicable.syntax_node(db);
        let lifetime_bounds: Vec<_> = list.lifetime_parameter_list().collect();
        let type_bounds: Vec<_> = list.type_parameter_list().collect();
        if lifetime_bounds
            .iter()
            .all(|it| it.lifetime_param_bounds().is_none())
            && type_bounds
                .iter()
                .all(|it| it.type_param_bounds().is_none())
        {
            return;
        }
        let where_clause = RsPsiFactory::new().create_where_clause(&lifetime_bounds, &type_bounds);

        let Some(declaration) = applicable.context_strict::<AnyRsGenericDeclaration>(db) else {
            return;
        };
        let Some(file_id) = list.syntax().file_id() else {
            return;
        };
        let declaration_syntax = declaration.psi().syntax(db);
        let declaration_start = declaration_syntax.text_range().start();
        let declaration_kind = declaration_syntax.kind();
        let existing_pred_count = declaration
            .where_clause(db)
            .map(|existing| existing.where_pred_list(db).len());

        let mut editor = SyntaxEditor::new(declaration_syntax);
        if add_where_clause(db, &mut editor, &declaration, &where_clause).is_none() {
            return;
        }
        for param in &type_bounds {
            if let Some(bounds) = param.type_param_bounds() {
                editor.delete(bounds.syntax().clone());
            }
        }
        for param in &lifetime_bounds {
            if let Some(bounds) = param.lifetime_param_bounds() {
                editor.delete(bounds.syntax().clone());
            }
        }

        let result = ctx
            .add_syntax_edit(editor)
            .and_then(|()| ctx.commit())
            .and_then(|()| {
                let Some(added) =
                    find_where_clause(db, file_id, declaration_start, declaration_kind)
                else {
                    return Ok(());
                };
                let range = added.syntax().text_range();
                let start = match existing_pred_count {
                    None => range.start(),
                    Some(0) => added
                        .where_()
                        .map_or(range.start(), |it| it.text_range().end()),
                    Some(count) => added
                        .where_pred_list()
                        .nth(count - 1)
                        .map_or(range.start(), |it| it.syntax().text_range().end()),
                };
                reformat(ctx, file_id, TextRange::new(start, range.end()))
            });
        if let Err(error) = result {
            tracing::error!("cannot move type constraints to the where clause: {error}");
            return;
        }

        let end = find_where_clause(db, file_id, declaration_start, declaration_kind)
            .map(|added| added.syntax().text_range().end());
        if let (Some(editor), Some(end)) = (ctx.editor(), end) {
            editor.move_caret_to_offset_with_context(db, &applicable, end);
        }
    }
}

/// Adds the predicates of `where_clause` to the `where` clause of `declaration`, creating it if
/// there is none. Fails if the declaration has no place for a `where` clause.
fn add_where_clause(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    declaration: &AnyRsGenericDeclaration,
    where_clause: &RsWhereClause,
) -> Option<()> {
    let factory = RsPsiFactory::new();
    if let Some(existing_where_clause) = declaration.where_clause(db) {
        let existing = existing_where_clause.syntax_node(db);
        ensure_trailing_comma(editor, &existing, &factory);
        let existing_syntax = existing.syntax().clone();
        let first_pred = where_clause.where_pred_list().next()?;
        let range = first_pred
            .syntax()
            .siblings_with_tokens(Direction::Next)
            .map(SyntaxElement::from);
        let new: Vec<SyntaxElement> = std::iter::once(factory.create_whitespace(" ").into())
            .chain(range)
            .collect();
        match existing_syntax.last_child_or_token() {
            Some(last) => editor.insert_all_after(last, new),
            None => return None,
        }
        return Some(());
    }

    let anchor: Option<SyntaxElement> = match declaration {
        AnyRsGenericDeclaration::TypeAlias(it) => it.syntax_node(db).eq().map(Into::into),
        AnyRsGenericDeclaration::TraitItem(it) => it
            .syntax_node(db)
            .members()
            .map(|it| it.syntax().clone().into()),
        AnyRsGenericDeclaration::ImplItem(it) => it
            .syntax_node(db)
            .members()
            .map(|it| it.syntax().clone().into()),
        AnyRsGenericDeclaration::Function(it) => it.block(db).map(|it| it.syntax(db).into()),
        AnyRsGenericDeclaration::StructItem(it) => {
            let it = it.syntax_node(db);
            it.semicolon()
                .map(SyntaxElement::from)
                .or_else(|| it.block_fields().map(|it| it.syntax().clone().into()))
        }
        AnyRsGenericDeclaration::EnumItem(it) => it
            .syntax_node(db)
            .enum_body()
            .map(|it| it.syntax().clone().into()),
        AnyRsGenericDeclaration::TraitAlias(_) => {
            tracing::error!("Unhandled generic declaration: {declaration:?}");
            return None;
        }
    };
    let anchor = anchor?;

    let mut new: Vec<SyntaxElement> = Vec::new();
    let follows_whitespace = anchor
        .prev_sibling_or_token()
        .is_some_and(|it| it.kind() == SyntaxKind::WHITE_SPACE.raw());
    if !follows_whitespace {
        new.push(factory.create_whitespace(" ").into());
    }
    new.push(where_clause.syntax().clone().into());
    if anchor.kind() != SyntaxKind::SEMICOLON.raw() {
        new.push(factory.create_whitespace(" ").into());
    }
    editor.insert_all_before(anchor, new);
    Some(())
}

/// Adds a comma after the last predicate of `where_clause` unless it is followed by one.
fn ensure_trailing_comma(
    editor: &mut SyntaxEditor,
    where_clause: &RsWhereClause,
    factory: &RsPsiFactory,
) {
    let Some(last) = where_clause.where_pred_list().last() else {
        return;
    };
    let last = SyntaxElement::from(last.syntax().clone());
    if last
        .get_next_non_comment_sibling()
        .is_some_and(|it| it.kind() == SyntaxKind::COMMA.raw())
    {
        return;
    }
    editor.insert_after(last, factory.create_comma());
}

/// The first `where` clause of the declaration of `kind` starting at `start` in the current
/// version of `file_id`.
fn find_where_clause(
    db: &RoverDb,
    file_id: FileId,
    start: TextSize,
    kind: RawSyntaxKind,
) -> Option<RsWhereClause> {
    let root = db.rust_syntax(file_id)?;
    let token = root.token_at_offset(start).right_biased()?;
    token
        .parent_ancestors()
        .find(|node| node.kind() == kind && node.text_range().start() == start)?
        .children()
        .find_map(RsWhereClause::cast)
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
