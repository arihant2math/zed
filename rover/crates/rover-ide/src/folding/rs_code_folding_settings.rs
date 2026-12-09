//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/folding/RsCodeFoldingSettings.kt

use std::sync::Arc;

use rover_db::RoverDb;

/// The code folding settings of Rust. The persistent implementation is
/// [`RsCodeFoldingSettingsImpl`](crate::folding::impl_::RsCodeFoldingSettingsImpl).
pub trait RsCodeFoldingSettings: Send + Sync {
    fn collapsible_one_line_methods(&self) -> bool;

    fn set_collapsible_one_line_methods(&mut self, value: bool);
}

impl dyn RsCodeFoldingSettings {
    /// The settings service of `db`. Call it as `<dyn RsCodeFoldingSettings>::get_instance(db)`.
    pub fn get_instance(db: &RoverDb) -> Arc<dyn RsCodeFoldingSettings> {
        db.service::<dyn RsCodeFoldingSettings>()
    }
}
