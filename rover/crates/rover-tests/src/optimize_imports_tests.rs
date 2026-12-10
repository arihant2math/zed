//! Tests of "Optimize imports" beyond IntelliJ-Rust: unused imports reported by the external
//! linter, imports used or written inside macro calls, the conservative mode of large files and
//! the layouts of rustfmt.

use std::sync::Arc;

use rover_base::openapiext::set_unit_test_mode;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::rs_file::RsFile;
use rover_ide::framework::action::ActionContext;
use rover_ide::refactoring::{
    ExternalUnusedImport, GroupImports, ImportOptimizerOptions, RsImportOptimizer,
    RustfmtImportStyle,
};
use rover_test_harness::fixture::RsTestBase;
use rover_test_harness::harness::{RsInspectionsTestBase, check_by_text};
use rover_test_harness::util::trim_indent;

use crate::engine::RoverEngine;

fn base() -> RsTestBase {
    set_unit_test_mode(true);
    RsTestBase::new()
        .hooks(Arc::new(RoverEngine::new()))
        .enabled_inspections(&["RsUnusedImportInspection"])
}

/// The warning of the linter for the first occurrence of `import` in `text`.
fn reported(text: &str, import: &str) -> ExternalUnusedImport {
    let start = text
        .find(import)
        .unwrap_or_else(|| panic!("`{import}` is not in the file"));
    ExternalUnusedImport {
        range: TextRange::at(
            TextSize::new(start as u32),
            TextSize::new(import.len() as u32),
        ),
        text: import.to_owned(),
    }
}

/// Optimizes the imports of `before` with `options`, the linter reporting `unused` imports,
/// and checks the result against `after`.
#[track_caller]
fn check_with(options: ImportOptimizerOptions, unused: &[&str], before: &str, after: &str) {
    base().run(|fixture| {
        check_by_text(
            fixture,
            &trim_indent(before),
            &trim_indent(after),
            "main.rs",
            |fixture| {
                fixture.with_editor(|db, editor| {
                    editor.commit(db).expect("cannot commit the editor");
                    let mut options = options.clone();
                    options.external_unused = unused
                        .iter()
                        .map(|import| reported(editor.text(), import))
                        .collect();
                    let file = RsFile::from_file_id(db, editor.file_id()).expect("a Rust file");
                    let mut ctx = ActionContext::new(db).with_editor(editor);
                    RsImportOptimizer.process_file_with_options(&mut ctx, &file, &options);
                    ctx.commit().expect("cannot apply the optimized imports");
                });
            },
        );
    });
}

#[track_caller]
fn check(before: &str, after: &str) {
    check_with(ImportOptimizerOptions::default(), &[], before, after);
}

fn rustfmt(group_imports: GroupImports) -> ImportOptimizerOptions {
    ImportOptimizerOptions {
        rustfmt: Some(RustfmtImportStyle {
            reorder_imports: true,
            group_imports,
        }),
        ..ImportOptimizerOptions::default()
    }
}

#[test]
fn removes_imports_reported_by_the_external_linter() {
    // The paths are unresolved without a standard library, so only the compiler knows they are
    // unused.
    check_with(
        ImportOptimizerOptions::default(),
        &["std::collections::HashMap", "Write"],
        r#"
        use std::collections::HashMap;
        use std::io::{Read, Write};

        fn main() {}
    "#,
        r#"
        use std::io::Read;

        fn main() {}
    "#,
    );
}

#[test]
fn ignores_stale_reports_of_the_external_linter() {
    check_with(
        ImportOptimizerOptions::default(),
        &[],
        r#"
        use std::collections::HashMap;

        fn main() {}
    "#,
        r#"
        use std::collections::HashMap;

        fn main() {}
    "#,
    );
    base().run(|fixture| {
        fixture.inline_file(
            "use std::collections::HashMap;\n\nfn main() {}\n",
            "main.rs",
        );
        fixture.with_editor(|db, editor| {
            let stale = ExternalUnusedImport {
                range: TextRange::at(TextSize::new(4), TextSize::new(25)),
                text: "std::collections::HashSet".to_owned(),
            };
            let options = ImportOptimizerOptions {
                external_unused: vec![stale],
                ..ImportOptimizerOptions::default()
            };
            assert_eq!(
                RsImportOptimizer::optimize_imports(db, editor.file_id(), &options),
                None
            );
        });
    });
}

#[test]
fn keeps_imports_used_inside_unexpanded_macro_calls() {
    check(
        r#"
        use foo::Bar;
        use foo::Baz;
        use foo::Draw;

        mod foo {
            pub struct Bar;
            pub struct Baz;
            pub trait Draw { fn draw(&self); }
        }

        fn main() {
            unknown_macro!(Bar, window.draw());
        }
    "#,
        r#"
        use foo::Bar;
        use foo::Draw;

        mod foo {
            pub struct Bar;
            pub struct Baz;
            pub trait Draw { fn draw(&self); }
        }

        fn main() {
            unknown_macro!(Bar, window.draw());
        }
    "#,
    );
}

#[test]
fn keeps_imports_of_slint_like_macros() {
    check(
        r#"
        use ui::{Model, SharedString};

        mod ui {
            pub struct Model;
            pub struct SharedString;
        }

        slint::slint! {
            export component App inherits Window {
                in property <SharedString> title;
                in property <[Model]> rows;
            }
        }

        fn main() {}
    "#,
        r#"
        use ui::{Model, SharedString};

        mod ui {
            pub struct Model;
            pub struct SharedString;
        }

        slint::slint! {
            export component App inherits Window {
                in property <SharedString> title;
                in property <[Model]> rows;
            }
        }

        fn main() {}
    "#,
    );
}

#[test]
fn removes_unused_imports_inside_macro_calls() {
    check(
        r#"
        macro_rules! items {
            ($($i:item)*) => { $($i)* };
        }
        mod foo {
            pub struct Bar;
            pub struct Baz;
            pub struct Qux;
        }
        items! {
            use foo::Bar;
            use foo::Baz;
            use foo::{Bar as Bar2, Qux};
            fn f(_: Bar, _: Bar2) {}
        }
    "#,
        r#"
        macro_rules! items {
            ($($i:item)*) => { $($i)* };
        }
        mod foo {
            pub struct Bar;
            pub struct Baz;
            pub struct Qux;
        }
        items! {
            use foo::Bar;
            use foo::{Bar as Bar2};
            fn f(_: Bar, _: Bar2) {}
        }
    "#,
    );
}

#[test]
fn keeps_imports_of_macro_calls_placing_them_twice() {
    check(
        r#"
        macro_rules! twice {
            ($i:item) => { mod a { $i } mod b { $i } };
        }
        mod foo { pub struct Baz; }
        twice! {
            use crate::foo::Baz;
        }
    "#,
        r#"
        macro_rules! twice {
            ($i:item) => { mod a { $i } mod b { $i } };
        }
        mod foo { pub struct Baz; }
        twice! {
            use crate::foo::Baz;
        }
    "#,
    );
}

#[test]
fn large_files_only_lose_reported_imports() {
    check_with(
        ImportOptimizerOptions {
            large_file_threshold: Some(3),
            ..ImportOptimizerOptions::default()
        },
        &["Write"],
        r#"
        mod foo { pub struct Bar; pub struct Baz; }
        use foo::Baz;
        use std::io::{Read, Write};
        use foo::Bar;

        fn main() {}
    "#,
        r#"
        mod foo { pub struct Bar; pub struct Baz; }
        use foo::Baz;
        use std::io::Read;
        use foo::Bar;

        fn main() {}
    "#,
    );
}

#[test]
fn small_files_are_not_optimized_conservatively() {
    check_with(
        ImportOptimizerOptions {
            large_file_threshold: Some(100),
            ..ImportOptimizerOptions::default()
        },
        &[],
        r#"
        use foo::Baz;
        use foo::Bar;

        mod foo { pub struct Bar; pub struct Baz; }

        fn main() { let _ = Bar; }
    "#,
        r#"
        use foo::Bar;

        mod foo { pub struct Bar; pub struct Baz; }

        fn main() { let _ = Bar; }
    "#,
    );
}

#[test]
fn rustfmt_preserves_groups_separated_by_blank_lines() {
    check_with(
        rustfmt(GroupImports::Preserve),
        &["std::collections::HashMap"],
        r#"
        use std::io::Result;
        use std::collections::HashMap;
        use serde::Serialize;

        use crate::b::B;
        use crate::a::A;
        use crate::c::C;

        mod a { pub struct A; }
        mod b { pub struct B; }
        mod c { pub struct C; }

        fn main() { let _ = (A, B); }
    "#,
        r#"
        use serde::Serialize;
        use std::io::Result;

        use crate::a::A;
        use crate::b::B;

        mod a { pub struct A; }
        mod b { pub struct B; }
        mod c { pub struct C; }

        fn main() { let _ = (A, B); }
    "#,
    );
}

#[test]
fn rustfmt_groups_std_external_and_crate_imports() {
    check_with(
        rustfmt(GroupImports::StdExternalCrate),
        &[],
        r#"
        use crate::a::A;
        use std::io::Result;
        use serde::Serialize;
        use alloc::vec::Vec;

        use self::b::B;
        use core::mem;

        mod a { pub struct A; }
        mod b { pub struct B; }

        fn main() { let _ = (A, B); }
    "#,
        r#"
        use alloc::vec::Vec;
        use core::mem;
        use std::io::Result;

        use serde::Serialize;

        use self::b::B;
        use crate::a::A;

        mod a { pub struct A; }
        mod b { pub struct B; }

        fn main() { let _ = (A, B); }
    "#,
    );
}

#[test]
fn rustfmt_merges_groups_into_one() {
    check_with(
        rustfmt(GroupImports::One),
        &[],
        r#"
        fn main() {
            use std::io::Result;

            use serde::{Serialize, Deserialize};
        }
    "#,
        r#"
        fn main() {
            use serde::{Deserialize, Serialize};
            use std::io::Result;
        }
    "#,
    );
}

#[test]
fn rustfmt_without_reordering_only_removes_unused_imports() {
    check_with(
        ImportOptimizerOptions {
            rustfmt: Some(RustfmtImportStyle {
                reorder_imports: false,
                group_imports: GroupImports::Preserve,
            }),
            ..ImportOptimizerOptions::default()
        },
        &[],
        r#"
        mod foo { pub struct Bar; pub struct Baz; }
        use std::io::Result;
        use foo::Baz;
        use foo::Bar;

        fn main() { let _ = Bar; }
    "#,
        r#"
        mod foo { pub struct Bar; pub struct Baz; }
        use std::io::Result;
        use foo::Bar;

        fn main() { let _ = Bar; }
    "#,
    );
}

#[test]
fn rustfmt_never_moves_imports_across_items() {
    check_with(
        rustfmt(GroupImports::StdExternalCrate),
        &[],
        r#"
        use std::io::Result;

        fn main() {}

        // Late imports.
        use serde::Serialize;
        use core::mem;
    "#,
        r#"
        use std::io::Result;

        fn main() {}

        use core::mem;

        // Late imports.
        use serde::Serialize;
    "#,
    );
}

#[test]
fn unused_imports_offer_to_optimize_imports() {
    set_unit_test_mode(true);
    RsInspectionsTestBase::with_inspection("RsUnusedImportInspection")
        .hooks(Arc::new(RoverEngine::new()))
        .check_fix_by_text(
            "Optimize imports",
            r#"
        <warning descr="Unused import: `foo::Baz`">use foo::Baz/*caret*/;</warning>
        use foo::{Bar, <warning descr="Unused import: `Qux`">Qux</warning>};

        mod foo { pub struct Bar; pub struct Baz; pub struct Qux; }

        fn main() { let _ = Bar; }
    "#,
            r#"
        use foo::Bar;

        mod foo { pub struct Bar; pub struct Baz; pub struct Qux; }

        fn main() { let _ = Bar; }
    "#,
        );
}
