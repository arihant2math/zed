//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/project/model/impl/CargoTomlWatcherTest.kt

use std::sync::Arc;

use camino::Utf8Path;
use rover_base::vfs::VfsPath;
use rover_cargo::project::model::impl_::CargoEventService;
use rover_cargo::project::model::impl_::cargo_toml_watcher::{
    CargoTomlWatcher, PROP_NAME, VFileEvent, VFileEventKind,
};
use rover_db::Change;
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};

const CLASS: &str = "CargoTomlWatcherTest";

/// `CargoTomlWatcherTest::class.java`, a requestor of IDE changes.
const REQUESTOR: bool = true;

type TestFn = fn(&mut TestFixture);

pub fn register(runner: &mut CorpusRunner) {
    let tests: &[(&str, TestFn)] = &[
        ("test toml modifications", test_toml_modifications),
        ("test lockfile modifications", test_lockfile_modifications),
        (
            "test lockfile modification (outside, outside) just after metadata call",
            test_lockfile_modification_outside_outside,
        ),
        (
            "test lockfile modification (inside, inside) just after metadata call",
            test_lockfile_modification_inside_inside,
        ),
        (
            "test lockfile modification (inside, outside) just after metadata call",
            test_lockfile_modification_inside_outside,
        ),
        ("test implicit targets", test_implicit_targets),
        ("test event properties", test_event_properties),
    ];
    for &(name, test) in tests {
        runner.register_method(CLASS, name, move |ctx: &MethodContext<'_>| {
            ctx.run(test);
            Ok(())
        });
    }
}

/// `CargoEventService.getInstance(project)`.
fn event_service(f: &TestFixture) -> Arc<CargoEventService> {
    f.cargo_projects().service().cargo_event_service().clone()
}

#[track_caller]
fn check_triggered(f: &TestFixture, event: VFileEvent) {
    assert!(
        CargoTomlWatcher::is_interesting_event(&event_service(f), &event),
        "Watcher ignored {event:?}"
    );
}

#[track_caller]
fn check_not_triggered(f: &TestFixture, event: VFileEvent) {
    assert!(
        !CargoTomlWatcher::is_interesting_event(&event_service(f), &event),
        "Watcher should have ignored {event:?}"
    );
}

/// `myFixture.tempDirFixture.createFile("proj/$name")` and its creation event.
fn new_create_event(f: &TestFixture, name: &str, has_requestor: bool) -> (VfsPath, VFileEvent) {
    let relative = format!("proj/{name}");
    f.write_file(&relative, "");
    let path = f.path(&relative);
    let event = VFileEvent {
        path: path.clone(),
        kind: VFileEventKind::Create,
        has_requestor,
    };
    (path, event)
}

fn new_change_event(file: &VfsPath, has_requestor: bool) -> VFileEvent {
    VFileEvent {
        path: file.clone(),
        kind: VFileEventKind::ContentChange,
        has_requestor,
    }
}

/// Renames `file` to `new_name`; `file` becomes the renamed file.
fn new_rename_event(f: &TestFixture, file: &mut VfsPath, new_name: &str) -> VFileEvent {
    let old_path = file.clone();
    let new_path = old_path
        .parent()
        .expect("a created file has a parent")
        .join(new_name);
    let text = f
        .vfs()
        .file_id(&old_path)
        .and_then(|it| f.db().file_text(it))
        .map(|it| it.to_string())
        .unwrap_or_default();
    let mut change = Change::new();
    change.set_file_text(new_path.clone(), text);
    change.delete_file(old_path.clone());
    f.db()
        .apply_change(change)
        .unwrap_or_else(|error| panic!("cannot rename {old_path}: {error}"));
    *file = new_path.clone();
    VFileEvent {
        path: new_path,
        kind: VFileEventKind::PropertyChange {
            property_name: PROP_NAME.to_owned(),
            old_path,
        },
        has_requestor: false,
    }
}

fn on_metadata_call(f: &TestFixture) {
    event_service(f).on_metadata_call(Utf8Path::new("/src/proj"));
}

fn test_toml_modifications(f: &mut TestFixture) {
    let (mut toml_file, create_event) = new_create_event(f, "Cargo.toml", false);
    check_triggered(f, create_event);

    check_not_triggered(f, new_create_event(f, "Rustfmt.toml", false).1);

    check_triggered(f, new_change_event(&toml_file, false));

    let event = new_rename_event(f, &mut toml_file, "Foo.toml");
    check_triggered(f, event);
    let event = new_rename_event(f, &mut toml_file, "Cargo.toml");
    check_triggered(f, event);
}

fn test_lockfile_modifications(f: &mut TestFixture) {
    let (lock_file, create_event) = new_create_event(f, "Cargo.lock", false);
    check_triggered(f, create_event);
    check_triggered(f, new_change_event(&lock_file, false));
}

fn test_lockfile_modification_outside_outside(f: &mut TestFixture) {
    on_metadata_call(f);
    let (lock_file, create_event) = new_create_event(f, "Cargo.lock", false);
    check_not_triggered(f, create_event);
    check_triggered(f, new_change_event(&lock_file, false));
}

fn test_lockfile_modification_inside_inside(f: &mut TestFixture) {
    on_metadata_call(f);
    let (lock_file, create_event) = new_create_event(f, "Cargo.lock", REQUESTOR);
    check_triggered(f, create_event);
    check_triggered(f, new_change_event(&lock_file, REQUESTOR));
}

fn test_lockfile_modification_inside_outside(f: &mut TestFixture) {
    on_metadata_call(f);
    let (lock_file, create_event) = new_create_event(f, "Cargo.lock", REQUESTOR);
    check_triggered(f, create_event);
    check_triggered(f, new_change_event(&lock_file, false));
}

fn test_implicit_targets(f: &mut TestFixture) {
    // src/bin/*.rs
    let (bin_file, create_event) = new_create_event(f, "src/bin/foo.rs", false);
    check_triggered(f, create_event);
    check_not_triggered(f, new_change_event(&bin_file, false));

    let created = |f: &TestFixture, name: &str| new_create_event(f, name, false).1;

    // src/bin/*/main.rs
    check_triggered(f, created(f, "src/bin/foo/main.rs"));

    // src/main.rs
    check_triggered(f, created(f, "src/main.rs"));
    check_not_triggered(f, created(f, "prefix_src/main.rs"));

    // src/lib.rs
    check_triggered(f, created(f, "src/lib.rs"));
    check_not_triggered(f, created(f, "prefix_src/lib.rs"));
    check_not_triggered(f, created(f, "src/bar.rs"));

    // benches/*.rs, examples/*.rs, tests/*.rs
    check_triggered(f, created(f, "benches/foo.rs"));
    check_triggered(f, created(f, "examples/foo.rs"));
    check_triggered(f, created(f, "tests/foo.rs"));
    check_not_triggered(f, created(f, "prefix_tests/foo.rs"));

    // benches/*/main.rs, examples/*/main.rs, tests/*/main.rs
    check_triggered(f, created(f, "benches/foo/main.rs"));
    check_triggered(f, created(f, "examples/foo/main.rs"));
    check_triggered(f, created(f, "tests/foo/main.rs"));

    // build.rs
    check_triggered(f, created(f, "build.rs"));
    check_not_triggered(f, created(f, "prefix_build.rs"));
}

fn test_event_properties(f: &mut TestFixture) {
    let (mut bin_file, create_event) = new_create_event(f, "src/foo.rs", false);
    check_not_triggered(f, create_event);
    let event = new_rename_event(f, &mut bin_file, "main.rs");
    check_triggered(f, event);
    check_not_triggered(
        f,
        VFileEvent {
            path: bin_file.clone(),
            kind: VFileEventKind::PropertyChange {
                property_name: "writable".to_owned(),
                old_path: bin_file.clone(),
            },
            has_requestor: false,
        },
    );
    let event = new_rename_event(f, &mut bin_file, "foo.rs");
    check_triggered(f, event);
}
