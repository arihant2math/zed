//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/MacroExpansionTaskListener.kt

use rover_db::RoverDb;
use rover_db::events::SubscriptionId;

pub trait MacroExpansionTaskListener: Send + Sync {
    fn on_macro_expansion_task_finished(&self);
}

impl<F: Fn() + Send + Sync> MacroExpansionTaskListener for F {
    fn on_macro_expansion_task_finished(&self) {
        self()
    }
}

/// The event emitted on [`RoverDb::events`] when a macro expansion task finishes, IntelliJ's
/// `MACRO_EXPANSION_TASK_TOPIC`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct MacroExpansionTaskFinished;

impl MacroExpansionTaskFinished {
    pub fn subscribe(
        db: &RoverDb,
        listener: impl MacroExpansionTaskListener + 'static,
    ) -> SubscriptionId {
        db.events()
            .subscribe(move |_: &MacroExpansionTaskFinished| {
                listener.on_macro_expansion_task_finished()
            })
    }

    pub fn emit(db: &RoverDb) {
        db.events().emit(&MacroExpansionTaskFinished);
    }
}
