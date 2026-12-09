//! Ported from intellij-rust: src/test/kotlin/org/rust/toml/search/CargoTomlFindUsagesTest.kt

use std::collections::BTreeMap;

use rover_base::text::TextSize;
use rover_test_harness::hooks::expect_hook;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext, Unsupported};
use rover_test_harness::kotlin_dsl::file_tree_from_kotlin;
use rover_test_harness::toolchain::RsWithToolchainTestBase;
use rover_test_harness::util::{single_project, workspace_or_fail};

pub fn register(runner: &mut CorpusRunner) {
    runner.register_method("CargoTomlFindUsagesTest", "test", do_test);
}

/// `doTest { tree }`: finds the usages of the element above the `#^` marker and compares them
/// with the `- <usage type>` comments of every file, by line.
fn do_test(ctx: &MethodContext<'_>) -> Result<(), Unsupported> {
    let [call] = ctx.method.calls.as_slice() else {
        return Err(Unsupported::new("expected a single `doTest` call"));
    };
    let tree = file_tree_from_kotlin(call.code(0)?)?;
    RsWithToolchainTestBase::new(ctx.base()).run(|f| {
        let project = f.create(&tree);
        workspace_or_fail(&single_project(f.cargo_projects()));

        f.open_file_in_editor(project.file_with_caret());
        let text = f.file_text();
        let marker_offset = text
            .find('^')
            .unwrap_or_else(|| panic!("No `^` in \n{text}"));
        let marker_line_start = line_start(&text, marker_offset);
        let marker_column = marker_offset - marker_line_start;
        let element_offset = line_start(&text, marker_line_start - 1) + marker_column;

        let usages = expect_hook(f.hooks().find_usages(
            f.db(),
            f.file_id(),
            TextSize::new(element_offset as u32),
            None,
        ));
        let mut actual_markers: BTreeMap<String, Vec<(usize, String)>> = BTreeMap::new();
        for usage in usages {
            let relative = usage
                .file
                .relative_to(&project.root)
                .unwrap_or_else(|| usage.file.to_string());
            let file_text = f.load_text(&relative);
            let line = file_text[..usize::from(usage.offset)].matches('\n').count();
            let usage_type = usage.usage_type.unwrap_or_else(|| "null".to_owned());
            actual_markers
                .entry(relative)
                .or_default()
                .push((line, usage_type));
        }
        for markers in actual_markers.values_mut() {
            markers.sort_by_key(|(line, _)| *line);
        }

        for path in &project.files {
            let expected = markers_from(path, &f.load_text(path));
            if expected.is_empty() {
                continue;
            }
            let actual = actual_markers
                .remove(path)
                .unwrap_or_else(|| panic!("Expected usages in {path}, but found 0 usages"));
            assert_eq!(render(&expected), render(&actual));
        }
        assert!(
            actual_markers.is_empty(),
            "Extra usages in {actual_markers:?}"
        );
    });
    Ok(())
}

/// The offset of the start of the line containing `offset`.
fn line_start(text: &str, offset: usize) -> usize {
    text[..offset].rfind('\n').map_or(0, |it| it + 1)
}

/// The `<comment prefix> - <usage type>` markers of a file, by line.
fn markers_from(path: &str, text: &str) -> Vec<(usize, String)> {
    let comment_prefix = if path.ends_with(".toml") { "#" } else { "//" };
    let marker = format!("{comment_prefix} - ");
    text.split('\n')
        .enumerate()
        .filter_map(|(line, text)| {
            let index = text.find(&marker)?;
            Some((line, text[index + marker.len()..].trim().to_owned()))
        })
        .collect()
}

/// `joinToString("\n")` of Kotlin pairs.
fn render(markers: &[(usize, String)]) -> String {
    markers
        .iter()
        .map(|(line, usage_type)| format!("({line}, {usage_type})"))
        .collect::<Vec<_>>()
        .join("\n")
}
