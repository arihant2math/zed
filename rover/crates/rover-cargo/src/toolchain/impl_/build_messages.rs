//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/toolchain/impl/BuildMessages.kt

use rustc_hash::FxHashMap;

use crate::project::workspace::PackageId;

use super::CompilerMessage;

/// Messages produced by building a project, grouped by package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildMessages {
    messages: FxHashMap<PackageId, Vec<CompilerMessage>>,
    pub is_successful: bool,
    /// Reports of build scripts that failed to compile or to run.
    failures: Vec<String>,
}

impl BuildMessages {
    pub fn new(
        messages: FxHashMap<PackageId, Vec<CompilerMessage>>,
        is_successful: bool,
    ) -> BuildMessages {
        BuildMessages {
            messages,
            is_successful,
            failures: Vec::new(),
        }
    }

    pub fn with_failures(self, failures: Vec<String>) -> BuildMessages {
        BuildMessages { failures, ..self }
    }

    pub fn failures(&self) -> &[String] {
        &self.failures
    }

    pub fn failed() -> BuildMessages {
        BuildMessages::new(FxHashMap::default(), false)
    }

    pub fn get(&self, package_id: &str) -> &[CompilerMessage] {
        self.messages.get(package_id).map_or(&[], Vec::as_slice)
    }

    pub fn replace_paths(&self, replacer: impl Fn(&str) -> String) -> BuildMessages {
        let messages = self
            .messages
            .iter()
            .map(|(package_id, messages)| {
                let messages = messages
                    .iter()
                    .map(|message| match message {
                        CompilerMessage::BuildScript(message) => {
                            CompilerMessage::BuildScript(message.convert_paths(&replacer))
                        }
                        CompilerMessage::CompilerArtifact(_) => message.clone(),
                    })
                    .collect();
                (package_id.clone(), messages)
            })
            .collect();
        BuildMessages::new(messages, self.is_successful).with_failures(self.failures.clone())
    }
}

impl Default for BuildMessages {
    fn default() -> BuildMessages {
        BuildMessages::new(FxHashMap::default(), true)
    }
}
