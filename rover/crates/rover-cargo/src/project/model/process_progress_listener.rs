//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/project/model/ProcessProgressListener.kt

use rover_base::openapiext::ProcessListener;

/// A process listener that can also report problems to the progress of a running task.
pub trait ProcessProgressListener: ProcessListener {
    fn error(&self, title: &str, message: &str);

    fn warning(&self, title: &str, message: &str);
}
