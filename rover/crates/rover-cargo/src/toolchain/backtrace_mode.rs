//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/toolchain/BacktraceMode.kt

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum BacktraceMode {
    No,
    #[default]
    Short,
    Full,
}

impl BacktraceMode {
    pub const ALL: [BacktraceMode; 3] =
        [BacktraceMode::No, BacktraceMode::Short, BacktraceMode::Full];

    pub const DEFAULT: BacktraceMode = BacktraceMode::Short;

    pub fn index(self) -> i32 {
        self as i32
    }

    pub fn title(self) -> &'static str {
        match self {
            BacktraceMode::No => "No",
            BacktraceMode::Short => "Short",
            BacktraceMode::Full => "Full",
        }
    }

    pub fn from_index(index: i32) -> BacktraceMode {
        BacktraceMode::ALL
            .into_iter()
            .find(|mode| mode.index() == index)
            .unwrap_or(BacktraceMode::DEFAULT)
    }
}

impl fmt::Display for BacktraceMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.title())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_index() {
        assert_eq!(BacktraceMode::from_index(0), BacktraceMode::No);
        assert_eq!(BacktraceMode::from_index(2), BacktraceMode::Full);
        assert_eq!(BacktraceMode::from_index(42), BacktraceMode::Short);
        assert_eq!(BacktraceMode::Full.to_string(), "Full");
    }
}
