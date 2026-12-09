//! Ported from intellij-rust: src/main/kotlin/org/rust/openapiext/TaskResult.kt

/// The outcome of a background task, with a user-facing failure reason and optional details.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskResult<T> {
    Ok(T),
    Err {
        reason: String,
        message: Option<String>,
    },
}

impl<T> TaskResult<T> {
    pub fn err(reason: impl Into<String>, message: Option<String>) -> TaskResult<T> {
        TaskResult::Err {
            reason: reason.into(),
            message,
        }
    }
}
