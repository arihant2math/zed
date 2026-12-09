//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/CargoTomlPsiPattern.kt

use rover_base::user_data::Key;
use rover_core::lang_core::DbPsiPattern;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::pattern::{PsiPattern, psi_element_of};
use rover_syntax::red::SyntaxElement;
use rover_syntax::toml_syntax::{TomlKey, TomlKeyValue};

const TOML_KEY_CONTEXT_NAME: Key<SyntaxElement> = Key::new("key");
const TOML_KEY_VALUE_CONTEXT_NAME: Key<SyntaxElement> = Key::new("keyValue");
const PACKAGE_URL_ATTRIBUTES: &[&str] = &["homepage", "repository", "documentation"];

/// Patterns of elements of `Cargo.toml`.
///
/// Every element of a tree lives in the same file, so the requirement to be in `Cargo.toml` (or
/// `Xargo.toml`) is checked once by the returned [`DbPsiPattern`]; nested patterns built by
/// [`cargo_toml_psi_element`] only describe the syntax.
pub struct CargoTomlPsiPattern;

impl CargoTomlPsiPattern {
    /// Any element inside any `TomlKey` in `Cargo.toml`.
    pub fn in_key() -> DbPsiPattern {
        todo!()
    }

    pub fn in_value_with_key(key: &str) -> DbPsiPattern {
        todo!()
    }

    fn on_dependency_table_header() -> PsiPattern {
        todo!()
    }

    fn on_dependency_table() -> PsiPattern {
        todo!()
    }

    /// ```toml
    /// [dependencies]
    /// regex = "1"
    ///   ^
    /// ```
    pub fn on_dependency_key() -> DbPsiPattern {
        todo!()
    }

    fn on_specific_dependency_table() -> PsiPattern {
        todo!()
    }

    /// ```toml
    /// [dependencies.regex]
    ///                 ^
    /// ```
    pub fn on_specific_dependency_header_key() -> DbPsiPattern {
        todo!()
    }

    /// Any element inside [`CargoTomlPsiPattern::on_specific_dependency_header_key`].
    pub fn in_specific_dependency_header_key() -> DbPsiPattern {
        todo!()
    }

    /// Any element inside [`CargoTomlPsiPattern::on_dependency_key_value`].
    /// This pattern doesn't permit nested key-values, e.g. it doesn't match
    ///
    /// ```toml
    /// [dependencies]
    /// regex = { version = "1" }
    ///                   ^
    /// ```
    pub fn in_dependency_key_value() -> DbPsiPattern {
        todo!()
    }

    /// ```toml
    /// [dependencies]
    /// regex = "1"
    ///       ^
    /// ```
    fn on_dependency_key_value() -> PsiPattern {
        todo!()
    }

    /// Any element inside [`CargoTomlPsiPattern::on_specific_dependency_key_value`].
    pub fn in_specific_dependency_key_value() -> DbPsiPattern {
        todo!()
    }

    /// ```toml
    /// [dependencies.regex]
    /// version = "1"
    ///         ^
    /// ```
    ///
    /// or
    ///
    /// ```toml
    /// [dependencies]
    /// regex = { version = "1" }
    ///                   ^
    /// ```
    fn on_specific_dependency_key_value() -> PsiPattern {
        todo!()
    }

    /// ```toml
    /// [workspace]
    /// members = [ "path/to/crate" ]
    ///               #^
    /// ```
    pub fn workspace_path() -> DbPsiPattern {
        todo!()
    }

    /// ```toml
    /// [package]
    /// workspace = "path/to/root/crate"
    ///                #^
    /// ```
    pub fn package_workspace_path() -> DbPsiPattern {
        todo!()
    }

    /// ```toml
    /// [dependencies]
    /// dependency_name = { path = "path/to/dependency" }
    ///                                 #^
    /// ```
    ///
    /// or
    ///
    /// ```toml
    /// [package]
    /// path = "path/to/file.rs"
    ///             #^
    /// ```
    pub fn path() -> DbPsiPattern {
        todo!()
    }

    /// ```toml
    /// [package]
    /// build = "build.rs"
    ///           #^
    /// ```
    pub fn build_path() -> DbPsiPattern {
        todo!()
    }

    /// ```toml
    /// [features]
    /// foo = []
    ///      #^
    /// ```
    fn on_feature_dependency_array() -> PsiPattern {
        todo!()
    }

    pub fn in_feature_dependency_array() -> DbPsiPattern {
        todo!()
    }

    /// ```toml
    /// [features]
    /// foo = []
    /// bar = [ "foo" ]
    ///         #^
    /// ```
    pub fn on_feature_dependency_literal() -> DbPsiPattern {
        todo!()
    }

    /// ```toml
    /// [dependencies]
    /// foo = { }
    ///       #^
    /// ```
    ///
    /// ```toml
    /// [dependencies.foo]
    ///
    /// #^
    /// ```
    pub fn on_dependency() -> PsiPattern {
        todo!()
    }

    /// ```toml
    /// [dependencies]
    /// foo = { $name = [] }
    ///         #^
    /// ```
    ///
    /// ```toml
    /// [dependencies.foo]
    /// $name = []
    /// #^
    /// ```
    pub fn dependency_property(name: &str) -> PsiPattern {
        todo!()
    }

    /// ```toml
    /// [dependencies]
    /// foo = { version = "*", features = [] }
    ///                                  #^
    /// ```
    ///
    /// ```toml
    /// [dependencies.foo]
    /// features = []
    ///           #^
    /// ```
    fn on_dependency_package_feature_array() -> PsiPattern {
        todo!()
    }

    pub fn in_dependency_package_feature_array() -> DbPsiPattern {
        todo!()
    }

    /// ```toml
    /// [dependencies]
    /// foo = { version = "" }
    ///                  #^
    /// ```
    pub fn in_dependency_inline_table_version() -> DbPsiPattern {
        todo!()
    }

    pub fn in_dependency_table_key() -> DbPsiPattern {
        todo!()
    }

    /// ```toml
    /// [dependencies]
    /// foo = { version = "*", features = ["bar"] }
    ///                                    #^
    /// ```
    ///
    /// ```toml
    /// [dependencies.foo]
    /// features = ["bar"]
    ///             #^
    /// ```
    pub fn on_dependency_package_feature() -> DbPsiPattern {
        todo!()
    }

    pub fn dependency_git_url() -> DbPsiPattern {
        todo!()
    }

    pub fn package_url() -> DbPsiPattern {
        todo!()
    }

    fn cargo_toml_string_literal() -> PsiPattern {
        todo!()
    }

    fn toml_key_value(key: &str) -> PsiPattern {
        psi_element_of::<TomlKeyValue>().with_child(psi_element_of::<TomlKey>().with_text(key))
    }

    fn toml_table(key: &str) -> PsiPattern {
        todo!()
    }
}

/// `psiElement<I>()` in `Cargo.toml`, without the file condition checked by [`in_cargo_toml`].
fn cargo_toml_psi_element<I: AstNode>() -> PsiPattern {
    psi_element_of::<I>()
}

/// [`cargo_toml_psi_element`] that puts the matched element into the processing context under
/// `context_name`.
fn cargo_toml_psi_element_with_context_name<I: AstNode>(
    context_name: Key<SyntaxElement>,
) -> PsiPattern {
    todo!()
}

/// Requires the matched element to be in `Cargo.toml` or `Xargo.toml`.
fn in_cargo_toml(pattern: PsiPattern) -> DbPsiPattern {
    DbPsiPattern::new(pattern, "inVirtualFile", |db, element, _| {
        is_in_cargo_toml(db, element)
    })
}

fn is_in_cargo_toml(db: &RoverDb, element: &SyntaxElement) -> bool {
    todo!()
}
