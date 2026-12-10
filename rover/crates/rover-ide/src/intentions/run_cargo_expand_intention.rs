//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/RunCargoExpandIntention.kt

use std::sync::Arc;

use rover_base::bundle::RsBundle;
use rover_base::cancel::CancellationToken;
use rover_base::notifications::LoggingNotificationSink;
use rover_base::openapiext::CommandLineExt;
use rover_cargo::project::model::CargoProject;
use rover_cargo::project::settings::{RustProjectSettingsService, toolchain};
use rover_cargo::project::workspace::Target;
use rover_cargo::toolchain::tools::{Cargo, CargoExt};
use rover_cargo::toolchain::{CargoCommandLine, EnvironmentVariablesData, RustChannel};
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsItemsOwner, AnyRsMod, RsElementExt as _, RsQualifiedNamedElement as _,
};
use rover_db::RoverDb;
use rover_syntax::red::SyntaxToken;

use crate::actions::rs_build_action::DbCargoProjectContext;
use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

use rover_core::psi::element::PsiElement as _;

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
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<RunCargoExpandIntentionContext> {
        let parent = PsiNode::new(RsNode::from(element.parent()?));
        let mod_ = match parent.ancestor_or_self::<AnyRsItemsOwner>(db)? {
            AnyRsItemsOwner::File(file) => AnyRsMod::File(file),
            AnyRsItemsOwner::ModItem(mod_item) => AnyRsMod::ModItem(mod_item),
            AnyRsItemsOwner::Block(_) | AnyRsItemsOwner::ReplCodeFragment(_) => return None,
        };
        let cargo_project = mod_.cargo_project(db)?;
        let cargo_target = mod_.containing_cargo_target(db)?;
        let crate_relative_path = mod_.crate_relative_path(db)?;
        Some(RunCargoExpandIntentionContext {
            cargo_project,
            cargo_target,
            crate_relative_path,
        })
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: RunCargoExpandIntentionContext) {
        let db = ctx.db;
        let RunCargoExpandIntentionContext {
            cargo_project,
            cargo_target,
            crate_relative_path,
        } = applicable;
        let Some(toolchain) = db
            .try_service::<RustProjectSettingsService>()
            .and_then(|settings| toolchain(&settings))
        else {
            tracing::warn!("cannot run `cargo expand`: no Rust toolchain specified");
            return;
        };
        if Cargo::check_need_install_cargo_expand(Some(&toolchain), &LoggingNotificationSink) {
            return;
        }

        let theme = if is_under_dark_theme() {
            "Dracula"
        } else {
            "GitHub"
        };
        let mut additional_arguments = vec![
            "--color=always".to_owned(),
            format!("--theme={theme}"),
            "--tests".to_owned(),
        ];
        if !crate_relative_path.is_empty() {
            let path = crate_relative_path
                .strip_prefix(PATH_SEPARATOR)
                .unwrap_or(&crate_relative_path);
            additional_arguments.push(path.to_owned());
        }

        let command_line = CargoCommandLine::for_target(
            &cargo_target,
            "expand",
            additional_arguments,
            RustChannel::Default,
            EnvironmentVariablesData::default(),
            false,
        );
        let context = DbCargoProjectContext::new(db);
        let result = toolchain
            .cargo_or_wrapper(Some(cargo_project.working_directory()))
            .to_general_command_line(&context, &command_line)
            .execute(&CancellationToken::never(), None, None, None);
        if let Err(error) = result {
            tracing::error!(
                "failed to expand {}{crate_relative_path}: {error}",
                cargo_target.norm_name()
            );
        }
    }
}

fn is_under_dark_theme() -> bool {
    false
}
