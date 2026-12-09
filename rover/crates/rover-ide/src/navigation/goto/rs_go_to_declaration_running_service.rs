//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/navigation/goto/RsGoToDeclarationRunningService.kt

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rover_db::RoverDb;

/// Lets resolution know whether the "go to declaration" action is being executed.
#[derive(Debug, Default)]
pub struct RsGoToDeclarationRunningService {
    is_go_to_declaration_action: AtomicBool,
}

impl RsGoToDeclarationRunningService {
    pub fn get_instance(db: &RoverDb) -> Arc<RsGoToDeclarationRunningService> {
        db.service_or_register(|| Arc::new(RsGoToDeclarationRunningService::default()))
    }

    pub fn is_go_to_declaration_action(&self) -> bool {
        self.is_go_to_declaration_action.load(Ordering::SeqCst)
    }

    /// To be called with `true` before the "go to declaration" action is performed and with
    /// `false` after it.
    pub fn set_go_to_declaration_action(&self, running: bool) {
        self.is_go_to_declaration_action
            .store(running, Ordering::SeqCst);
    }

    /// Marks the "go to declaration" action as running until the guard is dropped.
    pub fn go_to_declaration_action(&self) -> GoToDeclarationActionGuard<'_> {
        self.set_go_to_declaration_action(true);
        GoToDeclarationActionGuard { service: self }
    }
}

#[must_use = "the action stops running when the guard is dropped"]
pub struct GoToDeclarationActionGuard<'a> {
    service: &'a RsGoToDeclarationRunningService,
}

impl Drop for GoToDeclarationActionGuard<'_> {
    fn drop(&mut self) {
        self.service.set_go_to_declaration_action(false);
    }
}
