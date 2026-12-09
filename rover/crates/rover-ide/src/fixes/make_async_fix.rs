//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/MakeAsyncFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::ext::AnyRsFunctionOrLambda;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Makes a function or a closure `async`.
#[derive(Debug, Clone)]
pub struct MakeAsyncFix {
    function: AnyRsFunctionOrLambda,
    is_function: bool,
}

impl MakeAsyncFix {
    pub fn new(function: AnyRsFunctionOrLambda) -> MakeAsyncFix {
        let is_function = matches!(function, AnyRsFunctionOrLambda::Function(_));
        MakeAsyncFix {
            function,
            is_function,
        }
    }
}

impl RsQuickFixBase for MakeAsyncFix {
    type Element = AnyRsFunctionOrLambda;

    fn element(&self) -> &AnyRsFunctionOrLambda {
        &self.function
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.make.async", &[])
    }

    fn text(&self) -> String {
        let item = if self.is_function {
            RsBundle::message("intention.name.function", &[])
        } else {
            RsBundle::message("intention.name.lambda", &[])
        };
        RsBundle::message("intention.name.make.async", &[&item])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &AnyRsFunctionOrLambda) {
        todo!()
    }
}
