//! Finding the Cargo workspaces to load without running Cargo: the workspace a manifest
//! belongs to, following Cargo's own lookup, and the independent workspaces nested in a
//! directory, e.g. a firmware workspace inside a repository whose root workspace doesn't
//! list it.

use camino::{Utf8Component, Utf8Path, Utf8PathBuf};
use rustc_hash::{FxHashMap, FxHashSet};
use walkdir::WalkDir;

use crate::cargo::CargoConstants;

/// Directories deeper than this below a root are not searched for nested workspaces.
const MAX_DEPTH: usize = 4;
/// At most this many directory entries are looked at when searching a root.
const MAX_ENTRIES: usize = 20_000;
/// Directories never searched for manifests, besides hidden ones.
const SKIPPED_DIRECTORIES: &[&str] = &["target", "node_modules"];

/// What workspace discovery needs to know about a manifest.
#[derive(Debug, Default)]
struct ManifestInfo {
    /// `[workspace]`, if the manifest is a workspace root.
    workspace: Option<WorkspaceSection>,
    /// `package.workspace`, the explicit path to the workspace root.
    workspace_pointer: Option<String>,
}

#[derive(Debug, Default)]
struct WorkspaceSection {
    members: Vec<String>,
    exclude: Vec<String>,
}

impl WorkspaceSection {
    /// Whether `exclude` of the workspace in `root` keeps `manifest` out of it, as Cargo's
    /// `WorkspaceRootConfig::is_excluded` decides: by path prefix, unless a member path is a
    /// prefix too.
    fn excludes(&self, root: &Utf8Path, manifest: &Utf8Path) -> bool {
        let under = |paths: &[String]| {
            paths
                .iter()
                .any(|path| manifest.starts_with(normalize(&root.join(path))))
        };
        under(&self.exclude) && !under(&self.members)
    }
}

/// Parsed manifests, so that the manifests shared by many lookups are read once.
#[derive(Default)]
pub struct ManifestCache {
    manifests: FxHashMap<Utf8PathBuf, Option<ManifestInfo>>,
}

impl ManifestCache {
    fn info(&mut self, manifest: &Utf8Path) -> Option<&ManifestInfo> {
        self.manifests
            .entry(manifest.to_owned())
            .or_insert_with(|| read_manifest(manifest))
            .as_ref()
    }

    /// The manifest of the workspace root of the package or workspace in `manifest`: the
    /// manifest itself if it has `[workspace]`, the one `package.workspace` points to, or else
    /// the closest manifest above it with a `[workspace]` that doesn't exclude it. A package
    /// without any is its own workspace.
    pub fn workspace_root(&mut self, manifest: &Utf8Path) -> Utf8PathBuf {
        let manifest = normalize(manifest);
        let Some(info) = self.info(&manifest) else {
            return manifest;
        };
        if info.workspace.is_some() {
            return manifest;
        }
        if let Some(pointer) = &info.workspace_pointer {
            let dir = manifest.parent().unwrap_or(&manifest);
            return normalize(&dir.join(pointer).join(CargoConstants::MANIFEST_FILE));
        }
        let Some(dir) = manifest.parent() else {
            return manifest;
        };
        for ancestor in dir.ancestors().skip(1) {
            if ancestor.ends_with("target/package") {
                break;
            }
            let candidate = ancestor.join(CargoConstants::MANIFEST_FILE);
            if let Some(ManifestInfo {
                workspace: Some(workspace),
                ..
            }) = self.info(&candidate)
                && !workspace.excludes(ancestor, &manifest)
            {
                return candidate;
            }
        }
        manifest
    }
}

/// The closest manifest above `file`, the manifest of the package it is (most likely) part of.
pub fn package_manifest_of(file: &Utf8Path) -> Option<Utf8PathBuf> {
    file.ancestors()
        .skip(1)
        .map(|dir| dir.join(CargoConstants::MANIFEST_FILE))
        .find(|manifest| manifest.is_file())
}

/// Whether `path` is in a place Cargo or rustup manage: downloaded dependencies, the standard
/// library sources, or build output. Files there never start a project of their own.
pub fn is_managed_location(path: &Utf8Path) -> bool {
    let names: Vec<&str> = path
        .components()
        .filter_map(|component| match component {
            Utf8Component::Normal(name) => Some(name),
            _ => None,
        })
        .collect();
    names.contains(&"target")
        || names.windows(2).any(|pair| {
            matches!(
                pair,
                ["registry", "src"] | ["git", "checkouts"] | ["rustlib", "src"]
            )
        })
}

/// The manifests to load for the folder `root`: the manifest in `root`, followed by the
/// roots of the workspaces and standalone packages below it that are not part of its
/// workspace, sorted by path. Excluded packages and nested `[workspace]`s are independent
/// workspaces; packages that Cargo would put into an enclosing workspace are not. The search
/// is bounded in depth and size, and skips hidden directories, `target` and `node_modules`.
pub fn discover_workspaces(root: &Utf8Path) -> Vec<Utf8PathBuf> {
    let mut cache = ManifestCache::default();
    let root_manifest = root.join(CargoConstants::MANIFEST_FILE);
    let mut result = Vec::new();
    let mut covered: FxHashSet<Utf8PathBuf> = FxHashSet::default();
    if root_manifest.is_file() {
        covered.insert(normalize(&root_manifest));
        covered.insert(cache.workspace_root(&root_manifest));
        result.push(root_manifest.clone());
    }
    let mut nested: Vec<Utf8PathBuf> = find_manifests(root)
        .into_iter()
        .filter(|manifest| *manifest != root_manifest)
        .map(|manifest| cache.workspace_root(&manifest))
        .filter(|workspace| workspace.starts_with(root) && workspace.is_file())
        .filter(|workspace| covered.insert(workspace.clone()))
        .collect();
    nested.sort();
    result.extend(nested);
    result
}

fn find_manifests(root: &Utf8Path) -> Vec<Utf8PathBuf> {
    WalkDir::new(root)
        .max_depth(MAX_DEPTH)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|entry| {
            if entry.depth() == 0 || !entry.file_type().is_dir() {
                return true;
            }
            let name = entry.file_name().to_string_lossy();
            !name.starts_with('.') && !SKIPPED_DIRECTORIES.contains(&name.as_ref())
        })
        .take(MAX_ENTRIES)
        .filter_map(Result::ok)
        .filter(|entry| {
            entry.file_type().is_file() && entry.file_name() == CargoConstants::MANIFEST_FILE
        })
        .filter_map(|entry| Utf8PathBuf::from_path_buf(entry.into_path()).ok())
        .collect()
}

fn read_manifest(manifest: &Utf8Path) -> Option<ManifestInfo> {
    let text = std::fs::read_to_string(manifest).ok()?;
    let Ok(table) = text.parse::<toml::Table>() else {
        return Some(ManifestInfo::default());
    };
    let strings = |value: Option<&toml::Value>| -> Vec<String> {
        value
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|it| it.as_str())
            .map(|it| it.trim_end_matches('/').to_owned())
            .collect()
    };
    let workspace = table
        .get("workspace")
        .and_then(toml::Value::as_table)
        .map(|workspace| WorkspaceSection {
            members: strings(workspace.get("members")),
            exclude: strings(workspace.get("exclude")),
        });
    let workspace_pointer = table
        .get("package")
        .and_then(|it| it.get("workspace"))
        .and_then(toml::Value::as_str)
        .map(str::to_owned);
    Some(ManifestInfo {
        workspace,
        workspace_pointer,
    })
}

/// Removes `.` and `..` components without touching the file system.
fn normalize(path: &Utf8Path) -> Utf8PathBuf {
    let mut result = Utf8PathBuf::new();
    for component in path.components() {
        match component {
            Utf8Component::CurDir => {}
            Utf8Component::ParentDir => {
                if !result.pop() {
                    result.push("..");
                }
            }
            component => result.push(component),
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn project(files: &[(&str, &str)]) -> (tempfile::TempDir, Utf8PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let root = Utf8PathBuf::from_path_buf(temp.path().canonicalize().unwrap()).unwrap();
        for (path, text) in files {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        (temp, root)
    }

    const PACKAGE: &str = "[package]\nname = \"p\"\n";

    #[test]
    fn nested_independent_workspaces_are_discovered() {
        let (_temp, root) = project(&[
            (
                "Cargo.toml",
                "[workspace]\nmembers = [\"crates/*\"]\nexclude = [\"tools/gen\"]\n",
            ),
            ("crates/a/Cargo.toml", PACKAGE),
            ("examples/demo/Cargo.toml", PACKAGE),
            (
                "fw/m55/Cargo.toml",
                "[workspace]\nmembers = [\"hal\", \"app\"]\n",
            ),
            ("fw/m55/hal/Cargo.toml", PACKAGE),
            ("fw/m55/app/Cargo.toml", PACKAGE),
            ("fw/m55/sub/Cargo.toml", "[package]\nworkspace = \"..\"\n"),
            ("fw/a32/Cargo.toml", "[workspace]\nmembers = [\"d\"]\n"),
            ("fw/a32/d/Cargo.toml", PACKAGE),
            ("tools/gen/Cargo.toml", PACKAGE),
            ("target/package/x/Cargo.toml", "[workspace]\n"),
            (".git/x/Cargo.toml", "[workspace]\n"),
            ("node_modules/x/Cargo.toml", "[workspace]\n"),
            ("a/b/c/d/e/Cargo.toml", "[workspace]\n"),
        ]);
        assert_eq!(
            discover_workspaces(&root),
            [
                root.join("Cargo.toml"),
                root.join("fw/a32/Cargo.toml"),
                root.join("fw/m55/Cargo.toml"),
                root.join("tools/gen/Cargo.toml"),
            ]
        );
    }

    #[test]
    fn folders_without_a_manifest_load_every_workspace_below() {
        let (_temp, root) = project(&[
            ("one/Cargo.toml", PACKAGE),
            ("two/Cargo.toml", "[workspace]\nmembers = [\"x\"]\n"),
            ("two/x/Cargo.toml", PACKAGE),
        ]);
        assert_eq!(
            discover_workspaces(&root),
            [root.join("one/Cargo.toml"), root.join("two/Cargo.toml")]
        );
    }

    #[test]
    fn workspace_root_follows_cargo() {
        let (_temp, root) = project(&[
            (
                "Cargo.toml",
                "[workspace]\nmembers = [\"m\", \"ex/kept\"]\nexclude = [\"ex\"]\n",
            ),
            ("m/Cargo.toml", PACKAGE),
            ("ex/out/Cargo.toml", PACKAGE),
            ("ex/kept/Cargo.toml", PACKAGE),
            ("nested/Cargo.toml", "[workspace]\n"),
            ("nested/inner/Cargo.toml", PACKAGE),
            (
                "elsewhere/Cargo.toml",
                "[package]\nworkspace = \"../nested\"\n",
            ),
        ]);
        let mut cache = ManifestCache::default();
        let mut root_of = |path: &str| cache.workspace_root(&root.join(path));
        assert_eq!(root_of("m/Cargo.toml"), root.join("Cargo.toml"));
        assert_eq!(root_of("ex/out/Cargo.toml"), root.join("ex/out/Cargo.toml"));
        assert_eq!(root_of("ex/kept/Cargo.toml"), root.join("Cargo.toml"));
        assert_eq!(root_of("nested/Cargo.toml"), root.join("nested/Cargo.toml"));
        assert_eq!(
            root_of("nested/inner/Cargo.toml"),
            root.join("nested/Cargo.toml")
        );
        assert_eq!(
            root_of("elsewhere/Cargo.toml"),
            root.join("nested/Cargo.toml")
        );
    }

    #[test]
    fn package_manifest_of_a_file() {
        let (_temp, root) = project(&[
            ("Cargo.toml", "[workspace]\n"),
            ("app/Cargo.toml", PACKAGE),
            ("app/src/bin/tool.rs", ""),
            ("scripts/x.rs", ""),
        ]);
        assert_eq!(
            package_manifest_of(&root.join("app/src/bin/tool.rs")),
            Some(root.join("app/Cargo.toml"))
        );
        assert_eq!(
            package_manifest_of(&root.join("scripts/x.rs")),
            Some(root.join("Cargo.toml"))
        );
    }

    #[test]
    fn managed_locations() {
        assert!(is_managed_location(Utf8Path::new(
            "/home/u/.cargo/registry/src/index.crates.io-1/cortex-m-0.7.7/src/lib.rs"
        )));
        assert!(is_managed_location(Utf8Path::new(
            "/home/u/.rustup/toolchains/stable/lib/rustlib/src/rust/library/core/src/lib.rs"
        )));
        assert!(is_managed_location(Utf8Path::new(
            "/p/target/debug/build/x/out/gen.rs"
        )));
        assert!(!is_managed_location(Utf8Path::new("/p/fw/app/src/main.rs")));
    }
}
