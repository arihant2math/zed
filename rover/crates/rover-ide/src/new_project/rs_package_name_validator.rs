//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/newProject/RsPackageNameValidator.kt

use rover_base::bundle::RsBundle;

/// Validates package name while new project creation.
///
/// The corresponding cargo [validation](https://github.com/rust-lang/cargo/blob/eea58f205fd2bbafb19c260c7f9978d3e06c6fd4/src/cargo/ops/cargo_new.rs#L121-L170)
pub struct RsPackageNameValidator;

/// See [is_keyword](https://github.com/rust-lang/cargo/blob/2c6711155232b2d6271bb7147610077c3a8cee65/src/cargo/util/restricted_names.rs#L13) function
const KEYWORDS_BLACKLIST: &[&str] = &[
    "Self", "abstract", "as", "async", "await", "become", "box", "break", "const", "continue",
    "crate", "do", "dyn", "else", "enum", "extern", "false", "final", "fn", "for", "if", "impl",
    "in", "let", "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub", "ref",
    "return", "self", "static", "struct", "super", "trait", "true", "try", "type", "typeof",
    "unsafe", "unsized", "use", "virtual", "where", "while", "yield",
];

/// See [is_conflicting_artifact_name](https://github.com/rust-lang/cargo/blob/2c6711155232b2d6271bb7147610077c3a8cee65/src/cargo/util/restricted_names.rs#L35) function
const BINARY_BLACKLIST: &[&str] = &["deps", "examples", "build", "incremental"];

const WINDOWS_BLACKLIST: &[&str] = &[
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

impl RsPackageNameValidator {
    pub fn validate(name: &str, is_binary: bool) -> Option<String> {
        let first = name.chars().next();
        let Some(first) = first else {
            return Some(RsBundle::message(
                "dialog.message.package.name.can.t.be.empty",
                &[],
            ));
        };
        if KEYWORDS_BLACKLIST.contains(&name) || name == "test" {
            Some(RsBundle::message(
                "dialog.message.name.cannot.be.used.as.crate.name2",
                &[&name],
            ))
        } else if is_binary && BINARY_BLACKLIST.contains(&name) {
            Some(RsBundle::message(
                "dialog.message.name.cannot.be.used.as.crate.name",
                &[&name],
            ))
        } else if first.is_numeric() {
            Some(RsBundle::message(
                "dialog.message.package.names.starting.with.digit.cannot.be.used.as.crate.name",
                &[],
            ))
        } else if !name
            .chars()
            .all(|it| it.is_alphanumeric() || it == '-' || it == '_')
        {
            Some(RsBundle::message(
                "dialog.message.package.names.should.contain.only.letters.digits",
                &[],
            ))
        } else if cfg!(windows) && WINDOWS_BLACKLIST.contains(&name.to_lowercase().as_str()) {
            Some(RsBundle::message(
                "dialog.message.name.reserved.windows.filename",
                &[&name],
            ))
        } else {
            None
        }
    }
}
