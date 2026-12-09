//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/search/RsFindUsagesTest.kt

use std::collections::HashMap;

use rover_base::text::LineIndex;
use rover_base::vfs::VfsPath;
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::hooks::expect_hook;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, MethodContext, Unsupported};

const CLASS: &str = "RsFindUsagesTest";
const MARKER: &str = "// - ";
const COMPARE_SEPARATOR: &str = " | ";

pub fn register(runner: &mut CorpusRunner) {
    runner.register(CLASS, "doTestByText", find_usages_driver);
    runner.register(CLASS, "doTestByFileTree", find_usages_driver);
    runner.register_ported(
        CLASS,
        "test method from impl (use base declaration)",
        test_method_from_impl_use_base_declaration,
    );
    runner.register_ported(
        CLASS,
        "test method from impl (don't use base declaration)",
        test_method_from_impl_don_t_use_base_declaration,
    );
}

fn find_usages_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = ctx.call.string(0)?;
    let code = match ctx.call.callee.as_str() {
        "doTestByText" => format!("//- main.rs\n{code}"),
        _ => code.to_owned(),
    };
    ctx.base()
        .run(|fixture| do_test_by_file_tree(fixture, &code, None));
    Ok(())
}

/// `markersFrom(text)`: the lines with a `// - ` marker and the text after it.
fn markers_from(text: &str) -> Vec<(usize, String)> {
    text.split('\n')
        .enumerate()
        .filter_map(|(index, line)| {
            let start = line.find(MARKER)?;
            Some((index, line[start + MARKER.len()..].trim().to_owned()))
        })
        .collect()
}

fn joined(markers: &[(usize, String)]) -> String {
    markers
        .iter()
        .map(|(line, marker)| format!("({line}, {marker})"))
        .collect::<Vec<_>>()
        .join(COMPARE_SEPARATOR)
}

/// `doTestByFileTree(code)` under `withTestDialog(dialog)`.
#[track_caller]
fn do_test_by_file_tree(fixture: &mut TestFixture, code: &str, dialog: Option<bool>) {
    let project = fixture.configure_by_file_tree(code);
    let offset = fixture.find_marker("^").offset;
    let usages = expect_hook(fixture.hooks().find_usages(
        fixture.db(),
        fixture.file_id(),
        offset,
        dialog,
    ));
    let mut actual_by_file: HashMap<VfsPath, Vec<(usize, String)>> = HashMap::new();
    for usage in usages {
        let line = fixture
            .vfs()
            .file_id(&usage.file)
            .and_then(|it| fixture.db().file_text(it))
            .and_then(|text| LineIndex::new(&text).line_col(usage.offset))
            .map(|it| it.line as usize);
        let marker = usage.usage_type.unwrap_or_else(|| "null".to_owned());
        actual_by_file
            .entry(usage.file)
            .or_default()
            .push((line.unwrap_or(usize::MAX), marker));
    }
    for file_path in &project.files {
        let path = fixture.path(file_path);
        let text = fixture
            .vfs()
            .file_id(&path)
            .and_then(|it| fixture.db().file_text(it))
            .unwrap_or_else(|| panic!("Can't find `{file_path}`"));
        let expected = markers_from(&text);
        let mut actual = actual_by_file.remove(&path).unwrap_or_default();
        actual.sort_by_key(|(line, _)| *line);
        assert_eq!(
            joined(&expected),
            joined(&actual),
            "Mismatch in file {file_path}"
        );
    }
}

fn test_method_from_impl_use_base_declaration(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        do_test_by_file_tree(
            fixture,
            "//- main.rs
            struct B1;
            struct B2;
            trait A { fn foo(self, x: i32); }
            impl A for B1 { fn foo(self, x: i32) {} }
                              //^
            impl A for B2 { fn foo(self, x: i32) {} }
            fn foo(s: impl A) {
                B1.foo(); // - method call
                B2.foo(); // - method call
                s.foo();  // - method call
            }
        ",
            Some(true),
        );
    });
}

fn test_method_from_impl_don_t_use_base_declaration(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        do_test_by_file_tree(
            fixture,
            "//- main.rs
            struct B1; struct B2;
            trait A { fn foo(self, x: i32); }
            impl A for B1 { fn foo(self, x: i32) {} }
                              //^
            impl A for B2 { fn foo(self, x: i32) {} }
            fn foo(s: impl A) {
                B1.foo(); // - method call
                B2.foo();
                s.foo();
            }
        ",
            Some(false),
        );
    });
}
