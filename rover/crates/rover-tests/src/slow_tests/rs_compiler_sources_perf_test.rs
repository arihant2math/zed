//! Ported from intellij-rust: src/test/kotlin/org/rustSlowTests/RsCompilerSourcesPerfTest.kt

use std::time::{Duration, Instant};

use super::PortedTest;
use camino::{Utf8Path, Utf8PathBuf};
use rover_base::ids::FileId;
use rover_syntax::parser::parse_file;
use rover_test_harness::fixture::RsTestBase;
use rover_test_harness::stdlib_cache::test_toolchain;

pub const TESTS: &[PortedTest] = &[PortedTest {
    class: "RsCompilerSourcesPerfTest",
    method: "test parsing standard library sources",
    run: parsing_standard_library_sources,
}];

fn parsing_standard_library_sources(base: &RsTestBase) {
    base.run(|_| {
        let sources = rust_src_dir();
        parse_rust_files(
            "test parsing standard library sources",
            &sources,
            &["test", "doc", "etc", "grammar"],
            500,
            true,
        );
    });
}

/// `WithStdlibRustProjectDescriptor.stdlib`.
fn rust_src_dir() -> Utf8PathBuf {
    test_toolchain()
        .and_then(|it| it.stdlib_src.clone())
        .expect("the stdlib of `WithStdlibRustProjectDescriptor`")
}

struct FileStats {
    path: String,
    time: Duration,
    file_length: usize,
}

fn parse_rust_files(
    name: &str,
    directory: &Utf8Path,
    ignored: &[&str],
    expected_number_of_files: usize,
    check_for_errors: bool,
) {
    let mut processed = Vec::new();
    let mut errors = Vec::new();
    let started = Instant::now();
    let walker = walkdir::WalkDir::new(directory)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|it| {
            !(it.file_type().is_dir() && ignored.iter().any(|name| it.file_name() == *name))
        });
    for entry in walker.flatten() {
        if !entry.file_type().is_file() || entry.path().extension().is_none_or(|it| it != "rs") {
            continue;
        }
        let Ok(path) = Utf8PathBuf::from_path_buf(entry.into_path()) else {
            continue;
        };
        let Ok(file_content) = std::fs::read_to_string(&path) else {
            continue;
        };
        let file_started = Instant::now();
        let parse = parse_file(&file_content, FileId(0));
        if check_for_errors && parse.has_errors() {
            errors.push(path.to_string());
        }
        let time = file_started.elapsed();
        let rel_path = path
            .strip_prefix(directory)
            .map_or_else(|_| path.to_string(), |it| it.to_string());
        processed.push(FileStats {
            path: rel_path,
            time,
            file_length: file_content.len(),
        });
    }
    let total_time = started.elapsed();
    if check_for_errors {
        assert!(errors.is_empty(), "Failed to parse:\n{}", errors.join("\n"));
    }
    assert!(processed.len() > expected_number_of_files);

    println!(
        "\n{name} \nTotal: {}ms\nFileTree: {}",
        total_time.as_millis(),
        processed.len()
    );
    processed.sort_by_key(|it| std::cmp::Reverse(it.time));
    println!("\nSlowest files");
    for stats in processed.iter().take(5) {
        println!(
            "{:3}ms {:3}kb: {}",
            stats.time.as_millis(),
            stats.file_length / 1024,
            stats.path
        );
    }
    println!();
}
