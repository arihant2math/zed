//! Regression tests for identifiers captured by format strings (`{count}`, `{count:?}`,
//! `{value:width$}`) of the standard and third-party format macros.

use std::sync::Arc;

use rover_base::openapiext::set_unit_test_mode;
use rover_base::text::LineIndex;
use rover_cargo::project::workspace::Edition;
use rover_test_harness::descriptors::ProjectDescriptor;
use rover_test_harness::harness::{RsInspectionsTestBase, RsRenameTestBase, RsResolveTestBase};
use rover_test_harness::hooks::expect_hook;

use crate::engine::RoverEngine;

fn engine() -> Arc<RoverEngine> {
    set_unit_test_mode(true);
    Arc::new(RoverEngine::new())
}

fn resolve() -> RsResolveTestBase {
    RsResolveTestBase::new()
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
}

fn rename() -> RsRenameTestBase {
    RsRenameTestBase::new()
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
}

fn liveness() -> RsInspectionsTestBase {
    RsInspectionsTestBase::with_inspection("RsLivenessInspection")
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
}

fn unused_import() -> RsInspectionsTestBase {
    RsInspectionsTestBase::with_inspection("RsUnusedImportInspection")
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
}

#[test]
fn resolve_debug_capture_in_panic() {
    resolve().check_by_code(
        r#"
        fn check(count: usize) {
               //X
            if count == 0 { panic!("empty: {count:?}"); }
        }                                  //^
    "#,
    );
}

#[test]
fn resolve_capture_in_println() {
    resolve().check_by_code(
        r#"
        fn main() {
            let name = "rover";
              //X
            println!("hello {name}");
        }                  //^
    "#,
    );
}

#[test]
fn resolve_width_capture_in_format() {
    resolve().check_by_code(
        r#"
        fn main() {
            let value = 1;
            let width = 4;
              //X
            let _ = format!("{value:width$}");
        }                          //^
    "#,
    );
}

#[test]
fn resolve_capture_to_const() {
    resolve().check_by_code(
        r#"
        const LIMIT: u32 = 3;
            //X
        fn main() {
            eprintln!("{LIMIT}");
        }              //^
    "#,
    );
}

#[test]
fn resolve_capture_in_assert() {
    resolve().check_by_code(
        r#"
        fn check(count: usize) {
               //X
            assert!(count > 0, "{count}");
        }                       //^
    "#,
    );
}

#[test]
fn resolve_capture_in_assert_eq() {
    resolve().check_by_code(
        r#"
        fn check(left: usize, right: usize) {
                                //X
            assert_eq!(left, right, "{left} != {right}");
        }                                     //^
    "#,
    );
}

#[test]
fn resolve_capture_in_write() {
    resolve().check_by_code(
        r#"
        use std::fmt::Write;
        fn check(out: &mut String, count: usize) {
                                 //X
            let _ = writeln!(out, "{count}");
        }                         //^
    "#,
    );
}

#[test]
fn capture_shadowed_by_named_argument_is_not_a_reference() {
    resolve().check_by_code(
        r#"
        fn check(count: usize) {
            println!("{count}", count = 1);
        }             //^ unresolved
    "#,
    );
}

#[test]
fn panic_message_before_edition_2021_is_not_a_format_string() {
    resolve().edition(Edition::Edition2018).check_by_code(
        r#"
        fn check(count: usize) {
            panic!("{count}");
        }           //^ unresolved
    "#,
    );
}

#[test]
fn resolve_capture_in_user_macro_forwarding_to_format() {
    resolve().check_by_code(
        r#"
        macro_rules! log_it {
            ($($t:tt)*) => { println!($($t)*) };
        }
        fn main() {
            let count = 1;
              //X
            log_it!("count: {count}");
        }                    //^
    "#,
    );
}

#[test]
fn string_of_user_macro_not_forwarding_to_format_is_not_a_format_string() {
    resolve().check_by_code(
        r#"
        macro_rules! id {
            ($e:expr) => { $e };
        }
        fn main() {
            let count = 1;
            let _ = id!("count: {count}");
        }                       //^ unresolved
    "#,
    );
}

#[test]
fn resolve_capture_in_unexpanded_logging_macro() {
    resolve().check_by_code(
        r#"
        fn main() {
            let count = 1;
              //X
            info!(target: "app", "count: {count}", other = 2);
        }                                 //^
    "#,
    );
}

#[test]
fn resolve_capture_in_nested_scope() {
    resolve().check_by_code(
        r#"
        fn main() {
            let count = 1;
            {
                let count = 2;
                  //X
                println!("{count}");
            }              //^
        }
    "#,
    );
}

#[test]
fn rename_from_declaration_renames_capture_in_panic() {
    rename().do_test(
        "total",
        r#"
        fn check(/*caret*/count: usize) {
            if count == 0 { panic!("empty: {count:?}"); }
        }
    "#,
        r#"
        fn check(total: usize) {
            if total == 0 { panic!("empty: {total:?}"); }
        }
    "#,
    );
}

#[test]
fn rename_from_capture_in_panic() {
    rename().do_test(
        "total",
        r#"
        fn check(count: usize) {
            if count == 0 { panic!("empty: {/*caret*/count:?}"); }
        }
    "#,
        r#"
        fn check(total: usize) {
            if total == 0 { panic!("empty: {total:?}"); }
        }
    "#,
    );
}

#[test]
fn rename_renames_only_captures_without_text_occurrences() {
    rename().do_test_by_file_tree(
        "total",
        r#"
    //- main.rs
        fn check(/*caret*/count: usize) {
            println!("count: {count:?}, {count:>count$}, {count}", count = count);
            if count == 0 { panic!("empty: {count}"); }
        }
    "#,
        r#"
    //- main.rs
        fn check(total: usize) {
            println!("count: {count:?}, {count:>count$}, {count}", count = total);
            if total == 0 { panic!("empty: {total}"); }
        }
    "#,
    );
}

#[test]
fn rename_from_capture_renames_declaration_and_other_captures() {
    rename().do_test_by_file_tree(
        "total",
        r#"
    //- main.rs
        fn check(count: usize) {
            assert!(count > 0, "{count}");
            if count == 0 { panic!("empty: {/*caret*/count:?}, {count:count$}"); }
        }
    "#,
        r#"
    //- main.rs
        fn check(total: usize) {
            assert!(total > 0, "{total}");
            if total == 0 { panic!("empty: {total:?}, {total:total$}"); }
        }
    "#,
    );
}

#[test]
fn rename_with_text_occurrences_in_format_string() {
    rename().do_test(
        "total",
        r#"
        fn check(/*caret*/count: usize) {
            println!("count: {count}");
        }
    "#,
        r#"
        fn check(total: usize) {
            println!("total: {total}");
        }
    "#,
    );
}

#[test]
fn rename_width_capture() {
    rename().do_test(
        "w",
        r#"
        fn main() {
            let value = 1;
            let /*caret*/width = 4;
            println!("{value:width$} {width}");
        }
    "#,
        r#"
        fn main() {
            let value = 1;
            let w = 4;
            println!("{value:w$} {w}");
        }
    "#,
    );
}

#[test]
fn no_unused_variable_for_captures() {
    liveness().check_by_text(
        r#"
        use std::fmt::Write;

        fn check(count: usize) {
            if count == 0 { panic!("empty: {count:?}"); }
        }

        fn print(a: u32, b: u32, c: u32, d: u32, e: bool) {
            println!("{a}");
            eprintln!("{b:>5}");
            let _ = format!("{c:#?}");
            assert!(e, "{d}");
        }

        fn write(out: &mut String, x: u32, width: usize) {
            let _ = write!(out, "{x:width$}");
            let _ = writeln!(out, "{x}");
        }
    "#,
    );
}

#[test]
fn no_unused_variable_for_captures_in_user_and_logging_macros() {
    liveness().check_by_text(
        r#"
        macro_rules! log_it {
            ($($t:tt)*) => { println!($($t)*) };
        }

        fn check(a: u32, b: u32) {
            log_it!("{a}");
            info!(target: "app", "{b}");
        }
    "#,
    );
}

#[test]
fn unused_variable_when_capture_is_shadowed_by_named_argument() {
    liveness().check_by_text(
        r#"
        fn foo(<warning descr="Parameter `a` is never used">a</warning>: u32) {
            println!("{a}", a = 5);
        }
    "#,
    );
}

#[test]
fn no_unused_import_for_const_used_in_capture() {
    unused_import().check_by_text(
        r#"
        mod consts {
            pub const LIMIT: u32 = 3;
        }

        use consts::LIMIT;

        fn main() {
            println!("{LIMIT}");
        }
    "#,
    );
}

#[test]
fn no_unused_import_for_const_used_in_assert_capture() {
    unused_import().check_by_text(
        r#"
        mod consts {
            pub const LIMIT: u32 = 3;
        }

        use consts::LIMIT;

        fn check(value: u32) {
            assert!(value < LIMIT + 1, "{value} exceeds {LIMIT}");
        }
    "#,
    );
}

#[test]
fn no_unused_import_for_trait_used_in_format_argument() {
    unused_import().check_by_text(
        r#"
        struct S;
        trait Trait {
            fn method(&self) -> u32 { 0 }
        }
        impl Trait for S {}

        mod inner {
            use crate::Trait;
            fn check(s: crate::S) {
                let value = s.method();
                println!("{value:?}");
            }
        }
    "#,
    );
}

#[test]
fn unused_import_is_reported_when_capture_is_a_named_argument() {
    unused_import().check_by_text(
        r#"
        mod consts {
            pub const LIMIT: u32 = 3;
        }

        <warning descr="Unused import: `consts::LIMIT`">use consts::LIMIT;</warning>

        fn main() {
            println!("{LIMIT}", LIMIT = 1);
        }
    "#,
    );
}

/// Find usages of the variable at `//^` lists the lines marked with `// - usage`.
#[track_caller]
fn check_find_usages(code: &str) {
    resolve().run(|fixture| {
        fixture.inline_file(code, "main.rs");
        let offset = fixture.find_marker("^").offset;
        let db = fixture.db().clone();
        let file_id = fixture.file_id();
        let usages = expect_hook(fixture.hooks().find_usages(&db, file_id, offset, None));
        let text = db.file_text(file_id).expect("the file has a text");
        let line_index = LineIndex::new(&text);
        let mut actual: Vec<u32> = usages
            .iter()
            .filter_map(|usage| line_index.line_col(usage.offset))
            .map(|position| position.line)
            .collect();
        actual.sort_unstable();
        let expected: Vec<u32> = text
            .lines()
            .enumerate()
            .filter(|(_, line)| line.contains("// - usage"))
            .map(|(index, _)| index as u32)
            .collect();
        assert_eq!(actual, expected);
    });
}

#[test]
fn find_usages_of_captured_variable() {
    check_find_usages(
        r#"
        fn check(count: usize) {
               //^
            if count == 0 { // - usage
                panic!("empty: {count:?}"); // - usage
            }
            println!("{count}", count = 1);
            let _ = format!("{:count$}", 1); // - usage
        }
    "#,
    );
}

#[test]
fn find_usages_of_captured_const() {
    check_find_usages(
        r#"
        const LIMIT: usize = 3;
            //^
        fn check() {
            println!("{LIMIT}"); // - usage
            let _ = LIMIT; // - usage
        }
    "#,
    );
}
