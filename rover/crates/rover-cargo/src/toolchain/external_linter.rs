//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/toolchain/ExternalLinter.kt

use std::fmt;

use rover_base::bundle::RsBundle;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ExternalLinter {
    #[default]
    CargoCheck,
    Clippy,
}

impl ExternalLinter {
    pub const DEFAULT: ExternalLinter = ExternalLinter::CargoCheck;

    pub fn title_key(self) -> &'static str {
        match self {
            ExternalLinter::CargoCheck => "rust.external.linter.cargo.check.item",
            ExternalLinter::Clippy => "rust.external.linter.clippy.item",
        }
    }

    pub fn title(self) -> String {
        RsBundle::message(self.title_key(), &[])
    }
}

impl fmt::Display for ExternalLinter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.title())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles() {
        assert_eq!(ExternalLinter::DEFAULT.to_string(), "Cargo Check");
        assert_eq!(ExternalLinter::Clippy.title(), "Clippy");
    }
}
