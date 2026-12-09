//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/buildtool/CargoBuildResult.kt

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CargoBuildResult {
    pub succeeded: bool,
    pub canceled: bool,
    /// Milliseconds since the Unix epoch.
    pub started: i64,
    /// Milliseconds.
    pub duration: i64,
    pub errors: i32,
    pub warnings: i32,
    pub message: String,
}

impl CargoBuildResult {
    pub fn new(
        succeeded: bool,
        canceled: bool,
        started: i64,
        duration: i64,
        errors: i32,
        warnings: i32,
        message: String,
    ) -> CargoBuildResult {
        CargoBuildResult {
            succeeded,
            canceled,
            started,
            duration,
            errors,
            warnings,
            message,
        }
    }
}
