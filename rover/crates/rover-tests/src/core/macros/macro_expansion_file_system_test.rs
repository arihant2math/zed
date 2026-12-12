//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/macros/MacroExpansionFileSystemTest.kt

use rover_base::ids::FileId;
use rover_core::macros::macro_expansion_file_system::{
    MACRO_EXPANSION_VFS_ROOT, MacroExpansionFileSystem, MacroExpansionVfsBatch,
};
use rover_core::macros::vfs_internals::VfsInternals;
use rover_db::RoverDb;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

const CLASS: &str = "MacroExpansionFileSystemTest";

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "MacroExpansionFileSystemTest",
        [test_simple, test_vfs_hash]
    );
    runner.register_dropped(
        CLASS,
        "test correct MUST_RELOAD_CONTENT value",
        "reads a private flag of the IntelliJ `PersistentFS` by reflection",
    );
}

/// `batch { ... }`: applies the changes made by `action` to the database.
fn batch(db: &RoverDb, action: impl FnOnce(&mut MacroExpansionVfsBatch<'_>)) {
    let fs = MacroExpansionFileSystem::get_instance(db);
    let mut batch = MacroExpansionVfsBatch::new(&fs, "");
    action(&mut batch);
    batch
        .apply_to_db(db)
        .expect("the macro expansion batch applies");
}

/// The file of the macro expansion file system at `path`.
#[track_caller]
fn find_non_null_file_by_path(db: &RoverDb, fs: &MacroExpansionFileSystem, path: &str) -> FileId {
    assert!(fs.file(path).is_some(), "File not found: {path}");
    db.macro_overlay()
        .file_id(db.vfs(), path)
        .unwrap_or_else(|| panic!("File not found: {path}"))
}

#[track_caller]
fn load_text(db: &RoverDb, file: FileId) -> String {
    db.vfs()
        .read_text(file)
        .expect("the file is readable")
        .to_string()
}

/// `checkMacroExpansionFileSystemAfterTest`: the test removed everything it created.
#[track_caller]
fn check_macro_expansion_file_system_after_test(fs: &MacroExpansionFileSystem) {
    let incorrect_file_paths: Vec<String> = fs
        .list("/")
        .into_iter()
        .filter(|it| it != MACRO_EXPANSION_VFS_ROOT)
        .map(|it| format!("/{it}"))
        .collect();
    assert!(
        incorrect_file_paths.is_empty(),
        "{incorrect_file_paths:?} should have been removed at the end of the test"
    );
}

fn test_simple(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        let db = fixture.db();
        batch(db, |batch| {
            batch.create_file("foo/bar.txt", "bar content", None);
            batch.create_file("foo/baz.txt", "baz content", None);
        });
        let fs = MacroExpansionFileSystem::get_instance(db);
        let foo_dir = fs.get_directory("/foo").expect("File not found: /foo");
        let bar_file = find_non_null_file_by_path(db, &fs, "/foo/bar.txt");
        let baz_file = find_non_null_file_by_path(db, &fs, "/foo/baz.txt");
        assert_eq!(load_text(db, bar_file), "bar content");
        assert_eq!(load_text(db, baz_file), "baz content");
        assert_eq!(
            fs.file("/foo/bar.txt").map(|it| it.name).as_deref(),
            Some("bar.txt")
        );
        assert!(
            foo_dir
                .find_child("bar.txt")
                .is_some_and(|it| it.as_file().is_some())
        );
        let children = foo_dir.list();
        assert_eq!(children.len(), 2);
        assert!(children.iter().any(|it| it == "bar.txt"));
        assert!(children.iter().any(|it| it == "baz.txt"));
        assert_eq!(fs.get_directory("/foo"), Some(foo_dir.clone()));
        assert_eq!(fs.get_directory("/foo/"), Some(foo_dir.clone()));
        let root = fs.get_directory("/").expect("the root exists");
        assert_eq!(
            root.find_child("foo").and_then(|it| it.as_dir()),
            Some(&foo_dir)
        );

        batch(db, |batch| batch.delete_file("/foo/bar.txt"));
        assert!(!fs.exists("/foo/bar.txt"));
        assert!(
            db.macro_overlay()
                .file_id(db.vfs(), "/foo/bar.txt")
                .is_none()
        );
        assert!(fs.exists("/foo/baz.txt"));

        batch(db, |batch| batch.delete_file("/foo"));
        assert!(!fs.exists("/foo/baz.txt"));
        assert!(!fs.exists("/foo"));

        check_macro_expansion_file_system_after_test(&fs);
    });
}

fn test_vfs_hash(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        let db = fixture.db();
        batch(db, |batch| {
            batch.create_file("foo/bar.txt", "bar content", None);
        });
        let fs = MacroExpansionFileSystem::get_instance(db);
        let bar = find_non_null_file_by_path(db, &fs, "/foo/bar.txt");

        assert_eq!(
            Some(VfsInternals::calculate_content_hash(
                load_text(db, bar).as_bytes()
            )),
            VfsInternals::get_content_hash_if_stored(db, bar)
        );

        batch(db, |batch| {
            batch.write_file("/foo/bar.txt", "new bar content")
        });

        assert!(VfsInternals::is_marked_for_content_reload(db, bar));

        VfsInternals::reload_file_if_needed(db, bar).expect("the file reloads");

        assert_eq!(
            Some(VfsInternals::calculate_content_hash(b"new bar content")),
            VfsInternals::get_content_hash_if_stored(db, bar)
        );

        batch(db, |batch| {
            batch.delete_file("/foo/bar.txt");
            batch.delete_file("/foo");
        });

        check_macro_expansion_file_system_after_test(&fs);
    });
}
