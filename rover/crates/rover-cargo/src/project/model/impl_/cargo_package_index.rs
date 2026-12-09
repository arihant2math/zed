//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/project/model/impl/CargoPackageIndex.kt

use std::sync::Arc;

use camino::Utf8PathBuf;
use parking_lot::RwLock;
use rover_base::vfs::{Vfs, VfsPath};
use rustc_hash::FxHashMap;

use crate::project::model::{CargoProject, CargoProjectsService};
use crate::project::workspace::Package;

/// Maps files to the information attached to the closest directory (or the file itself), the
/// equivalent of IntelliJ's `LightDirectoryIndex`.
#[derive(Debug)]
pub(crate) struct LightDirectoryIndex<T> {
    infos: FxHashMap<VfsPath, T>,
}

impl<T> Default for LightDirectoryIndex<T> {
    fn default() -> Self {
        LightDirectoryIndex {
            infos: FxHashMap::default(),
        }
    }
}

impl<T> LightDirectoryIndex<T> {
    pub(crate) fn put_info(&mut self, file: Option<VfsPath>, info: T) {
        if let Some(file) = file {
            self.infos.insert(file, info);
        }
    }

    pub(crate) fn get_info_for_file(&self, file: &VfsPath) -> Option<&T> {
        let mut current = Some(file.clone());
        while let Some(path) = current {
            if let Some(info) = self.infos.get(&path) {
                return Some(info);
            }
            current = path.parent();
        }
        None
    }
}

/// Maps files to the packages of the Cargo project they belong to.
#[derive(Debug)]
pub struct CargoPackageIndex {
    vfs: Arc<Vfs>,
    indices: RwLock<FxHashMap<Utf8PathBuf, LightDirectoryIndex<Option<Package>>>>,
}

impl CargoPackageIndex {
    pub fn new(vfs: Arc<Vfs>) -> CargoPackageIndex {
        CargoPackageIndex {
            vfs,
            indices: RwLock::default(),
        }
    }

    pub fn cargo_projects_updated(&self, projects: &[Arc<CargoProject>]) {
        let mut indices = FxHashMap::default();
        for cargo_project in projects {
            let mut index = LightDirectoryIndex::default();
            for pkg in cargo_project
                .workspace()
                .into_iter()
                .flat_map(|it| it.packages())
            {
                index.put_info(Some(pkg.content_root()), Some(pkg.clone()));
                index.put_info(pkg.out_dir(), Some(pkg.clone()));
                for additional_root in pkg.additional_roots(&self.vfs) {
                    index.put_info(Some(additional_root), Some(pkg.clone()));
                }
                for target in pkg.targets() {
                    index.put_info(target.crate_root().parent(), Some(pkg.clone()));
                }
            }
            indices.insert(cargo_project.manifest().to_owned(), index);
        }
        *self.indices.write() = indices;
    }

    pub fn find_package_for_file(
        &self,
        service: &dyn CargoProjectsService,
        file: &VfsPath,
    ) -> Option<Package> {
        let cargo_project = service.find_project_for_file(file)?;
        self.indices
            .read()
            .get(cargo_project.manifest())?
            .get_info_for_file(file)?
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_directory_index() {
        let mut index = LightDirectoryIndex::default();
        index.put_info(Some(VfsPath::new_memory("/a")), 1);
        index.put_info(Some(VfsPath::new_memory("/a/b/c")), 2);
        index.put_info(None, 3);

        let info = |path: &str| index.get_info_for_file(&VfsPath::new_memory(path)).copied();
        assert_eq!(info("/a"), Some(1));
        assert_eq!(info("/a/b/file.rs"), Some(1));
        assert_eq!(info("/a/b/c/d/file.rs"), Some(2));
        assert_eq!(info("/other/file.rs"), None);
    }
}
