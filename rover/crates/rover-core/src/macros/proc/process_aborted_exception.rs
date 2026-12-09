//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/proc/ProcessAbortedException.kt

use std::io;

/// The proc macro expander process exited while a request was in flight. Carried inside an
/// [`io::Error`] of kind [`io::ErrorKind::UnexpectedEof`].
#[derive(Debug, thiserror::Error)]
#[error("`intellij-rust-helper` is aborted; exit code: {exit_code}")]
pub struct ProcessAbortedException {
    #[source]
    pub cause: io::Error,
    pub exit_code: i32,
}

impl ProcessAbortedException {
    pub fn new(cause: io::Error, exit_code: i32) -> ProcessAbortedException {
        ProcessAbortedException { cause, exit_code }
    }

    pub fn into_io_error(self) -> io::Error {
        io::Error::new(io::ErrorKind::UnexpectedEof, self)
    }

    /// The [`ProcessAbortedException`] carried by `error`, if any.
    pub fn of(error: &io::Error) -> Option<&ProcessAbortedException> {
        error.get_ref()?.downcast_ref::<ProcessAbortedException>()
    }
}
