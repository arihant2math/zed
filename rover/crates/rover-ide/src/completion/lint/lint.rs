//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/lint/Lint.kt

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Lint {
    pub name: &'static str,
    pub is_group: bool,
}

impl Lint {
    pub const fn new(name: &'static str, is_group: bool) -> Lint {
        Lint { name, is_group }
    }
}
