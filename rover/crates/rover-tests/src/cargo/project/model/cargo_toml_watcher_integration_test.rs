//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/project/model/impl/CargoTomlWatcherIntegrationTest.kt

use std::sync::Arc;
use std::time::{Duration, Instant};

use rover_cargo::project::model::CargoProjectsService;
use rover_cargo::project::model::impl_::cargo_toml_watcher::{CargoTomlWatcher, VFileEvent};
use rover_test_harness::file_tree::{ResolveExpectation, file_tree};
use rover_test_harness::hooks::{ResolveOutcome, expect_hook};
use rover_test_harness::json_runner::CorpusRunner;
use rover_test_harness::markers::find_single_line_marker;
use rover_test_harness::toolchain::ToolchainFixture;

use crate::runconfig::register_toolchain_tests;

const TIMEOUT: Duration = Duration::from_secs(10);

pub fn register(runner: &mut CorpusRunner) {
    register_toolchain_tests(
        runner,
        "CargoTomlWatcherIntegrationTest",
        &[("test Cargo toml is refreshed", test_cargo_toml_is_refreshed)],
    );
}

fn test_cargo_toml_is_refreshed(f: &mut ToolchainFixture) {
    let cargo_projects = f.fixture().cargo_projects().service().clone();
    let refreshed = Arc::downgrade(&cargo_projects);
    let watcher = CargoTomlWatcher::new(
        Arc::downgrade(&cargo_projects) as std::sync::Weak<dyn CargoProjectsService>,
        Arc::downgrade(cargo_projects.cargo_event_service()),
        move || {
            if let Some(service) = refreshed.upgrade() {
                let _ = service.refresh_all_projects();
            }
        },
    );
    let listener = f.vfs().subscribe(move |events| {
        let events: Vec<VFileEvent> = events.iter().map(VFileEvent::from).collect();
        watcher.after(&events);
    });

    let tree = file_tree(|b| {
        b.toml(
            "Cargo.toml",
            r#"
            [package]
            name = "hello"
            version = "0.1.0"
            authors = []

            [dependencies]
            #foo = { path = "./foo" }
        "#,
        );
        b.dir("src", |b| {
            b.rust(
                "main.rs",
                r#"
                extern crate foo;

                fn main() {
                    foo::hello();
                }       //^
            "#,
            );
        });
        b.dir("foo", |b| {
            b.toml(
                "Cargo.toml",
                r#"
                [package]
                name = "foo"
                version = "0.1.0"
                authors = []
            "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "lib.rs",
                    r#"
                    pub fn hello() {}
                "#,
                );
            });
        });
    });
    let p = f.create(&tree);

    p.check_reference_is_resolved(
        f.fixture(),
        "RsPath",
        "src/main.rs",
        ResolveExpectation {
            should_not_resolve: true,
            ..ResolveExpectation::RESOLVED
        },
    );
    f.fixture().cargo_projects().discover_and_refresh_sync();

    let toml = f.load_text("Cargo.toml").replace('#', "");
    f.save_text("Cargo.toml", &toml);

    let main = p.file(f.vfs(), "src/main.rs");
    let is_resolved = |f: &ToolchainFixture| {
        f.fixture().update_macro_expansions();
        let text = f.db().file_text(main).expect("`src/main.rs` is a file");
        let marker = find_single_line_marker(&text, "^", "//");
        let element = expect_hook(f.fixture().hooks().resolve_reference_of(
            f.db(),
            main,
            marker.offset,
            "RsPath",
            true,
        ));
        element.is_some_and(|it| matches!(it.resolved, ResolveOutcome::Resolved(_)))
    };
    let started = Instant::now();
    while !is_resolved(f) {
        assert!(
            started.elapsed() < TIMEOUT,
            "Failed to resolve the reference"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    f.vfs().unsubscribe(listener);
}
