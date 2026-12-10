//! Ported from intellij-rust: src/test/kotlin/org/rustSlowTests/RsCompilerSourcesLazyBlockStubCreationTest.kt

use super::PortedTest;
use crate::core::stubs::rs_lazy_block_stub_creation_test_base::check_rust_files;
use camino::{Utf8Path, Utf8PathBuf};
use rover_test_harness::fixture::RsTestBase;
use rover_test_harness::stdlib_cache::test_toolchain;

pub const TESTS: &[PortedTest] = &[PortedTest {
    class: "RsCompilerSourcesLazyBlockStubCreationTest",
    method: "test stdlib source",
    run: stdlib_source,
}];

fn stdlib_source(base: &RsTestBase) {
    base.run(|fixture| {
        let sources = rust_src_dir();
        let files = collect_rust_files(&sources, IGNORED);
        let files = files.into_iter().filter_map(|path| {
            let text = std::fs::read_to_string(&path).ok()?;
            let name = path.file_name().unwrap_or("lib.rs");
            let file_id = fixture.write_file(&format!("lazy_block_stubs/{name}"), &text);
            Some((path, file_id))
        });
        check_rust_files(fixture, files);
    });
}

/// The directories not to check: those of the Kotlin test, and the third-party crates newer
/// `rust-src` components vendor (`vendor`, and `compiler-builtins`, whose `libm` uses the
/// `no_panic` attribute proc macro), which are not sources of the stdlib.
const IGNORED: &[&str] = &[
    "tests",
    "test",
    "doc",
    "etc",
    "grammar",
    "vendor",
    "compiler-builtins",
];

/// `WithStdlibRustProjectDescriptor.stdlib`.
fn rust_src_dir() -> Utf8PathBuf {
    test_toolchain()
        .and_then(|it| it.stdlib_src.clone())
        .expect("the stdlib of `WithStdlibRustProjectDescriptor`")
}

/// The Rust files below `directory`, skipping directories named in `ignored`.
fn collect_rust_files(directory: &Utf8Path, ignored: &[&str]) -> Vec<Utf8PathBuf> {
    let mut files = Vec::new();
    let walker = walkdir::WalkDir::new(directory)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|it| {
            !(it.file_type().is_dir() && ignored.iter().any(|name| it.file_name() == *name))
        });
    for entry in walker.flatten() {
        if entry.file_type().is_file()
            && entry.path().extension().is_some_and(|it| it == "rs")
            && let Ok(path) = Utf8PathBuf::from_path_buf(entry.into_path())
        {
            files.push(path);
        }
    }
    files
}
