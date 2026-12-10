//! `Cargo.toml` support driven by the bundled Cargo manifest schema: completion and validation
//! of tables and keys, workspace inheritance (completion, resolve, inlay hints) and redundant
//! dependency renames.

use std::sync::Arc;

use indexmap::IndexMap;
use rover_base::openapiext::set_unit_test_mode;
use rover_ide::framework::{InlayHint, InlayHintPresentation};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::toml_syntax::TomlKeyValue;
use rover_test_harness::file_tree::file_tree_from_text;
use rover_test_harness::fixture::TestConfig;
use rover_test_harness::harness::{CargoTomlTestBase, HighlightFlags, RsCompletionTestBase};
use rover_toml::resolve::{CargoTomlReference, CargoTomlReferenceContributor};
use rover_toml::toml::CargoTomlWorkspaceInlayHintsProvider;

use crate::engine::RoverEngine;
use crate::toml::crates::with_mocked_crates;

fn engine() -> Arc<RoverEngine> {
    set_unit_test_mode(true);
    Arc::new(RoverEngine::new())
}

fn schema() -> CargoTomlTestBase {
    CargoTomlTestBase::with_inspection("CargoTomlSchema").hooks(engine())
}

fn completion() -> CargoTomlTestBase {
    CargoTomlTestBase::new().hooks(engine())
}

const WORKSPACE_ROOT: &str = r#"
    [workspace]
    members = ["member"]

    [workspace.package]
    version = "0.3.0"
    edition = "2021"

    [workspace.dependencies]
    serde = "1.0.210"
    tokio = { version = "1.40", features = ["full"] }

    [workspace.lints.rust]
    unsafe_code = "forbid"
"#;

fn workspace_tree(member: &str) -> String {
    format!("//- Cargo.toml\n{WORKSPACE_ROOT}\n//- member/Cargo.toml\n{member}")
}

#[test]
fn lints_inherited_from_workspace_are_valid() {
    schema().check_by_text(
        r#"
        [package]
        name = "app"
        version.workspace = true
        edition = { workspace = true }

        [lints]
        workspace = true
    "#,
        HighlightFlags::default(),
    );
}

#[test]
fn features_declared_as_array_of_tables() {
    schema().check_by_text(
        r#"
        [[<error descr="`features` cannot be declared as an array of tables">features</error>]]
        default = []
    "#,
        HighlightFlags::ERRORS,
    );
}

#[test]
fn array_declared_as_array_of_tables() {
    schema().check_by_text(
        r#"
        [[<error descr="`package.keywords` cannot be declared as an array of tables">package.keywords</error>]]
    "#,
        HighlightFlags::ERRORS,
    );
}

#[test]
fn array_of_tables_declared_as_table() {
    schema().check_by_text(
        r#"
        [<error descr="`bin` is an array of tables and must be declared as `[[bin]]`">bin</error>]
        name = "tool"
    "#,
        HighlightFlags::ERRORS,
    );
}

#[test]
fn incompatible_types_and_values() {
    schema().check_by_text(
        r#"
        [package]
        name = <error descr="Incompatible type: expected string, found integer">1</error>
        publish = <error descr="Incompatible type: expected boolean or array or table, found integer">2</error>
        <error descr="Incompatible type: expected string, found table">links</error>.text = "x"
        keywords = ["a", <error descr="Incompatible type: expected string, found boolean">true</error>]

        [profile.release]
        panic = <error descr="Unknown value of `panic`, expected one of: \"unwind\", \"abort\"">"crash"</error>
        lto = "thin"
        opt-level = "z"
        debug = 1

        [lints.rust]
        unsafe_code = <error descr="Unknown value of `unsafe_code`, expected one of: \"forbid\", \"deny\", \"warn\", \"allow\"">"never"</error>
        unexpected_cfgs = { level = "warn", check-cfg = ['cfg(foo)'] }
    "#,
        HighlightFlags::ERRORS,
    );
}

#[test]
fn unknown_keys() {
    schema().check_by_text(
        r#"
        [package]
        name = "app"
        <warning descr="Unknown key `nmae`">nmae</warning> = "app"

        [package.metadata.docs.rs]
        all-features = true

        [dependencies]
        serde = { version = "1", <warning descr="Unknown key `feature`">feature</warning> = ["derive"] }

        [<warning descr="Unknown key `dependency`">dependency</warning>]
        foo = "1"
    "#,
        HighlightFlags::default(),
    );
}

#[test]
fn valid_manifest() {
    schema().check_by_text(
        r#"
        cargo-features = ["edition2024"]

        [package]
        name = "app"
        version = "0.1.0"
        edition = "2024"
        rust-version = "1.85"
        authors = ["Ferris"]
        readme = false
        publish = ["internal"]
        build = "build.rs"
        resolver = "3"

        [lib]
        crate-type = ["cdylib", "rlib"]
        proc-macro = false

        [[bin]]
        name = "tool"
        path = "src/tool.rs"
        required-features = ["cli"]

        [[bin]]
        name = "other"

        [features]
        default = ["cli"]
        cli = ["dep:clap"]

        [dependencies]
        clap = { version = "4", optional = true, default-features = false }
        serde.workspace = true
        local = { path = "../local" }

        [dependencies.regex]
        version = "1"
        features = ["std"]

        [target.'cfg(unix)'.dependencies]
        libc = "0.2"

        [target.x86_64-pc-windows-msvc.build-dependencies]
        cc = "1"

        [dev-dependencies]
        tempfile = "3"

        [profile.release]
        lto = true
        codegen-units = 1
        strip = "symbols"

        [profile.release.package."*"]
        opt-level = 3

        [profile.profiling]
        inherits = "release"
        debug = "line-tables-only"

        [patch.crates-io]
        foo = { git = "https://github.com/example/foo" }

        [replace]
        "bar:0.1.0" = { path = "bar" }

        [workspace]
        members = ["crates/*"]
        resolver = "3"

        [workspace.package]
        version = "0.1.0"

        [workspace.dependencies]
        serde = { version = "1", features = ["derive"] }

        [workspace.lints.clippy]
        all = { level = "deny", priority = -1 }

        [lints.rust]
        unsafe_code = "forbid"

        [badges]
        maintenance = { status = "actively-developed" }
    "#,
        HighlightFlags::default(),
    );
}

#[test]
fn duplicate_table_headers() {
    CargoTomlTestBase::with_inspection("TomlDuplicatedKey")
        .hooks(engine())
        .check_by_text(
            r#"
        [dependencies]
        foo = "1"

        [target.'cfg(unix)'.dependencies]
        [target."cfg(windows)".dependencies]

        [[bin]]
        name = "a"
        [bin.metadata]

        [[bin]]
        name = "b"
        [bin.metadata]

        [<error descr="Duplicate table header `dependencies`">dependencies</error>]
        [<error descr="Duplicate table header `target.cfg(unix).dependencies`">target."cfg(unix)".dependencies</error>]
    "#,
            HighlightFlags::ERRORS,
        );
}

#[test]
fn redundant_package_rename() {
    CargoTomlTestBase::with_inspection("CargoTomlRedundantPackage")
        .hooks(engine())
        .check_fix_by_text(
            "Remove `package`",
            r#"
        [dependencies]
        serde = { version = "1", <weak_warning descr="Redundant `package = \"serde\"`: the dependency already has this name">package<caret> = "serde"</weak_warning> }
        json = { version = "1", package = "serde_json" }
    "#,
            r#"
        [dependencies]
        serde = { version = "1" }
        json = { version = "1", package = "serde_json" }
    "#,
            HighlightFlags {
                check_weak_warn: true,
                ..HighlightFlags::default()
            },
        );
}

#[test]
fn redundant_package_in_dependency_table() {
    CargoTomlTestBase::with_inspection("CargoTomlRedundantPackage")
        .hooks(engine())
        .check_fix_by_text(
            "Remove `package`",
            r#"
        [dependencies.serde]
        version = "1"
        <weak_warning descr="Redundant `package = \"serde\"`: the dependency already has this name">package<caret> = 'serde'</weak_warning>
        features = ["derive"]
    "#,
            r#"
        [dependencies.serde]
        version = "1"
        features = ["derive"]
    "#,
            HighlightFlags {
                check_weak_warn: true,
                ..HighlightFlags::default()
            },
        );
}

#[test]
fn complete_top_level_table() {
    completion().do_single_completion("pack<caret>", "[package]<caret>");
}

#[test]
fn complete_top_level_array_of_tables() {
    completion().do_single_completion("bi<caret>", "[[bin]]<caret>");
}

#[test]
fn complete_hyphenated_table_header() {
    completion().do_single_completion("[dev-<caret>]", "[dev-dependencies<caret>]");
    completion().do_single_completion("[build-d<caret>]", "[build-dependencies<caret>]");
}

#[test]
fn complete_nested_table_header() {
    completion().check_contains_completion(
        &["dependencies", "package", "lints", "metadata"],
        "[workspace.<caret>]",
    );
    completion().check_not_contains_completion(&["members", "resolver"], "[workspace.<caret>]");
    completion().do_single_completion(
        "[target.'cfg(unix)'.build-<caret>]",
        "[target.'cfg(unix)'.build-dependencies<caret>]",
    );
}

#[test]
fn complete_array_of_tables_header() {
    completion().check_contains_completion(&["bin", "test", "bench", "example"], "[[<caret>]]");
    completion().check_not_contains_completion(&["features", "package"], "[[<caret>]]");
}

#[test]
fn complete_lint_level() {
    completion().do_single_completion(
        r#"
        [lints.rust]
        unsafe_code = "forb<caret>"
    "#,
        r#"
        [lints.rust]
        unsafe_code = "forbid<caret>"
    "#,
    );
}

#[test]
fn complete_workspace_key_of_package_field() {
    completion().do_single_completion(
        r#"
        [package]
        version.<caret>
    "#,
        r#"
        [package]
        version.workspace = true<caret>
    "#,
    );
}

#[test]
fn complete_lints_workspace() {
    completion().do_single_completion(
        r#"
        [lints]
        work<caret>
    "#,
        r#"
        [lints]
        workspace = true<caret>
    "#,
    );
}

#[test]
fn complete_inherited_dependency() {
    RsCompletionTestBase::new()
        .with_config(with_mocked_crates(TestConfig::default(), IndexMap::new()))
        .hooks(engine())
        .do_single_completion_by_tree(
            &file_tree_from_text(&workspace_tree(
                r#"
                [package]
                name = "member"

                [dependencies]
                tok<caret>
            "#,
            )),
            r#"
            [package]
            name = "member"

            [dependencies]
            tokio.workspace = true<caret>
        "#,
            false,
        );
}

#[test]
fn complete_inherited_package_key() {
    RsCompletionTestBase::new()
        .hooks(engine())
        .check_contains_completion_by_tree(
            &["edition", "edition.workspace", "version.workspace"],
            &file_tree_from_text(&workspace_tree(
                r#"
                [package]
                name = "member"
                <caret>
            "#,
            )),
        );
}

#[test]
fn resolve_inherited_dependency_to_workspace_root() {
    completion().check_resolve(
        &workspace_tree(
            r#"
            [dependencies]
            serde.workspace = true
                  #^
        "#,
        ),
        "Cargo.toml",
    );
}

#[test]
fn resolve_inherited_lints_to_workspace_root() {
    completion().check_resolve(
        &workspace_tree(
            r#"
            [lints]
            workspace = true
            #^
        "#,
        ),
        "Cargo.toml",
    );
}

#[test]
fn unresolved_workspace_inheritance() {
    CargoTomlTestBase::with_inspection("CargoTomlWorkspaceInheritance")
        .hooks(engine())
        .check_by_text(
            r#"
            [workspace]

            [package]
            name = "root"

            [dependencies]
            serde.<error descr="`workspace.dependencies.serde` is not defined in the workspace root manifest">workspace</error> = true
        "#,
            HighlightFlags::ERRORS,
        );
}

/// The text of a hint, without the navigation around it.
fn hint_text(hint: &InlayHint) -> String {
    match &hint.presentation {
        InlayHintPresentation::Text(text) => text.clone(),
        InlayHintPresentation::Navigable { inner, .. } => match inner.as_ref() {
            InlayHintPresentation::Text(text) => text.clone(),
            other => format!("{other:?}"),
        },
        other => format!("{other:?}"),
    }
}

#[test]
fn inherited_values_inlay_hints_and_navigation() {
    CargoTomlTestBase::new().hooks(engine()).run(|fixture| {
        fixture.configure_by_file_tree(&workspace_tree(
            r#"
            [package]
            name = "member"
            version.workspace = true

            [dependencies]
            serde.workspace = true
            tokio = { workspace = true, features = ["rt"] }<caret>
            missing.workspace = true
        "#,
        ));
        let db = fixture.db().clone();
        let file = db.parse_toml_file(fixture.file_id()).unwrap();
        let hints: Vec<(String, String)> = CargoTomlWorkspaceInlayHintsProvider
            .collect_hints(&db, &file, None)
            .iter()
            .map(|hint| {
                let line = file.syntax().text()[..usize::from(hint.offset)]
                    .lines()
                    .last()
                    .unwrap_or_default()
                    .trim()
                    .to_owned();
                (line, hint_text(hint))
            })
            .collect();
        assert_eq!(
            hints,
            [
                ("version.workspace = true".to_owned(), "0.3.0".to_owned()),
                ("serde.workspace = true".to_owned(), "1.0.210".to_owned()),
                ("tokio = { workspace = true".to_owned(), "1.40".to_owned()),
            ]
        );

        let serde = file
            .syntax()
            .descendants()
            .filter_map(TomlKeyValue::cast)
            .find(|it| it.syntax().text() == "serde.workspace = true")
            .unwrap();
        let name = serde.key().unwrap().segments().next().unwrap();
        let targets: Vec<String> =
            CargoTomlReferenceContributor::get_references(&db, name.syntax())
                .into_iter()
                .filter_map(|reference| match reference {
                    CargoTomlReference::Workspace(reference) => reference.resolve(&db),
                    _ => None,
                })
                .map(|segment| {
                    let line = segment.syntax().parent().unwrap().parent().unwrap().text();
                    let path = db.file_path(segment.syntax().file_id().unwrap()).unwrap();
                    format!("{}: {line}", path.relative_to(&fixture.path("")).unwrap())
                })
                .collect();
        assert_eq!(targets, ["Cargo.toml: serde = \"1.0.210\""]);
    });
}
