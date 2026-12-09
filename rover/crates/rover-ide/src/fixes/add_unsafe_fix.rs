//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddUnsafeFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsFunction;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Adds `unsafe` to the block, function or impl containing an element.
#[derive(Debug, Clone)]
pub struct AddUnsafeFix {
    element: PsiNode<RsNode>,
    text: String,
}

impl AddUnsafeFix {
    fn new(element: PsiNode<RsNode>) -> AddUnsafeFix {
        let item = match element.kind() {
            SyntaxKind::BLOCK_EXPR => "block",
            SyntaxKind::IMPL_ITEM => "impl",
            _ => "function",
        };
        let text = RsBundle::message("intention.name.add.unsafe.to", &[&item]);
        AddUnsafeFix { element, text }
    }

    /// The fix for the innermost block, function or impl containing `element`; `None` if it is
    /// a function that cannot be made unsafe.
    pub fn create(db: &RoverDb, element: &PsiNode<RsNode>) -> Option<AddUnsafeFix> {
        todo!()
    }

    /// Whether `unsafe` can be added to `function`: it is not already unsafe, not `main`, not a
    /// test, and the trait function it implements, if any, is unsafe.
    fn is_unsafe_applicable(db: &RoverDb, function: &PsiNode<RsFunction>) -> bool {
        todo!()
    }
}

impl RsQuickFixBase for AddUnsafeFix {
    type Element = PsiNode<RsNode>;

    fn element(&self) -> &PsiNode<RsNode> {
        &self.element
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        self.text.clone()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsNode>) {
        todo!()
    }
}
