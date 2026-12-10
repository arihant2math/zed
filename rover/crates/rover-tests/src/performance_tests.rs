//! The `org.rustPerformanceTests` tests, ported by hand: benchmarks and profiling runs on the
//! standard library and on real-world projects cloned next to the test data (see
//! [`rover_test_harness::real_project`]).

mod custom_real_project_analysis_test;
mod refactoring;
mod rs_build_def_map_test;
mod rs_completion_perf_test;
mod rs_highlighting_perf_test;
mod rs_parsing_perf_test;
mod rs_profile_build_def_map_test;
mod rs_profile_cargo_refresh_test;
mod rs_profile_resolve_test;
mod rs_real_project_analysis_test;
mod rust_compiler_error_comparison_test;

use rover_base::ids::FileId;
use rover_base::text::TextSize;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::ext::RsReferenceElement;
use rover_db::RoverDb;
use rover_test_harness::fixture::RsTestBase;
use rover_test_harness::json_runner::CorpusRunner;
use rover_test_harness::real_project::RealProjectInfo;

/// Registers the hand-ported performance tests.
pub fn register(runner: &mut CorpusRunner) {
    runner.support_deferred("src/test/kotlin/org/rustPerformanceTests/");
    runner.register_skip_reason("RsPerfTestBase", |_| {
        Some(
            "a profiling run that repeats until stopped by hand; upstream test runs exclude it"
                .to_owned(),
        )
    });
    custom_real_project_analysis_test::register(runner);
    refactoring::register(runner);
    rs_build_def_map_test::register(runner);
    rs_completion_perf_test::register(runner);
    rs_highlighting_perf_test::register(runner);
    rs_parsing_perf_test::register(runner);
    rs_profile_build_def_map_test::register(runner);
    rs_profile_cargo_refresh_test::register(runner);
    rs_profile_resolve_test::register(runner);
    rs_real_project_analysis_test::register(runner);
    rust_compiler_error_comparison_test::register(runner);
}

/// A test method running on a real project: its name and the project.
type ProjectTest = (&'static str, fn() -> RealProjectInfo);

/// A test method running on a file of a real project: its name, the project and the path of
/// the file in the project.
type ProjectFileTest = (&'static str, fn() -> RealProjectInfo, &'static str);

/// Registers the methods of `class` calling `do_test` with a real project each.
fn register_project_tests(
    runner: &mut CorpusRunner,
    class: &'static str,
    tests: &[ProjectTest],
    do_test: fn(&RsTestBase, RealProjectInfo),
) {
    for &(method, info) in tests {
        runner.register_method(class, method, move |ctx| {
            do_test(&ctx.base(), info());
            Ok(())
        });
    }
}

/// `myFixture.file.descendantsOfType<RsReferenceElement>()`.
fn reference_elements(db: &RoverDb, file: FileId) -> Vec<PsiNode<RsNode>> {
    let Some(root) = db.rust_syntax(file) else {
        return Vec::new();
    };
    root.descendants()
        .skip(1)
        .map(|node| PsiNode::new(RsNode::from(node)))
        .filter(PsiNode::is_reference_element)
        .collect()
}

/// `refs.forEach { it.reference?.resolve() }`.
fn resolve_all(db: &RoverDb, references: &[PsiNode<RsNode>]) {
    for element in references {
        if let Some(reference) = element.reference(db) {
            reference.resolve(db);
        }
    }
}

/// The tab size of Rust code style.
const TAB_SIZE: usize = 4;

/// `editor.offsetToLogicalPosition(offset)`: the 0-based line and column of `offset`, with
/// tabs expanded.
fn logical_position(text: &str, offset: TextSize) -> (usize, usize) {
    let before = &text[..usize::from(offset).min(text.len())];
    let line_start = before.rfind('\n').map_or(0, |it| it + 1);
    let line = before.matches('\n').count();
    let column = before[line_start..].chars().fold(0, |column, c| {
        if c == '\t' {
            (column / TAB_SIZE + 1) * TAB_SIZE
        } else {
            column + c.len_utf16()
        }
    });
    (line, column)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logical_positions() {
        let text = "fn main() {\n\tlet x = 1;\n}";
        assert_eq!(logical_position(text, TextSize::new(0)), (0, 0));
        assert_eq!(logical_position(text, TextSize::new(3)), (0, 3));
        assert_eq!(logical_position(text, TextSize::new(13)), (1, 4));
        assert_eq!(logical_position(text, TextSize::new(14)), (1, 5));
        assert_eq!(logical_position(text, TextSize::new(24)), (2, 0));
    }
}
