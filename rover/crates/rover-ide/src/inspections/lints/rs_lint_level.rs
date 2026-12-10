//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsLintLevel.kt

/// Rust lint warning levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RsLintLevel {
    /// Warnings are suppressed.
    Allow,
    /// Warnings.
    Warn,
    /// Compiler errors.
    Deny,
    /// Compiler errors, but also forbids changing the lint level afterwards.
    Forbid,
}

impl RsLintLevel {
    pub const ALL: [RsLintLevel; 4] = [
        RsLintLevel::Allow,
        RsLintLevel::Warn,
        RsLintLevel::Deny,
        RsLintLevel::Forbid,
    ];

    pub fn id(self) -> &'static str {
        match self {
            RsLintLevel::Allow => "allow",
            RsLintLevel::Warn => "warn",
            RsLintLevel::Deny => "deny",
            RsLintLevel::Forbid => "forbid",
        }
    }

    pub fn value_for_id(id: &str) -> Option<RsLintLevel> {
        RsLintLevel::ALL.into_iter().find(|level| level.id() == id)
    }

    /// The level set by the lint attribute `name`. `#[expect(..)]` suppresses the lint like
    /// `#[allow(..)]` does; the compiler reports unfulfilled expectations itself.
    pub fn for_attribute(name: &str) -> Option<RsLintLevel> {
        match name {
            "expect" => Some(RsLintLevel::Allow),
            _ => RsLintLevel::value_for_id(name),
        }
    }
}
