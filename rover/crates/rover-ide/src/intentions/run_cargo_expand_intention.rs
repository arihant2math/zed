//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/RunCargoExpandIntention.kt

use std::sync::Arc;

use rover_base::bundle::RsBundle;
use rover_cargo::project::model::CargoProject;
use rover_cargo::project::workspace::Target;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxToken;

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Runs `cargo expand` for the module at the caret.
#[derive(Debug, Clone, Copy, Default)]
pub struct RunCargoExpandIntention;

#[derive(Debug, Clone)]
pub struct RunCargoExpandIntentionContext {
    pub cargo_project: Arc<CargoProject>,
    pub cargo_target: Target,
    pub crate_relative_path: String,
}

const PATH_SEPARATOR: &str = "::";

impl RsElementBaseIntentionAction for RunCargoExpandIntention {
    type Ctx = RunCargoExpandIntentionContext;

    fn text(&self) -> String {
        RsBundle::message(
            "intention.name.show.result.macro.expansion.cargo.expand",
            &[],
        )
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn function_like_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn starts_in_write_action(&self) -> bool {
        false
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<RunCargoExpandIntentionContext> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: RunCargoExpandIntentionContext) {
        todo!()
    }
}
