//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/RemoveGenericArguments.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::AnyRsMethodOrPath;
use rover_syntax::generated::nodes::RsTypeArgumentList;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Removes the generic arguments from `start_index` to `end_index` (exclusive), in source order.
#[derive(Debug, Clone)]
pub struct RemoveGenericArguments {
    element: AnyRsMethodOrPath,
    start_index: usize,
    end_index: usize,
}

impl RemoveGenericArguments {
    pub fn new(
        element: AnyRsMethodOrPath,
        start_index: usize,
        end_index: usize,
    ) -> RemoveGenericArguments {
        RemoveGenericArguments {
            element,
            start_index,
            end_index,
        }
    }

    /// Removes the arguments in the range of the fix from `type_arguments`, and the whole list
    /// if it becomes empty.
    fn remove_type_parameters(
        &self,
        ctx: &mut ActionContext<'_>,
        type_arguments: &PsiNode<RsTypeArgumentList>,
    ) {
        todo!()
    }
}

impl RsQuickFixBase for RemoveGenericArguments {
    type Element = AnyRsMethodOrPath;

    fn element(&self) -> &AnyRsMethodOrPath {
        &self.element
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.remove.redundant.generic.arguments", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &AnyRsMethodOrPath) {
        todo!()
    }
}
