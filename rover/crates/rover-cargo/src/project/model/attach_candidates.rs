//! Cargo manifests inside the attached projects that no project loads, e.g. crates excluded
//! from a workspace, which the user may want to attach as separate projects.

use std::sync::Arc;

use camino::{Utf8Path, Utf8PathBuf};
use rustc_hash::FxHashSet;
use walkdir::WalkDir;

use crate::cargo::CargoConstants;
use crate::project::workspace::PackageOrigin;

use super::CargoProject;

/// Directories deeper than this below a project root are not searched for manifests.
const MAX_DEPTH: usize = 6;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AttachCandidate {
    pub manifest: Utf8PathBuf,
    /// The manifest of the attached project whose directory contains the candidate.
    pub project_manifest: Utf8PathBuf,
    /// Whether `workspace.exclude` of the project names the candidate.
    pub excluded: bool,
}

/// The manifests below the roots of `projects` that belong neither to an attached project nor
/// to one of its workspace members, sorted by path.
pub fn attach_candidates(projects: &[Arc<CargoProject>]) -> Vec<AttachCandidate> {
    let loaded_roots: FxHashSet<Utf8PathBuf> = projects
        .iter()
        .flat_map(|project| {
            let members = project
                .raw_workspace()
                .into_iter()
                .flat_map(|workspace| workspace.packages())
                .filter(|pkg| pkg.origin() == PackageOrigin::Workspace)
                .map(|pkg| pkg.root_directory());
            members.chain([project.working_directory().to_owned()])
        })
        .collect();

    let mut seen = FxHashSet::default();
    let mut candidates = Vec::new();
    for project in projects {
        let root = project
            .workspace_root_dir()
            .and_then(|it| it.as_local().map(Utf8Path::to_owned))
            .unwrap_or_else(|| project.working_directory().to_owned());
        let excluded_dirs: Vec<Utf8PathBuf> = workspace_excludes(&root)
            .into_iter()
            .map(|it| root.join(it))
            .collect();
        for manifest in find_manifests(&root) {
            let Some(dir) = manifest.parent() else {
                continue;
            };
            if loaded_roots.contains(dir) || !seen.insert(manifest.clone()) {
                continue;
            }
            let excluded = excluded_dirs.iter().any(|it| dir.starts_with(it));
            candidates.push(AttachCandidate {
                manifest,
                project_manifest: project.manifest().to_owned(),
                excluded,
            });
        }
    }
    candidates.sort_by(|a, b| a.manifest.cmp(&b.manifest));
    candidates
}

fn find_manifests(root: &Utf8Path) -> Vec<Utf8PathBuf> {
    WalkDir::new(root)
        .max_depth(MAX_DEPTH)
        .into_iter()
        .filter_entry(|entry| {
            let name = entry.file_name().to_string_lossy();
            entry.depth() == 0 || !(name.starts_with('.') || name == "target")
        })
        .filter_map(Result::ok)
        .filter(|entry| {
            entry.file_type().is_file() && entry.file_name() == CargoConstants::MANIFEST_FILE
        })
        .filter_map(|entry| Utf8PathBuf::from_path_buf(entry.into_path()).ok())
        .collect()
}

/// `workspace.exclude` of the manifest in `root`.
fn workspace_excludes(root: &Utf8Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(root.join(CargoConstants::MANIFEST_FILE)) else {
        return Vec::new();
    };
    let Ok(manifest) = text.parse::<toml::Table>() else {
        return Vec::new();
    };
    manifest
        .get("workspace")
        .and_then(|it| it.get("exclude"))
        .and_then(|it| it.as_array())
        .into_iter()
        .flatten()
        .filter_map(|it| it.as_str())
        .map(|it| it.trim_end_matches('/').to_owned())
        .collect()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use rover_base::vfs::{Vfs, VfsPath};

    use super::*;
    use crate::cargo::{CargoConfig, CfgOptions};
    use crate::project::workspace::cargo_workspace::tests::{lib, package};
    use crate::project::workspace::{
        CargoWorkspace, CargoWorkspaceData, CargoWorkspaceDataPackage,
    };

    fn member(name: &str, dir: &Utf8Path) -> CargoWorkspaceDataPackage {
        CargoWorkspaceDataPackage {
            content_root_url: VfsPath::new_local(dir).url(),
            ..package(name, PackageOrigin::Workspace, vec![lib(name, name)], &[])
        }
    }

    #[test]
    fn excluded_and_unrelated_crates_are_candidates() {
        let temp = tempfile::tempdir().unwrap();
        let root = Utf8PathBuf::from_path_buf(temp.path().canonicalize().unwrap()).unwrap();
        let write = |path: &str, text: &str| {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        write(
            "Cargo.toml",
            "[workspace]\nmembers = [\"app\"]\nexclude = [\"tools/\"]\n",
        );
        write("app/Cargo.toml", "[package]\nname = \"app\"\n");
        write("tools/gen/Cargo.toml", "[package]\nname = \"gen\"\n");
        write("examples/demo/Cargo.toml", "[package]\nname = \"demo\"\n");
        write("target/package/x/Cargo.toml", "");
        write(".git/x/Cargo.toml", "");

        let data = CargoWorkspaceData {
            packages: vec![member("app", &root.join("app"))],
            workspace_root_url: Some(VfsPath::new_local(&root).url()),
            ..CargoWorkspaceData::default()
        };
        let manifest = root.join("Cargo.toml");
        let mut project = CargoProject::new(manifest.clone(), Arc::new(Vfs::new()));
        project.raw_workspace = Some(CargoWorkspace::deserialize(
            manifest.clone(),
            &data,
            CfgOptions::default(),
            CargoConfig::default(),
        ));

        let candidates = attach_candidates(&[Arc::new(project)]);
        assert_eq!(
            candidates,
            [
                AttachCandidate {
                    manifest: root.join("examples/demo/Cargo.toml"),
                    project_manifest: manifest.clone(),
                    excluded: false,
                },
                AttachCandidate {
                    manifest: root.join("tools/gen/Cargo.toml"),
                    project_manifest: manifest,
                    excluded: true,
                },
            ]
        );
    }
}
