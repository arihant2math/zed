//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ConvertMalformedCfgNotPatternToCfgAllPatternFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsMetaItem, RsMetaItemArgs};

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Replaces `not(a, b)` in a `cfg` predicate with `all(not(a), not(b))`.
#[derive(Debug, Clone)]
pub struct ConvertMalformedCfgNotPatternToCfgAllPatternFix {
    element: PsiNode<RsMetaItem>,
    fix_text: String,
}

impl ConvertMalformedCfgNotPatternToCfgAllPatternFix {
    fn new(db: &RoverDb, element: PsiNode<RsMetaItem>) -> ConvertMalformedCfgNotPatternToCfgAllPatternFix {
        let fix_text = ConvertMalformedCfgNotPatternToCfgAllPatternFix::fix_text(db, &element);
        ConvertMalformedCfgNotPatternToCfgAllPatternFix { element, fix_text }
    }

    /// "Convert to `all(not(a), not(b))`", or nothing if `element` has no arguments.
    fn fix_text(db: &RoverDb, element: &PsiNode<RsMetaItem>) -> String {
        todo!()
    }

    /// `all(not(a), not(b))` for the arguments `a, b`.
    fn convert_to_all_pattern_with_negated_arguments(
        db: &RoverDb,
        meta_item_list: &PsiNode<RsMetaItemArgs>,
    ) -> String {
        todo!()
    }

    /// The fix for `element` if it is a meta item with more than one argument list.
    pub fn create_if_compatible(
        db: &RoverDb,
        element: &PsiNode<RsMetaItem>,
    ) -> Option<ConvertMalformedCfgNotPatternToCfgAllPatternFix> {
        todo!()
    }
}

impl RsQuickFixBase for ConvertMalformedCfgNotPatternToCfgAllPatternFix {
    type Element = PsiNode<RsMetaItem>;

    fn element(&self) -> &PsiNode<RsMetaItem> {
        &self.element
    }

    fn family_name(&self) -> String {
        RsBundle::message(
            "intention.family.name.convert.not.b.cfg.pattern.to.all.not.not.b",
            &[],
        )
    }

    fn text(&self) -> String {
        self.fix_text.clone()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsMetaItem>) {
        todo!()
    }
}
