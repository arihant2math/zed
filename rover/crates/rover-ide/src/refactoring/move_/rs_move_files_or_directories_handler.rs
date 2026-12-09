//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/move/RsMoveFilesOrDirectoriesHandler.kt

use indexmap::IndexSet;
use rover_base::bundle::RsBundle;
use rover_base::constants::{MOD_RS_FILE, RsLanguage};
use rover_base::vfs::VfsPath;
use rover_cargo::project::workspace::{CargoWorkspace, PackageOrigin};
use rover_core::psi::element::AnyRsMod;
use rover_core::psi::ext::{
    RsElementExt, RsElementPsiElementExt, RsMod, RsModRsItemsOwnerExt, RsQualifiedNamedElement,
};
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rustc_hash::FxHashSet;

use crate::framework::refactoring::{
    MoveFileEntry, MoveFilesData, MoveUi, RefactoringConflict, RefactoringContext,
};
use crate::refactoring::move_::rs_move_files_or_directories_processor::{
    MoveCallback, RsMoveFilesOrDirectoriesProcessor, check_move, move_files_or_directories,
};

/// An element the file move refactoring works on: a file or a directory.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum FileOrDirectory {
    File(VfsPath),
    Directory(VfsPath),
}

impl FileOrDirectory {
    pub fn path(&self) -> &VfsPath {
        match self {
            FileOrDirectory::File(path) | FileOrDirectory::Directory(path) => path,
        }
    }

    /// The file to move for this element: the file itself, the module file of a directory.
    /// `None` for directories that are not the owned directory of a module and for files that
    /// are not Rust files.
    pub fn adjust_for_move(&self, db: &RoverDb) -> Option<RsFile> {
        match self {
            FileOrDirectory::Directory(path) => get_owning_mod_at_default_location(db, path),
            FileOrDirectory::File(path) => rs_file_at(db, path),
        }
    }

    fn is_ancestor_of(&self, other: &FileOrDirectory) -> bool {
        match self {
            FileOrDirectory::Directory(path) => other.path().starts_with(path),
            FileOrDirectory::File(_) => self == other,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RsMoveFilesOrDirectoriesHandler;

impl RsMoveFilesOrDirectoriesHandler {
    pub fn supports_language(&self, language: &str) -> bool {
        language == RsLanguage::ID
    }

    pub fn adjust_target_for_move(
        &self,
        target_container: Option<FileOrDirectory>,
    ) -> Option<FileOrDirectory> {
        if let Some(FileOrDirectory::File(path)) = &target_container
            && let Some(directory) = path.parent()
        {
            return Some(FileOrDirectory::Directory(directory));
        }
        target_container
    }

    pub fn adjust_for_move(
        &self,
        db: &RoverDb,
        elements: &[FileOrDirectory],
        _target_element: Option<&FileOrDirectory>,
    ) -> Option<Vec<FileOrDirectory>> {
        // When moving file `foo.rs`, we should add directory `foo`
        // When moving directory `foo`, we should add file `foo.rs`
        let mut elements_with_related = IndexSet::new();
        for element in elements {
            let file = element.adjust_for_move(db);
            let file_path = file.as_ref().and_then(|file| file.path(db));
            let directory = file
                .map(AnyRsMod::from)
                .and_then(|file| file.get_owned_directory(db, false));
            match (file_path, directory) {
                (Some(file_path), Some(directory)) => {
                    elements_with_related.insert(FileOrDirectory::File(file_path));
                    elements_with_related.insert(FileOrDirectory::Directory(directory));
                }
                _ => {
                    elements_with_related.insert(element.clone());
                }
            }
        }
        Some(filter_ancestors(elements_with_related))
    }

    pub fn can_move(
        &self,
        db: &RoverDb,
        elements: &[FileOrDirectory],
        target_container: Option<FileOrDirectory>,
    ) -> bool {
        let mut files = Vec::new();
        for element in filter_ancestors(elements.iter().cloned()) {
            let Some(file) = element.adjust_for_move(db) else {
                return false;
            };
            files.push(file);
        }
        if files.is_empty() || !files.iter().all(|file| can_be_moved(db, file)) {
            return false;
        }

        let super_mods: FxHashSet<Option<AnyRsMod>> = files
            .iter()
            .map(|file| AnyRsMod::from(file.clone()).super_(db))
            .collect();
        if super_mods.len() != 1 {
            return false;
        }

        let adjusted_target_container = self.adjust_target_for_move(target_container);
        let is_in_target_container = |file: &RsFile| {
            let parent = file.path(db).and_then(|path| path.parent());
            parent.is_some() && parent.map(FileOrDirectory::Directory) == adjusted_target_container
        };
        if files.iter().any(is_in_target_container) {
            // Can't move file to same directory
            return false;
        }

        let mut names = FxHashSet::default();
        let has_unique_file_names = elements.iter().all(|element| match element {
            FileOrDirectory::File(path) => names.insert(path.name()),
            FileOrDirectory::Directory(_) => true,
        });
        has_unique_file_names
            && matches!(
                adjusted_target_container,
                None | Some(FileOrDirectory::Directory(_))
            )
    }

    pub fn do_move(
        &self,
        ctx: &mut RefactoringContext<'_>,
        elements: &[FileOrDirectory],
        target_container: Option<FileOrDirectory>,
        move_callback: Option<Box<dyn MoveCallback>>,
    ) {
        let db = ctx.db;
        let adjusted_target_container = self.adjust_target_for_move(target_container);
        let Some(adjusted_elements) =
            self.adjust_for_move(db, elements, adjusted_target_container.as_ref())
        else {
            return;
        };

        let target_directory = match adjusted_target_container {
            Some(FileOrDirectory::Directory(directory)) => Some(directory),
            Some(FileOrDirectory::File(_)) => return,
            None => None,
        };
        let initial_target_directory = initial_target_directory(target_directory, elements);
        show_dialog(
            ctx,
            adjusted_elements,
            initial_target_directory,
            move_callback,
        );
    }

    pub fn try_to_move(&self, ctx: &mut RefactoringContext<'_>, element: FileOrDirectory) -> bool {
        if !self.can_move(ctx.db, std::slice::from_ref(&element), None) {
            return false;
        }
        self.do_move(ctx, &[element], None, None);
        true
    }
}

/// The module file of the directory in its default location: `<directory>/mod.rs` or
/// `<parent of directory>/<directory name>.rs`, unless both exist.
pub fn get_owning_mod_at_default_location(db: &RoverDb, directory: &VfsPath) -> Option<RsFile> {
    let file1 = rs_file_at(db, &directory.join(MOD_RS_FILE));
    let file2 = directory
        .parent()
        .and_then(|parent| rs_file_at(db, &parent.join(&format!("{}.rs", directory.name()))));
    match (file1, file2) {
        (file1, None) => file1,
        (None, file2) => file2,
        (Some(_), Some(_)) => None,
    }
}

fn rs_file_at(db: &RoverDb, path: &VfsPath) -> Option<RsFile> {
    let file = db.vfs().find_file(path)?;
    if file.is_directory() {
        return None;
    }
    RsFile::from_file_id(db, file.file_id())
}

/// IntelliJ's `PsiTreeUtil.filterAncestors`: removes the elements that are inside other
/// elements.
fn filter_ancestors(elements: impl IntoIterator<Item = FileOrDirectory>) -> Vec<FileOrDirectory> {
    let mut filtered: Vec<FileOrDirectory> = elements.into_iter().collect();
    loop {
        let previous_size = filtered.len();
        let descendant = (0..filtered.len()).find_map(|i| {
            (0..filtered.len()).find(|&j| i != j && filtered[i].is_ancestor_of(&filtered[j]))
        });
        if let Some(j) = descendant {
            filtered.remove(j);
        }
        if filtered.len() == previous_size {
            return filtered;
        }
    }
}

/// IntelliJ's `MoveFilesOrDirectoriesUtil.getInitialTargetDirectory`.
fn initial_target_directory(
    target_directory: Option<VfsPath>,
    moved_elements: &[FileOrDirectory],
) -> Option<VfsPath> {
    if target_directory.is_some() {
        return target_directory;
    }
    let mut common_directory: Option<VfsPath> = None;
    for element in moved_elements {
        let Some(containing_directory) = element.path().parent() else {
            continue;
        };
        match &common_directory {
            None => common_directory = Some(containing_directory),
            Some(common_directory) if *common_directory != containing_directory => {
                return container_directory(moved_elements.first());
            }
            Some(_) => {}
        }
    }
    common_directory.or_else(|| container_directory(moved_elements.first()))
}

fn container_directory(element: Option<&FileOrDirectory>) -> Option<VfsPath> {
    match element? {
        FileOrDirectory::Directory(path) => Some(path.clone()),
        FileOrDirectory::File(path) => path.parent(),
    }
}

fn show_error(ctx: &mut RefactoringContext<'_>, message: String) {
    tracing::warn!("{message}");
    ctx.check_conflicts(vec![RefactoringConflict::new(message)]);
}

/// The replacement of `RsMoveFilesOrDirectoriesDialog`: asks for the target directory and
/// performs the move.
fn show_dialog(
    ctx: &mut RefactoringContext<'_>,
    files_or_directories_to_move: Vec<FileOrDirectory>,
    initial_target_directory: Option<VfsPath>,
    move_callback: Option<Box<dyn MoveCallback>>,
) {
    let db = ctx.db;
    let crate_root = files_or_directories_to_move
        .first()
        .and_then(|element| element.adjust_for_move(db))
        .and_then(|file| AnyRsMod::from(file).crate_root(db));
    let has_owning_module = initial_target_directory
        .as_ref()
        .is_some_and(|directory| get_owning_mod(db, directory, crate_root.as_ref()).is_some());
    let data = MoveFilesData {
        files: files_or_directories_to_move
            .iter()
            .map(|element| MoveFileEntry {
                uri: element.path().url(),
                name: element.path().name().to_owned(),
                is_directory: matches!(element, FileOrDirectory::Directory(_)),
            })
            .collect(),
        initial_target_dir: initial_target_directory
            .map(|directory| directory.as_str().to_owned())
            .unwrap_or_default(),
        has_owning_module,
    };
    let Some(input) = ctx.ui.move_files(data) else {
        return;
    };
    let target_directory = VfsPath::parse(&input.target_dir);
    perform_move(
        ctx,
        &files_or_directories_to_move,
        move_callback,
        &target_directory,
        input.search_for_references,
    );
}

fn perform_move(
    ctx: &mut RefactoringContext<'_>,
    files_or_directories_to_move: &[FileOrDirectory],
    move_callback: Option<Box<dyn MoveCallback>>,
    target_directory: &VfsPath,
    search_for_references: bool,
) {
    let db = ctx.db;
    let vfs = db.vfs();
    if vfs.find_file(target_directory).is_none()
        && let Err(error) = vfs.create_directory(target_directory)
    {
        show_error(ctx, error.to_string());
        return;
    }

    for element in files_or_directories_to_move {
        if let FileOrDirectory::File(path) = element
            && element.adjust_for_move(db).is_some()
        {
            if path.parent().as_ref() == Some(target_directory) {
                let message = RsBundle::message(
                    "dialog.message.please.choose.target.directory.different.from.current",
                    &[],
                );
                show_error(ctx, message);
                return;
            }
            if vfs.find_file(&target_directory.join(path.name())).is_some() {
                let message = format!(
                    "File {} already exists in directory {target_directory}",
                    path.name()
                );
                show_error(ctx, message);
                return;
            }
        }
        if let Err(error) = check_move(db, element, target_directory) {
            show_error(ctx, error.to_string());
            return;
        }
    }

    do_perform_move(
        ctx,
        files_or_directories_to_move,
        move_callback,
        target_directory,
        search_for_references,
    );
}

fn do_perform_move(
    ctx: &mut RefactoringContext<'_>,
    files_or_directories_to_move: &[FileOrDirectory],
    mut move_callback: Option<Box<dyn MoveCallback>>,
    target_directory: &VfsPath,
    search_for_references: bool,
) {
    let db = ctx.db;
    let mut run_default_processor =
        |ctx: &mut RefactoringContext<'_>| match move_files_or_directories(
            db,
            &mut ctx.transaction,
            files_or_directories_to_move,
            target_directory,
        ) {
            Ok(_) => {
                if let Some(move_callback) = &mut move_callback {
                    move_callback.refactoring_completed();
                }
            }
            Err(error) => show_error(ctx, error.to_string()),
        };

    if !search_for_references {
        run_default_processor(ctx);
        return;
    }

    let crate_root = files_or_directories_to_move
        .first()
        .and_then(|element| element.adjust_for_move(db))
        .and_then(|file| AnyRsMod::from(file).crate_root(db));
    let Some(crate_root) = crate_root else {
        show_error(
            ctx,
            "One of moved file is not included in module tree".to_owned(),
        );
        return;
    };
    let Some(target_mod) = get_owning_mod(db, target_directory, Some(&crate_root)) else {
        let message = RsBundle::message(
            "dialog.message.file.will.not.be.included.in.module.tree.after.move.continue",
            &[],
        );
        if ctx.check_conflicts(vec![RefactoringConflict::new(message)]) {
            run_default_processor(ctx);
        }
        return;
    };

    let processor = RsMoveFilesOrDirectoriesProcessor::new(
        db,
        files_or_directories_to_move.to_vec(),
        target_directory.clone(),
        target_mod,
        move_callback.take(),
        Box::new(|| {}),
    );
    match processor.and_then(|mut processor| processor.run(ctx)) {
        Ok(()) => {}
        Err(error) => show_error(ctx, error.to_string()),
    }
}

/// The module that owns `directory`.
pub(crate) fn get_owning_mod(
    db: &RoverDb,
    directory: &VfsPath,
    crate_root: Option<&AnyRsMod>,
) -> Option<AnyRsMod> {
    // TODO: if crateRoot is binary crate (main.rs) and directory is root (src/)
    //  Should we return binary crate or library crate (lib.rs)?
    if let Some(crate_root) = crate_root
        && crate_root.get_owned_directory(db, false).as_ref() == Some(directory)
    {
        return Some(crate_root.clone());
    }

    let module = get_owning_mod_at_default_location(db, directory)
        .map(AnyRsMod::from)
        .or_else(|| {
            crate_root.and_then(|crate_root| {
                get_owning_mod_walking_from_crate_root(db, directory, crate_root)
            })
        })
        .or_else(|| {
            let workspace = crate_root?.cargo_workspace(db)?;
            get_owning_mod_walking_from_all_crate_roots(db, directory, &workspace)
        })?;

    // Otherwise it is e.g. because of `#[path]` attributes on mod declarations
    (module.get_owned_directory(db, false).as_ref() == Some(directory)).then_some(module)
}

fn get_owning_mod_walking_from_crate_root(
    db: &RoverDb,
    directory: &VfsPath,
    crate_root: &AnyRsMod,
) -> Option<AnyRsMod> {
    let crate_root_directory = crate_root.get_owned_directory(db, false)?;
    if !directory.starts_with(&crate_root_directory) {
        return None;
    }
    if *directory == crate_root_directory {
        return Some(crate_root.clone());
    }
    let relative_path = directory.relative_to(&crate_root_directory)?;
    let mut module = crate_root.clone();
    for segment in relative_path.split('/') {
        module = module.get_child_module(db, segment)?;
    }
    Some(module)
}

fn get_owning_mod_walking_from_all_crate_roots(
    db: &RoverDb,
    directory: &VfsPath,
    cargo_workspace: &CargoWorkspace,
) -> Option<AnyRsMod> {
    cargo_workspace
        .packages()
        .filter(|package| package.origin() == PackageOrigin::Workspace)
        .flat_map(|package| package.targets().collect::<Vec<_>>())
        .find_map(|target| {
            let crate_root = rs_file_at(db, &target.crate_root())?;
            get_owning_mod_walking_from_crate_root(db, directory, &crate_root.into())
        })
}

fn can_be_moved(db: &RoverDb, file: &RsFile) -> bool {
    let module = AnyRsMod::from(file.clone());
    module.mod_name(db).is_some()
        && module.crate_root(db).is_some()
        && module.crate_relative_path(db).is_some()
        && !module.is_crate_root(db)
        && file.is_at_least_edition_2018(db)
        && module.path_attribute(db).is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str) -> FileOrDirectory {
        FileOrDirectory::File(VfsPath::new_memory(path))
    }

    fn directory(path: &str) -> FileOrDirectory {
        FileOrDirectory::Directory(VfsPath::new_memory(path))
    }

    #[test]
    fn filter_ancestors_keeps_outermost_elements() {
        let elements = [
            file("/src/foo/a.rs"),
            directory("/src/foo"),
            file("/src/b.rs"),
            file("/src/b.rs"),
            directory("/src/foo/bar"),
        ];
        assert_eq!(
            filter_ancestors(elements),
            [directory("/src/foo"), file("/src/b.rs")]
        );
    }

    #[test]
    fn initial_target_directory_is_common_parent() {
        let src = VfsPath::new_memory("/src");
        assert_eq!(
            initial_target_directory(None, &[file("/src/a.rs"), directory("/src/foo")]),
            Some(src.clone())
        );
        assert_eq!(
            initial_target_directory(None, &[file("/src/a.rs"), file("/src/foo/b.rs")]),
            Some(src.clone())
        );
        assert_eq!(
            initial_target_directory(None, &[directory("/src/foo"), file("/other/b.rs")]),
            Some(VfsPath::new_memory("/src/foo"))
        );
        assert_eq!(
            initial_target_directory(Some(src.clone()), &[file("/other/b.rs")]),
            Some(src)
        );
    }

    #[test]
    fn file_target_is_adjusted_to_its_directory() {
        let handler = RsMoveFilesOrDirectoriesHandler;
        assert_eq!(
            handler.adjust_target_for_move(Some(file("/src/a.rs"))),
            Some(directory("/src"))
        );
        assert_eq!(
            handler.adjust_target_for_move(Some(directory("/src"))),
            Some(directory("/src"))
        );
        assert_eq!(handler.adjust_target_for_move(None), None);
    }
}
