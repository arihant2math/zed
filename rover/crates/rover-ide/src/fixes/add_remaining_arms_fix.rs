//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddRemainingArmsFix.kt

use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::check_match::Pattern;
use rover_core::import::RsImportHelper;
use rover_core::psi::element::{AnyRsElement, PsiNode};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::ExtensionsRsExprExt;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_db::edit::{PsiTransaction, PsiTransactionError};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsExpr, RsMatchArm, RsMatchBody, RsMatchExpr};
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::TextEdit;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use crate::framework::action::{ActionContext, FileSyntaxEdit, file_syntax_edit};
use crate::framework::{CommonCodeStyleSettings, format_document_ranges};
use crate::utils::import::ImportUtilsImportCandidateExt;
use crate::utils::psi_insertion_place::PsiInsertionPlace;

/// Where the new arms of a `match` go.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ArmsInsertionPlace {
    /// Into the existing body, after a comma terminating its last arm if it needs one.
    ToExistingBody {
        place_for_comma: Option<PsiInsertionPlace>,
        place_for_arms: PsiInsertionPlace,
    },
    /// Into a new body for a `match` that has none.
    AsNewBody { place_for_body: PsiInsertionPlace },
}

/// Adds arms for the given missing patterns to a `match`.
#[derive(Debug, Clone)]
pub struct AddRemainingArmsFix {
    match_: PsiNode<RsMatchExpr>,
    patterns: Vec<Pattern>,
}

impl AddRemainingArmsFix {
    pub fn new(match_: PsiNode<RsMatchExpr>, patterns: Vec<Pattern>) -> AddRemainingArmsFix {
        AddRemainingArmsFix { match_, patterns }
    }

    /// The name of the fix, IntelliJ-Rust's `AddRemainingArmsFix.NAME`.
    pub fn intention_name() -> String {
        RsBundle::message("intention.name.add.remaining.patterns", &[])
    }

    /// Adds the arms to `match_`, whose scrutinee is `expr`, at `place`, and imports the types
    /// they mention.
    pub fn invoke_with_place(
        &self,
        ctx: &mut ActionContext<'_>,
        match_: &PsiNode<RsMatchExpr>,
        expr: &PsiNode<RsExpr>,
        place: &ArmsInsertionPlace,
    ) {
        let new_arms = self.create_new_arms(ctx.db, &RsPsiFactory::new(), &match_.clone().into());
        insert_arms(ctx, match_, expr, place, new_arms);
    }

    /// One arm with an empty block body for each missing pattern.
    pub fn create_new_arms(
        &self,
        db: &RoverDb,
        psi_factory: &RsPsiFactory,
        context: &AnyRsElement,
    ) -> Vec<RsMatchArm> {
        let arms = self
            .patterns
            .iter()
            .map(|pattern| format!("{} => {{}}", pattern.text(db, Some(context))))
            .collect::<Vec<_>>()
            .join("\n");
        match_arms(psi_factory, &arms)
    }

    /// Where arms can be added to `match_`; `None` if it has no scrutinee or nothing can be
    /// inserted.
    pub fn find_arms_insertion_place_in(
        db: &RoverDb,
        match_: &PsiNode<RsMatchExpr>,
    ) -> Option<ArmsInsertionPlace> {
        let match_ = match_.syntax_node(db);
        let expr = match_.expr()?;
        let Some(body) = match_.match_body() else {
            let place = PsiInsertionPlace::after(db, &SyntaxElement::Node(expr.syntax().clone()))?;
            return Some(ArmsInsertionPlace::AsNewBody {
                place_for_body: place,
            });
        };
        let place_for_comma = match body.match_arm_list().last() {
            Some(last_arm)
                if !matches!(last_arm.expr(), Some(RsExpr::BlockExpr(_)))
                    && last_arm.comma().is_none() =>
            {
                Some(PsiInsertionPlace::after_last_child_in(
                    db,
                    last_arm.syntax(),
                )?)
            }
            _ => None,
        };
        let place_for_arms = match body.rbrace() {
            Some(rbrace) => PsiInsertionPlace::before(db, &SyntaxElement::Token(rbrace)),
            None => PsiInsertionPlace::after_last_child_in(db, body.syntax()),
        }?;
        Some(ArmsInsertionPlace::ToExistingBody {
            place_for_comma,
            place_for_arms,
        })
    }
}

impl RsQuickFixBase for AddRemainingArmsFix {
    type Element = PsiNode<RsMatchExpr>;

    fn element(&self) -> &PsiNode<RsMatchExpr> {
        &self.match_
    }

    fn family_name(&self) -> String {
        AddRemainingArmsFix::intention_name()
    }

    fn text(&self) -> String {
        AddRemainingArmsFix::intention_name()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsMatchExpr>) {
        let Some((expr, place)) = scrutinee_and_place(ctx.db, element) else {
            return;
        };
        self.invoke_with_place(ctx, element, &expr, &place);
    }
}

/// Adds a single `_` arm to a `match`.
#[derive(Debug, Clone)]
pub struct AddWildcardArmFix {
    base: AddRemainingArmsFix,
}

impl AddWildcardArmFix {
    pub fn new(match_: PsiNode<RsMatchExpr>) -> AddWildcardArmFix {
        AddWildcardArmFix {
            base: AddRemainingArmsFix::new(match_, Vec::new()),
        }
    }

    /// The name of the fix, IntelliJ-Rust's `AddWildcardArmFix.NAME`.
    pub fn intention_name() -> String {
        RsBundle::message("intention.name.add.pattern", &[])
    }

    /// Adds the `_` arm to `match_`, whose scrutinee is `expr`, at `place`.
    pub fn invoke_with_place(
        &self,
        ctx: &mut ActionContext<'_>,
        match_: &PsiNode<RsMatchExpr>,
        expr: &PsiNode<RsExpr>,
        place: &ArmsInsertionPlace,
    ) {
        let new_arms = self.create_new_arms(ctx.db, &RsPsiFactory::new(), &match_.clone().into());
        insert_arms(ctx, match_, expr, place, new_arms);
    }

    /// The `_ => {}` arm.
    pub fn create_new_arms(
        &self,
        db: &RoverDb,
        psi_factory: &RsPsiFactory,
        _context: &AnyRsElement,
    ) -> Vec<RsMatchArm> {
        let arm = Pattern::wild(Ty::unknown()).text(db, None);
        match_arms(psi_factory, &format!("{arm} => {{}}"))
            .into_iter()
            .take(1)
            .collect()
    }
}

impl RsQuickFixBase for AddWildcardArmFix {
    type Element = PsiNode<RsMatchExpr>;

    fn element(&self) -> &PsiNode<RsMatchExpr> {
        &self.base.match_
    }

    fn family_name(&self) -> String {
        AddWildcardArmFix::intention_name()
    }

    fn text(&self) -> String {
        AddWildcardArmFix::intention_name()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsMatchExpr>) {
        let Some((expr, place)) = scrutinee_and_place(ctx.db, element) else {
            return;
        };
        self.invoke_with_place(ctx, element, &expr, &place);
    }
}

fn scrutinee_and_place(
    db: &RoverDb,
    match_: &PsiNode<RsMatchExpr>,
) -> Option<(PsiNode<RsExpr>, ArmsInsertionPlace)> {
    let expr = PsiNode::new(match_.syntax_node(db).expr()?);
    let place = AddRemainingArmsFix::find_arms_insertion_place_in(db, match_)?;
    Some((expr, place))
}

/// The body of `match x { <arms> }`.
fn match_body(psi_factory: &RsPsiFactory, arms: &str) -> Option<RsMatchBody> {
    match psi_factory.try_create_expression(&format!("match x {{ {arms} }}"))? {
        RsExpr::MatchExpr(match_) => match_.match_body(),
        _ => None,
    }
}

/// The arms of `match x { <arms> }`.
fn match_arms(psi_factory: &RsPsiFactory, arms: &str) -> Vec<RsMatchArm> {
    match match_body(psi_factory, arms) {
        Some(body) => body.match_arm_list().collect(),
        None => {
            tracing::error!("cannot create match arms from `{arms}`");
            Vec::new()
        }
    }
}

/// Inserts `new_arms` into `match_` at `place` and imports the types of the scrutinee `expr`
/// they may mention.
fn insert_arms(
    ctx: &mut ActionContext<'_>,
    match_: &PsiNode<RsMatchExpr>,
    expr: &PsiNode<RsExpr>,
    place: &ArmsInsertionPlace,
    new_arms: Vec<RsMatchArm>,
) {
    let db = ctx.db;
    let psi_factory = RsPsiFactory::new();
    let root = match place {
        ArmsInsertionPlace::ToExistingBody { place_for_arms, .. } => place_for_arms.root(),
        ArmsInsertionPlace::AsNewBody { place_for_body } => place_for_body.root(),
    };
    let mut editor = SyntaxEditor::new(root);
    match place {
        ArmsInsertionPlace::AsNewBody { place_for_body } => {
            let arms = new_arms
                .iter()
                .map(|arm| arm.syntax().text())
                .collect::<Vec<_>>()
                .join("\n");
            let Some(new_match_body) = match_body(&psi_factory, &arms) else {
                tracing::error!("cannot create a match body from `{arms}`");
                return;
            };
            place_for_body.insert(&mut editor, new_match_body.syntax().clone());
        }
        ArmsInsertionPlace::ToExistingBody {
            place_for_comma,
            place_for_arms,
        } => {
            if let Some(place_for_comma) = place_for_comma {
                place_for_comma.insert(&mut editor, psi_factory.create_comma());
            }
            let arms = new_arms
                .iter()
                .map(|arm| SyntaxElement::Node(arm.syntax().clone()))
                .collect();
            place_for_arms.insert_multiple(&mut editor, arms);
        }
    }

    let ty = expr.type_(db);
    RsImportHelper::import_type_references_from_ty(db, match_, &ty, true, true, &mut |candidate| {
        candidate.import(db, &mut editor, match_)
    });
    if let Err(error) = apply_and_reformat(ctx, editor) {
        tracing::error!("cannot add match arms: {error}");
    }
}

/// The result of [`commit_syntax_edit`].
pub(crate) struct CommittedEdit {
    pub file_id: FileId,
    /// The ranges of the text the edit inserted, in the committed text.
    pub inserted: Vec<TextRange>,
}

/// Commits the edit built by `editor`, the way IntelliJ's `PsiDocumentManager.commitAllDocuments`
/// does after a PSI modification.
pub(crate) fn commit_syntax_edit(
    ctx: &mut ActionContext<'_>,
    editor: SyntaxEditor,
) -> Result<CommittedEdit, PsiTransactionError> {
    let FileSyntaxEdit {
        file_id,
        edit,
        is_injected,
    } = file_syntax_edit(ctx.db, editor)?;
    // Injected code lives in a comment of the host file, which is not reformatted
    let inserted = if is_injected {
        Vec::new()
    } else {
        inserted_ranges(&edit)
    };
    ctx.transaction.add_file_edit(file_id, edit)?;
    ctx.commit()?;
    Ok(CommittedEdit { file_id, inserted })
}

/// Reformats `ranges` of the file, IntelliJ's postponed reformatting of the code a PSI
/// modification changed.
pub(crate) fn reformat_ranges(
    ctx: &mut ActionContext<'_>,
    file_id: FileId,
    ranges: &[TextRange],
) -> Result<(), PsiTransactionError> {
    add_reformat_edit(ctx.db, &mut ctx.transaction, file_id, ranges)?;
    ctx.commit()
}

/// Adds to `transaction` the edit reformatting `ranges` of the file as committed to `db`.
pub(crate) fn add_reformat_edit(
    db: &RoverDb,
    transaction: &mut PsiTransaction,
    file_id: FileId,
    ranges: &[TextRange],
) -> Result<(), PsiTransactionError> {
    if let Some(edit) = reformat_edit(db, file_id, ranges) {
        transaction.add_file_edit(file_id, edit)?;
    }
    Ok(())
}

/// The edit reformatting `ranges` of the file as committed to `db`.
pub(crate) fn reformat_edit(
    db: &RoverDb,
    file_id: FileId,
    ranges: &[TextRange],
) -> Option<TextEdit> {
    let root = db.rust_syntax(file_id)?;
    let settings = CodeStyleSettings::new(
        CommonCodeStyleSettings::default(),
        RsCodeStyleSettings::default(),
    );
    let model = RsFormattingModelBuilder.create_model(&root, &settings);
    Some(format_document_ranges(
        &*model,
        &root.text(),
        ranges,
        settings.common_settings(),
    ))
}

/// Commits the edit built by `editor` and reformats the code it inserted.
pub(crate) fn apply_and_reformat(
    ctx: &mut ActionContext<'_>,
    editor: SyntaxEditor,
) -> Result<(), PsiTransactionError> {
    let CommittedEdit { file_id, inserted } = commit_syntax_edit(ctx, editor)?;
    reformat_ranges(ctx, file_id, &inserted)
}

/// The ranges of the text after `edit` that it changed; deletions give empty ranges.
pub(crate) fn changed_ranges(edit: &TextEdit) -> Vec<TextRange> {
    let mut shift = 0i64;
    let mut ranges = Vec::new();
    for indel in edit.iter() {
        let inserted = TextSize::of(&indel.insert);
        let start = i64::from(u32::from(indel.delete.start())) + shift;
        if let Ok(start) = u32::try_from(start) {
            ranges.push(TextRange::at(TextSize::new(start), inserted));
        }
        shift += i64::from(u32::from(inserted)) - i64::from(u32::from(indel.delete.len()));
    }
    ranges
}

/// The ranges of the text `edit` inserts, in the edited text.
pub(crate) fn inserted_ranges(edit: &TextEdit) -> Vec<TextRange> {
    let mut shift = 0i64;
    let mut ranges = Vec::new();
    for indel in edit.iter() {
        let inserted = i64::from(u32::from(TextSize::of(&indel.insert)));
        let start = i64::from(u32::from(indel.delete.start())) + shift;
        if inserted > 0
            && let Ok(start) = u32::try_from(start)
        {
            ranges.push(TextRange::at(
                TextSize::new(start),
                TextSize::new(inserted as u32),
            ));
        }
        shift += inserted - i64::from(u32::from(indel.delete.len()));
    }
    ranges
}

#[cfg(test)]
mod tests {
    use rover_base::vfs::VfsPath;
    use rover_db::Change;

    use super::*;

    fn match_expr(db: &RoverDb, text: &str) -> PsiNode<RsMatchExpr> {
        let path = VfsPath::new_memory("/main.rs");
        db.apply_change(Change::new().set_file_text(path.clone(), text).clone())
            .unwrap();
        let file_id = db.vfs().file_id(&path).unwrap();
        let root = db.rust_syntax(file_id).unwrap();
        PsiNode::new(root.descendants().find_map(RsMatchExpr::cast).unwrap())
    }

    fn arms_text(arms: Vec<RsMatchArm>) -> Vec<String> {
        arms.iter().map(|arm| arm.syntax().text()).collect()
    }

    #[test]
    fn creates_arms_for_patterns() {
        let db = RoverDb::new();
        let match_ = match_expr(&db, "fn f() { match a {} }");
        let context = AnyRsElement::from(match_.clone());
        let patterns = vec![Pattern::wild(Ty::unknown()), Pattern::wild(Ty::unknown())];
        let fix = AddRemainingArmsFix::new(match_.clone(), patterns);
        assert_eq!(
            arms_text(fix.create_new_arms(&db, &RsPsiFactory::new(), &context)),
            ["_ => {}", "_ => {}"]
        );
        let fix = AddWildcardArmFix::new(match_);
        assert_eq!(
            arms_text(fix.create_new_arms(&db, &RsPsiFactory::new(), &context)),
            ["_ => {}"]
        );
    }

    #[test]
    fn inserted_ranges_are_in_the_new_text() {
        let edit = TextEdit::from_indels(vec![
            rover_syntax::text_edit::Indel::replace(TextRange::new(2.into(), 4.into()), "x"),
            rover_syntax::text_edit::Indel::insert(6.into(), "yy"),
            rover_syntax::text_edit::Indel::delete(TextRange::new(8.into(), 9.into())),
        ])
        .unwrap();
        assert_eq!(
            inserted_ranges(&edit),
            [
                TextRange::new(2.into(), 3.into()),
                TextRange::new(5.into(), 7.into())
            ]
        );
    }
}
