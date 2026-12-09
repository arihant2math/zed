//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddAsyncAttributeFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{AnyRsElement, PsiNode};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsFunction;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Adds `#[async_recursion]` to a recursive async function and imports the attribute.
#[derive(Debug, Clone)]
pub struct AddAsyncRecursionAttributeFix {
    function: PsiNode<RsFunction>,
}

impl AddAsyncRecursionAttributeFix {
    fn new(function: PsiNode<RsFunction>) -> AddAsyncRecursionAttributeFix {
        AddAsyncRecursionAttributeFix { function }
    }

    /// The fix for `function` if its crate depends on `async_recursion`.
    pub fn create_if_compatible(
        db: &RoverDb,
        function: &PsiNode<RsFunction>,
    ) -> Option<AddAsyncRecursionAttributeFix> {
        let context = AnyRsElement::from(function.clone());
        AddAsyncRecursionAttributeFix::has_async_recursion_dependency(db, &context)
            .then(|| AddAsyncRecursionAttributeFix::new(function.clone()))
    }

    fn has_async_recursion_dependency(db: &RoverDb, context: &AnyRsElement) -> bool {
        todo!()
    }
}

impl RsQuickFixBase for AddAsyncRecursionAttributeFix {
    type Element = PsiNode<RsFunction>;

    fn element(&self) -> &PsiNode<RsFunction> {
        &self.function
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.add.async.recursion.attribute", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsFunction>) {
        todo!()
    }
}
