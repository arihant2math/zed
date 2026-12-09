//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/intentions/RsTomlElementBaseIntentionAction.kt

use rover_db::RoverDb;
use rover_ide::framework::editor::Editor;
use rover_ide::intentions::RsElementBaseIntentionAction;
use rover_syntax::red::SyntaxToken;

use crate::toml::util::toml_plugin_is_abi_compatible;

/// An intention in a `Cargo.toml`. Implementors forward
/// [`RsElementBaseIntentionAction::find_applicable_context`] to
/// [`RsTomlElementBaseIntentionAction::find_applicable_context_checked`] and put the actual lookup
/// into [`RsTomlElementBaseIntentionAction::find_applicable_context_internal`].
pub trait RsTomlElementBaseIntentionAction: RsElementBaseIntentionAction {
    fn find_applicable_context_internal(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<Self::Ctx>;

    fn find_applicable_context_checked(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<Self::Ctx> {
        if !toml_plugin_is_abi_compatible() {
            return None;
        }
        self.find_applicable_context_internal(db, editor, element)
    }
}
