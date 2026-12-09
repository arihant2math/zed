//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ReplaceWithInclusiveRangeFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::RsPatRangeExt;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsPatRange;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Replaces `a..b` in a range pattern with `a..=b`.
#[derive(Debug, Clone)]
pub struct ReplaceWithInclusiveRangeFix {
    range: PsiNode<RsPatRange>,
    text: Option<String>,
}

impl ReplaceWithInclusiveRangeFix {
    pub fn new(db: &RoverDb, range: PsiNode<RsPatRange>) -> ReplaceWithInclusiveRangeFix {
        let text = ReplaceWithInclusiveRangeFix::inclusive_range_text(db, &range)
            .map(|text| RsBundle::message("intention.name.replace.with2", &[&text]));
        ReplaceWithInclusiveRangeFix { range, text }
    }

    /// `start..=end` for the bounds of `range`, if it has both.
    fn inclusive_range_text(db: &RoverDb, range: &PsiNode<RsPatRange>) -> Option<String> {
        let start = range.start(db)?;
        let end = range.end(db)?;
        Some(format!("{}..={}", start.text(db), end.text(db)))
    }
}

impl RsQuickFixBase for ReplaceWithInclusiveRangeFix {
    type Element = PsiNode<RsPatRange>;

    fn element(&self) -> &PsiNode<RsPatRange> {
        &self.range
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.replace.with.inclusive.range", &[])
    }

    fn text(&self) -> String {
        self.text.clone().unwrap_or_else(|| self.family_name())
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsPatRange>) {
        let db = ctx.db;
        let Some(dotdot) = element.try_syntax_node(db).and_then(|range| range.dotdot()) else {
            return;
        };
        let mut editor = SyntaxEditor::new(element.syntax(db).root());
        editor.replace(dotdot, RsPsiFactory::new().create_dot_dot_eq());
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot replace `..` with `..=`: {error}");
        }
    }
}
