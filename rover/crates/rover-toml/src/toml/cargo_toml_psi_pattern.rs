//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/CargoTomlPsiPattern.kt

use rover_base::user_data::Key;
use rover_cargo::cargo::CargoConstants;
use rover_core::lang_core::DbPsiPattern;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::pattern::{PsiPattern, psi_element, psi_element_of, psi_element_of_kind};
use rover_syntax::red::SyntaxElement;
use rover_syntax::toml_syntax::{
    TomlArray, TomlHeaderOwner, TomlInlineTable, TomlKey, TomlKeySegment, TomlKeyValue,
    TomlLiteral, TomlLiteralKind, TomlSyntaxKind, TomlTable, TomlTableHeader,
};

use super::util::{UtilTomlKeySegmentExt, UtilTomlTableHeaderExt};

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
        in_cargo_toml(psi_element().with_parent(cargo_toml_psi_element::<TomlKeySegment>()))
    }

    /// Any element inside the value of a key-value in `Cargo.toml`.
    pub fn in_value() -> DbPsiPattern {
        in_cargo_toml(
            psi_element()
                .inside(psi_element_of::<TomlKeyValue>())
                .and_not(psi_element().inside(psi_element_of::<TomlKey>())),
        )
    }

    pub fn in_value_with_key(key: &str) -> DbPsiPattern {
        in_cargo_toml(psi_element().inside(CargoTomlPsiPattern::toml_key_value(key)))
    }

    fn on_dependency_table_header() -> PsiPattern {
        cargo_toml_psi_element::<TomlTableHeader>().with("dependenciesCondition", |element| {
            cast::<TomlTableHeader>(element)
                .is_some_and(|header| header.is_dependency_list_header())
        })
    }

    fn on_dependency_table() -> PsiPattern {
        cargo_toml_psi_element::<TomlTable>()
            .with_child(CargoTomlPsiPattern::on_dependency_table_header())
    }

    /// ```toml
    /// [dependencies]
    /// regex = "1"
    ///   ^
    /// ```
    pub fn on_dependency_key() -> DbPsiPattern {
        in_cargo_toml(
            cargo_toml_psi_element::<TomlKeySegment>()
                .with_super_parent(3, CargoTomlPsiPattern::on_dependency_table()),
        )
    }

    fn on_specific_dependency_table() -> PsiPattern {
        cargo_toml_psi_element::<TomlTable>().with_child(psi_element_of::<TomlTableHeader>().with(
            "specificDependencyCondition",
            |element| {
                cast::<TomlTableHeader>(element)
                    .is_some_and(|header| header.is_specific_dependency_table_header())
            },
        ))
    }

    /// ```toml
    /// [dependencies.regex]
    ///                 ^
    /// ```
    pub fn on_specific_dependency_header_key() -> DbPsiPattern {
        in_cargo_toml(CargoTomlPsiPattern::on_specific_dependency_header_key_pattern())
    }

    /// Any element inside [`CargoTomlPsiPattern::on_specific_dependency_header_key`].
    pub fn in_specific_dependency_header_key() -> DbPsiPattern {
        in_cargo_toml(
            psi_element()
                .with_parent(CargoTomlPsiPattern::on_specific_dependency_header_key_pattern()),
        )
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
        in_cargo_toml(
            psi_element()
                .inside(psi_element_of::<TomlKeyValue>().save(TOML_KEY_VALUE_CONTEXT_NAME))
                .with_context("dependencyKeyValueCondition", |_, context| {
                    context
                        .get(&TOML_KEY_VALUE_CONTEXT_NAME)
                        .is_some_and(|key_value| {
                            CargoTomlPsiPattern::on_dependency_key_value().accepts(&key_value)
                        })
                }),
        )
    }

    /// ```toml
    /// [dependencies]
    /// regex = "1"
    ///       ^
    /// ```
    fn on_dependency_key_value() -> PsiPattern {
        cargo_toml_psi_element::<TomlKeyValue>()
            .with_parent(CargoTomlPsiPattern::on_dependency_table())
    }

    /// Any element inside [`CargoTomlPsiPattern::on_specific_dependency_key_value`].
    pub fn in_specific_dependency_key_value() -> DbPsiPattern {
        in_cargo_toml(
            psi_element()
                .inside(psi_element_of::<TomlKeyValue>().save(TOML_KEY_VALUE_CONTEXT_NAME))
                .with_context("specificDependencyKeyValueCondition", |_, context| {
                    context
                        .get(&TOML_KEY_VALUE_CONTEXT_NAME)
                        .is_some_and(|key_value| {
                            CargoTomlPsiPattern::on_specific_dependency_key_value()
                                .accepts(&key_value)
                        })
                }),
        )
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
        cargo_toml_psi_element::<TomlKeyValue>()
            .with_parent(
                CargoTomlPsiPattern::on_specific_dependency_table()
                    .or(psi_element_of::<TomlInlineTable>()
                        .with_super_parent(2, CargoTomlPsiPattern::on_dependency_table())),
            )
            .and_not(prev_key_value_has_error())
    }

    /// ```toml
    /// [workspace]
    /// members = [ "path/to/crate" ]
    ///               #^
    /// ```
    pub fn workspace_path() -> DbPsiPattern {
        in_cargo_toml(
            cargo_toml_psi_element::<TomlLiteral>().with_parent(
                psi_element_of::<TomlArray>().with_parent(
                    psi_element_of::<TomlKeyValue>()
                        .with_parent(CargoTomlPsiPattern::toml_table("workspace")),
                ),
            ),
        )
    }

    /// ```toml
    /// [package]
    /// workspace = "path/to/root/crate"
    ///                #^
    /// ```
    pub fn package_workspace_path() -> DbPsiPattern {
        in_cargo_toml(
            cargo_toml_psi_element::<TomlLiteral>().with_parent(
                CargoTomlPsiPattern::toml_key_value("workspace")
                    .with_parent(CargoTomlPsiPattern::toml_table("package")),
            ),
        )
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
        in_cargo_toml(
            CargoTomlPsiPattern::cargo_toml_string_literal()
                .with_parent(CargoTomlPsiPattern::toml_key_value("path")),
        )
    }

    /// ```toml
    /// [package]
    /// build = "build.rs"
    ///           #^
    /// ```
    pub fn build_path() -> DbPsiPattern {
        in_cargo_toml(
            CargoTomlPsiPattern::cargo_toml_string_literal().with_parent(
                CargoTomlPsiPattern::toml_key_value("build")
                    .with_parent(CargoTomlPsiPattern::toml_table("package")),
            ),
        )
    }

    /// ```toml
    /// [features]
    /// foo = []
    ///      #^
    /// ```
    fn on_feature_dependency_array() -> PsiPattern {
        psi_element_of::<TomlArray>()
            .with_super_parent(1, psi_element_of::<TomlKeyValue>())
            .with_super_parent(2, CargoTomlPsiPattern::toml_table("features"))
    }

    pub fn in_feature_dependency_array() -> DbPsiPattern {
        in_cargo_toml(psi_element().inside(CargoTomlPsiPattern::on_feature_dependency_array()))
    }

    /// ```toml
    /// [features]
    /// foo = []
    /// bar = [ "foo" ]
    ///         #^
    /// ```
    pub fn on_feature_dependency_literal() -> DbPsiPattern {
        in_cargo_toml(
            CargoTomlPsiPattern::cargo_toml_string_literal()
                .with_parent(CargoTomlPsiPattern::on_feature_dependency_array()),
        )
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
        psi_element_of::<TomlKeyValue>().with_parent(
            psi_element_of::<TomlInlineTable>()
                .with_super_parent(2, CargoTomlPsiPattern::on_dependency_table())
                .or(CargoTomlPsiPattern::on_specific_dependency_table()),
        )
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
        let name = name.to_owned();
        psi_element_of::<TomlKeyValue>()
            .with("name", move |element| {
                cast::<TomlKeyValue>(element)
                    .and_then(|key_value| key_value_name(&key_value))
                    .is_some_and(|key| key == name)
            })
            .with_parent(
                psi_element_of::<TomlInlineTable>()
                    .with_super_parent(2, CargoTomlPsiPattern::on_dependency_table())
                    .or(CargoTomlPsiPattern::on_specific_dependency_table()),
            )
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
        psi_element_of::<TomlArray>()
            .with_parent(CargoTomlPsiPattern::dependency_property("features"))
    }

    pub fn in_dependency_package_feature_array() -> DbPsiPattern {
        in_cargo_toml(
            psi_element().inside(CargoTomlPsiPattern::on_dependency_package_feature_array()),
        )
    }

    /// ```toml
    /// [dependencies]
    /// foo = { version = "" }
    ///                  #^
    /// ```
    pub fn in_dependency_inline_table_version() -> DbPsiPattern {
        in_cargo_toml(
            psi_element().inside(
                CargoTomlPsiPattern::cargo_toml_string_literal()
                    .with_parent(CargoTomlPsiPattern::dependency_property("version")),
            ),
        )
    }

    pub fn in_dependency_table_key() -> DbPsiPattern {
        in_cargo_toml(
            psi_element()
                .inside(CargoTomlPsiPattern::on_dependency())
                .with_parent(cargo_toml_psi_element::<TomlKeySegment>())
                .with_super_parent(
                    3,
                    cargo_toml_psi_element::<TomlKeyValue>().and_not(prev_key_value_has_error()),
                ),
        )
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
        in_cargo_toml(
            CargoTomlPsiPattern::cargo_toml_string_literal()
                .with_parent(CargoTomlPsiPattern::on_dependency_package_feature_array()),
        )
    }

    pub fn dependency_git_url() -> DbPsiPattern {
        in_cargo_toml(
            CargoTomlPsiPattern::cargo_toml_string_literal()
                .with_parent(CargoTomlPsiPattern::dependency_property("git")),
        )
    }

    pub fn package_url() -> DbPsiPattern {
        in_cargo_toml(
            CargoTomlPsiPattern::cargo_toml_string_literal().with_parent(
                psi_element_of::<TomlKeyValue>()
                    .with_parent(CargoTomlPsiPattern::toml_table("package"))
                    .with("name", |element| {
                        cast::<TomlKeyValue>(element)
                            .and_then(|key_value| key_value_name(&key_value))
                            .is_some_and(|key| PACKAGE_URL_ATTRIBUTES.contains(&key.as_str()))
                    }),
            ),
        )
    }

    fn cargo_toml_string_literal() -> PsiPattern {
        cargo_toml_psi_element::<TomlLiteral>().with("stringLiteral", |element| {
            cast::<TomlLiteral>(element)
                .is_some_and(|literal| matches!(literal.kind(), Some(TomlLiteralKind::String(_))))
        })
    }

    fn on_specific_dependency_header_key_pattern() -> PsiPattern {
        cargo_toml_psi_element_with_context_name::<TomlKeySegment>(TOML_KEY_CONTEXT_NAME)
            .with_super_parent(
                2,
                psi_element_of::<TomlTableHeader>().with_context(
                    "specificDependencyCondition",
                    |element, context| {
                        let Some(key) = context.get(&TOML_KEY_CONTEXT_NAME) else {
                            return false;
                        };
                        let Some(header) = cast::<TomlTableHeader>(element) else {
                            return false;
                        };
                        let names: Vec<TomlKeySegment> = header
                            .key()
                            .map(|key| key.segments().collect())
                            .unwrap_or_default();
                        let is_dependency_parent = names
                            .len()
                            .checked_sub(2)
                            .is_some_and(|index| names[index].is_dependency_key());
                        is_dependency_parent
                            && names
                                .last()
                                .is_some_and(|last| key.as_node() == Some(last.syntax()))
                    },
                ),
            )
    }

    fn toml_key_value(key: &str) -> PsiPattern {
        psi_element_of::<TomlKeyValue>().with_child(psi_element_of::<TomlKey>().with_text(key))
    }

    fn toml_table(key: &str) -> PsiPattern {
        let key = key.to_owned();
        psi_element_of::<TomlTable>().with(&format!("WithName ({key})"), move |element| {
            let Some(header) = cast::<TomlTable>(element).and_then(|table| table.header()) else {
                return false;
            };
            let mut segments = header.key().map(|key| key.segments()).into_iter().flatten();
            match (segments.next(), segments.next()) {
                (Some(segment), None) => segment.syntax().text() == key,
                _ => false,
            }
        })
    }
}

fn cast<N: AstNode>(element: &SyntaxElement) -> Option<N> {
    element.as_node().and_then(|node| N::cast(node.clone()))
}

/// The dotted name of the key of `key_value`.
fn key_value_name(key_value: &TomlKeyValue) -> Option<String> {
    let key = key_value.key()?;
    let names: Vec<String> = key
        .segments()
        .map(|segment| segment.name().unwrap_or_default())
        .collect();
    Some(names.join("."))
}

/// An element whose previous sibling, skipping whitespace, is a key-value with an error element.
fn prev_key_value_has_error() -> PsiPattern {
    let whitespace = psi_element_of_kind(TomlSyntaxKind::WHITESPACE.raw())
        .or(psi_element_of_kind(TomlSyntaxKind::NEWLINE.raw()));
    psi_element().with_prev_sibling_skipping(
        whitespace,
        psi_element_of::<TomlKeyValue>().with_child(
            psi_element_of_kind(TomlSyntaxKind::ERROR.raw())
                .with("error", |element| element.as_node().is_some()),
        ),
    )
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
    cargo_toml_psi_element::<I>().save(context_name)
}

/// Requires the matched element to be in `Cargo.toml` or `Xargo.toml`.
fn in_cargo_toml(pattern: PsiPattern) -> DbPsiPattern {
    DbPsiPattern::new(pattern, "inVirtualFile", |db, element, _| {
        is_in_cargo_toml(db, element)
    })
}

fn is_in_cargo_toml(db: &RoverDb, element: &SyntaxElement) -> bool {
    element
        .file_id()
        .and_then(|file_id| db.file_path(file_id))
        .is_some_and(|path| {
            matches!(
                path.name(),
                CargoConstants::MANIFEST_FILE | CargoConstants::XARGO_MANIFEST_FILE
            )
        })
}

#[cfg(test)]
mod tests {
    use rover_base::ids::FileId;
    use rover_syntax::toml_syntax::parse_toml_file;

    use super::*;

    fn find(text: &str, kind: TomlSyntaxKind) -> SyntaxElement {
        let file = parse_toml_file(TEXT, FileId::from(0));
        file.syntax()
            .descendants_with_tokens()
            .find(|element| element.kind() == kind.raw() && element.text() == text)
            .unwrap()
    }

    const TEXT: &str = "[dependencies]\nregex = \"1\"\nfoo = { version = \"2\", features = [\"a\"] }\n\n[dependencies.bar]\ngit = \"url\"\n\n[features]\nx = [\"y\"]\n";

    #[test]
    fn dependency_patterns() {
        let regex = find("regex = \"1\"", TomlSyntaxKind::TOML_KEY_VALUE);
        assert!(CargoTomlPsiPattern::on_dependency_key_value().accepts(&regex));
        assert!(!CargoTomlPsiPattern::on_specific_dependency_key_value().accepts(&regex));

        let version = find("version = \"2\"", TomlSyntaxKind::TOML_KEY_VALUE);
        assert!(CargoTomlPsiPattern::on_specific_dependency_key_value().accepts(&version));
        assert!(CargoTomlPsiPattern::dependency_property("version").accepts(&version));
        assert!(!CargoTomlPsiPattern::dependency_property("git").accepts(&version));

        let git = find("git = \"url\"", TomlSyntaxKind::TOML_KEY_VALUE);
        assert!(CargoTomlPsiPattern::dependency_property("git").accepts(&git));
        assert!(CargoTomlPsiPattern::on_dependency().accepts(&git));
        assert!(!CargoTomlPsiPattern::on_dependency().accepts(&regex));
    }

    #[test]
    fn feature_patterns() {
        let array = find("[\"y\"]", TomlSyntaxKind::TOML_ARRAY);
        assert!(CargoTomlPsiPattern::on_feature_dependency_array().accepts(&array));
        let features = find("[\"a\"]", TomlSyntaxKind::TOML_ARRAY);
        assert!(CargoTomlPsiPattern::on_dependency_package_feature_array().accepts(&features));
        assert!(!CargoTomlPsiPattern::on_feature_dependency_array().accepts(&features));
    }

    #[test]
    fn specific_header_key() {
        let bar = find("bar", TomlSyntaxKind::TOML_KEY_SEGMENT);
        assert!(CargoTomlPsiPattern::on_specific_dependency_header_key_pattern().accepts(&bar));
        let dependencies = find("dependencies", TomlSyntaxKind::TOML_KEY_SEGMENT);
        assert!(
            !CargoTomlPsiPattern::on_specific_dependency_header_key_pattern()
                .accepts(&dependencies)
        );
    }
}
