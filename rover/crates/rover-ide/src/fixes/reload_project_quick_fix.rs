//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ReloadProjectQuickFix.kt

use rover_base::bundle::RsBundle;

use crate::framework::action::{ActionContext, LocalQuickFix};

/// Saves all documents and refreshes all Cargo projects.
#[derive(Debug, Clone, Copy, Default)]
pub struct ReloadProjectQuickFix;

impl LocalQuickFix for ReloadProjectQuickFix {
    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.reload.project", &[])
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        if let Some(cargo_projects) = ctx.db.cargo_projects() {
            drop(cargo_projects.refresh_all_projects());
        }
    }
}
