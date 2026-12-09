//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsRedundantSemicolonsInspection.kt

use rover_base::bundle::RsBundle;
use rover_base::text::TextRange;
use rover_core::psi::element::{AnyRsItemElement, PsiNode, RsNode};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsBlock, RsStmt};
use rover_syntax::red::{Direction, SyntaxElement};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::remove_generic_arguments::apply_and_reformat_changes;
use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::{ActionContext, LocalQuickFix};
use crate::framework::annotator::RsProblemsHolder;
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_highlighting_type::RsLintHighlightingType;
use crate::inspections::lints::rs_lint_inspection::{RsLintInspection, node_of};

/// Removes an empty statement together with the empty statements and whitespace following it.
struct FixRedundantSemicolons {
    element: PsiNode<RsStmt>,
}

impl RsQuickFixBase for FixRedundantSemicolons {
    type Element = PsiNode<RsStmt>;

    fn element(&self) -> &PsiNode<RsStmt> {
        &self.element
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("inspection.RedundantSemicolons.fix.name", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsStmt>) {
        let node = element.syntax(ctx.db);
        let Some(parent) = node
            .parent()
            .filter(|parent| RsBlock::can_cast(parent.kind()))
        else {
            return;
        };
        let last = node
            .siblings_with_tokens(Direction::Next)
            .skip(1)
            .take_while(|sibling| {
                sibling.kind() == SyntaxKind::EMPTY_STMT.raw()
                    || sibling.kind() == SyntaxKind::WHITE_SPACE.raw()
            })
            .last();
        let first = SyntaxElement::Node(node);
        let last = last.unwrap_or_else(|| first.clone());
        let mut editor = SyntaxEditor::new(parent);
        editor.delete_all(first..=last);
        if let Err(error) = apply_and_reformat_changes(ctx, editor) {
            tracing::error!("cannot remove redundant semicolons: {error}");
        }
    }
}

/// Analogue of rustc's `redundant_semicolons`: reports sequences of empty statements.
#[derive(Debug, Default, Clone, Copy)]
pub struct RsRedundantSemicolonsInspection;

impl RsRedundantSemicolonsInspection {
    fn visit_block(
        &self,
        db: &RoverDb,
        block: &PsiNode<RsBlock>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        let mut seq: Vec<PsiNode<RsStmt>> = Vec::new();
        for child in block.syntax_node(db).syntax().children() {
            let kind = child.kind();
            if kind == SyntaxKind::EMPTY_STMT.raw() {
                seq.extend(RsStmt::cast(child).map(PsiNode::new));
            } else if AnyRsItemElement::KINDS.contains(kind) || RsStmt::can_cast(kind) {
                self.try_register_problem_and_clear_seq(db, holder, block, &mut seq);
            }
        }
        self.try_register_problem_and_clear_seq(db, holder, block, &mut seq);
    }

    /// Reports the empty statements `stmts` collected so far, if any, and clears them.
    fn try_register_problem_and_clear_seq(
        &self,
        db: &RoverDb,
        holder: &mut RsProblemsHolder<'_>,
        block: &PsiNode<RsBlock>,
        stmts: &mut Vec<PsiNode<RsStmt>>,
    ) {
        let Some(first) = stmts.first().cloned() else {
            return;
        };
        let fixes: Vec<Box<dyn LocalQuickFix>> = vec![Box::new(FixRedundantSemicolons {
            element: first.clone(),
        })];
        if let [stmt] = stmts.as_slice() {
            self.register_lint_problem(
                db,
                holder,
                stmt,
                RsBundle::message("inspection.RedundantSemicolons.description.single", &[]),
                RsLintHighlightingType::UNUSED_SYMBOL,
                fixes,
            );
        } else {
            let base = block.text_range().start();
            let last = stmts.last().unwrap_or(&first);
            let range = TextRange::new(
                first.text_range().start() - base,
                last.text_range().end() - base,
            );
            self.register_lint_problem_with_range_in_element(
                db,
                holder,
                block,
                RsBundle::message("inspection.RedundantSemicolons.description.multiple", &[]),
                range,
                RsLintHighlightingType::UNUSED_SYMBOL,
                fixes,
            );
        }
        stmts.clear();
    }
}

impl RsLocalInspectionTool for RsRedundantSemicolonsInspection {
    fn short_name(&self) -> &'static str {
        "RsRedundantSemicolons"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.redundant.semicolons.display.name", &[])
    }

    fn is_syntax_only(&self) -> bool {
        true
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        if let Some(block) = node_of::<RsBlock>(element) {
            self.visit_block(db, &block, holder);
        }
    }
}

impl RsLintInspection for RsRedundantSemicolonsInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::RedundantSemicolons)
    }
}
