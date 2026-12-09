//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/introduceConstant/ui.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{RsFunctionExt, RsNamedElement};
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsExpr, RsFunction, RsModItem};

pub use crate::framework::refactoring::ExtractConstantUi;
use crate::framework::refactoring::{ChooserCandidate, RefactoringContext};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InsertionCandidate {
    pub context: PsiNode<RsNode>,
    pub parent: PsiNode<RsNode>,
    pub anchor: PsiNode<RsNode>,
}

impl InsertionCandidate {
    pub fn new(
        context: PsiNode<RsNode>,
        parent: PsiNode<RsNode>,
        anchor: PsiNode<RsNode>,
    ) -> InsertionCandidate {
        InsertionCandidate {
            context,
            parent,
            anchor,
        }
    }

    pub fn description(&self, db: &RoverDb) -> String {
        match self.context.kind() {
            SyntaxKind::FUNCTION => {
                let name = self
                    .context
                    .cast::<RsFunction>()
                    .and_then(|it| it.name(db))
                    .unwrap_or_default();
                RsBundle::message("fn.0", &[&name.as_str()])
            }
            SyntaxKind::MOD_ITEM => {
                let name = self
                    .context
                    .cast::<RsModItem>()
                    .and_then(|it| it.name(db))
                    .unwrap_or_default();
                RsBundle::message("mod.0", &[&name.as_str()])
            }
            SyntaxKind::FILE => RsBundle::message("file", &[]),
            kind => unreachable!("unexpected insertion context: {kind:?}"),
        }
    }
}

/// Lets the user choose where to insert the constant introduced for `expr`; `None` if the user
/// cancels.
pub fn show_insertion_chooser(
    ctx: &mut RefactoringContext<'_>,
    expr: &PsiNode<RsExpr>,
) -> Option<InsertionCandidate> {
    let candidates = find_insertion_candidates(ctx.db, expr);
    let line_index = expr.file_id().and_then(|it| ctx.db.line_index(it));
    let chooser_candidates = candidates
        .iter()
        .enumerate()
        .map(|(index, candidate)| {
            let chooser_candidate =
                ChooserCandidate::new(index as u32, candidate.description(ctx.db));
            match &line_index {
                Some(line_index) => chooser_candidate
                    .with_highlight_range(line_index, candidate.parent.text_range()),
                None => chooser_candidate,
            }
        })
        .collect();
    let title = RsBundle::message(
        "popup.title.choose.scope.to.introduce.constant",
        &[&expr.text(ctx.db).as_str()],
    );
    let index = ctx.ui.choose_insertion_point(title, chooser_candidates)?;
    candidates.into_iter().nth(index)
}

fn find_insertion_candidates(db: &RoverDb, expr: &PsiNode<RsExpr>) -> Vec<InsertionCandidate> {
    let mut parent = expr.upcast();
    let mut anchor = expr.upcast();
    let mut points = Vec::new();

    let get_anchor = |parent: &PsiNode<RsNode>, anchor: &PsiNode<RsNode>| {
        let mut found = anchor.clone();
        while let Some(next) = found.parent(db) {
            if next == *parent {
                break;
            }
            found = next;
        }
        found
    };

    let mut module_visited = false;
    while parent.kind() != SyntaxKind::FILE {
        let Some(next) = parent.parent(db) else {
            break;
        };
        parent = next;
        match parent.kind() {
            SyntaxKind::FUNCTION => {
                if !module_visited
                    && let Some(block) = parent.cast::<RsFunction>().and_then(|it| it.block(db))
                {
                    let block = block.upcast();
                    let candidate_anchor = get_anchor(&block, &anchor);
                    points.push(InsertionCandidate::new(
                        parent.clone(),
                        block,
                        candidate_anchor,
                    ));
                    anchor = parent.clone();
                }
            }
            SyntaxKind::MOD_ITEM | SyntaxKind::FILE => {
                let candidate_anchor = get_anchor(&parent, &anchor);
                points.push(InsertionCandidate::new(
                    parent.clone(),
                    parent.clone(),
                    candidate_anchor,
                ));
                anchor = parent.clone();
                module_visited = true;
            }
            _ => {}
        }
    }
    points
}
