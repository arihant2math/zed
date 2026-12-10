//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/RsMacroCallData.kt

use indexmap::IndexMap;
use rover_cargo::project::workspace::Package;
use rover_db::RoverDb;

use crate::macros::macro_call_body::MacroCallBody;
use crate::psi::completion_utils::original_element;
use crate::psi::ext::{AnyRsPossibleMacroCall, RsElementExt, RsPossibleMacroCallBodyExt};

/// IntelliJ's `CompletionUtil.DUMMY_IDENTIFIER_TRIMMED`, the identifier completion inserts at the
/// caret of the completion copy of a file.
const DUMMY_IDENTIFIER_TRIMMED: &str = "IntellijIdeaRulezzz";

/// A macro call as needed to expand it: the call body and the compile-time environment
/// variables visible to procedural macros.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RsMacroCallData {
    pub macro_body: MacroCallBody,
    pub env: IndexMap<String, String>,
}

impl RsMacroCallData {
    pub fn new(macro_body: MacroCallBody, env: IndexMap<String, String>) -> RsMacroCallData {
        RsMacroCallData { macro_body, env }
    }

    /// The compile-time environment of proc macros called in `package`: the variables Cargo
    /// sets for the package, the ones its build script sets with `cargo:rustc-env=`, and
    /// `OUT_DIR` if the build script was evaluated. Sorted by name.
    pub fn package_env(package: &Package) -> IndexMap<String, String> {
        let mut env: Vec<_> = package.env().iter().collect();
        env.sort();
        let mut env: IndexMap<String, String> = env
            .into_iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        if let Some(out_dir) = package.out_dir().as_ref().and_then(|it| it.as_local()) {
            env.insert("OUT_DIR".to_owned(), out_dir.to_string());
            env.sort_keys();
        }
        env
    }

    /// The data of `call`, with the environment of its Cargo package (see
    /// [`RsMacroCallData::package_env`]). Calls that have an
    /// original element (see [`original_element`]) additionally see
    /// `RUST_IDE_PROC_MACRO_COMPLETION=1` and `RUST_IDE_PROC_MACRO_COMPLETION_DUMMY_IDENTIFIER`.
    /// `None` if the call has no body.
    pub fn from_psi(db: &RoverDb, call: &AnyRsPossibleMacroCall) -> Option<RsMacroCallData> {
        let macro_body = call.macro_body(db)?;
        let is_completion = original_element(db, call).is_some();
        let mut env: IndexMap<String, String> = call
            .containing_cargo_package(db)
            .map(|package| RsMacroCallData::package_env(&package))
            .unwrap_or_default();
        if is_completion {
            env.insert("RUST_IDE_PROC_MACRO_COMPLETION".to_owned(), "1".to_owned());
            env.insert(
                "RUST_IDE_PROC_MACRO_COMPLETION_DUMMY_IDENTIFIER".to_owned(),
                DUMMY_IDENTIFIER_TRIMMED.to_owned(),
            );
        }
        Some(RsMacroCallData::new(macro_body, env))
    }
}

#[cfg(test)]
mod tests {
    use camino::Utf8PathBuf;
    use rover_base::vfs::VfsPath;
    use rover_cargo::cargo::{CargoConfig, CfgOptions};
    use rover_cargo::project::workspace::{
        CargoWorkspace, CargoWorkspaceData, CargoWorkspaceDataPackage, Edition, PackageOrigin,
    };
    use rustc_hash::FxHashMap;

    use super::*;

    fn package_env(out_dir_url: Option<String>) -> IndexMap<String, String> {
        let env: FxHashMap<String, String> = [
            ("CARGO_PKG_NAME", "foo"),
            ("CARGO_MANIFEST_DIR", "/foo"),
            ("FROM_BUILD_SCRIPT", "generated"),
        ]
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .collect();
        let package = CargoWorkspaceDataPackage {
            id: "foo 0.1.0".to_owned(),
            content_root_url: VfsPath::new_local("/foo").url(),
            name: "foo".to_owned(),
            version: "0.1.0".to_owned(),
            targets: Vec::new(),
            source: None,
            origin: PackageOrigin::Workspace,
            edition: Edition::Edition2021,
            features: IndexMap::default(),
            enabled_features: Default::default(),
            cfg_options: None,
            env,
            out_dir_url,
            proc_macro_artifact: None,
        };
        let data = CargoWorkspaceData {
            packages: vec![package],
            ..CargoWorkspaceData::default()
        };
        let workspace = CargoWorkspace::deserialize(
            Utf8PathBuf::from("/foo/Cargo.toml"),
            &data,
            CfgOptions::default(),
            CargoConfig::default(),
        );
        let package = workspace.packages().next().unwrap();
        RsMacroCallData::package_env(&package)
    }

    #[test]
    fn package_env_includes_out_dir_and_build_script_env() {
        let out_dir = VfsPath::new_local("/foo/target/debug/build/foo-1/out").url();
        let env = package_env(Some(out_dir));
        assert_eq!(
            env.into_iter().collect::<Vec<_>>(),
            [
                ("CARGO_MANIFEST_DIR", "/foo"),
                ("CARGO_PKG_NAME", "foo"),
                ("FROM_BUILD_SCRIPT", "generated"),
                ("OUT_DIR", "/foo/target/debug/build/foo-1/out"),
            ]
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
        );
    }

    #[test]
    fn package_env_without_evaluated_build_script() {
        let env = package_env(None);
        assert_eq!(
            env.keys().collect::<Vec<_>>(),
            ["CARGO_MANIFEST_DIR", "CARGO_PKG_NAME", "FROM_BUILD_SCRIPT"]
        );
    }
}
