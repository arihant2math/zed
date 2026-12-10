//! Tests of `macro_rules!` features of Rust 1.81+: the `expr_2021` fragment specifier, the
//! edition 2024 `expr` fragment specifier and meta variable expressions (`$$`, `${count(..)}`,
//! `${index()}`, `${len()}`, `${ignore(..)}` and `${concat(..)}`).

use std::sync::Arc;

use rover_base::openapiext::set_unit_test_mode;
use rover_cargo::project::workspace::Edition;
use rover_test_harness::descriptors::ProjectDescriptor;
use rover_test_harness::harness::{
    RsMacroExpansionTestBase, RsResolveTestBase, RsTypificationTestBase,
};

use crate::engine::RoverEngine;

fn engine() -> Arc<RoverEngine> {
    set_unit_test_mode(true);
    Arc::new(RoverEngine::new())
}

fn expansion(edition: Edition) -> RsMacroExpansionTestBase {
    RsMacroExpansionTestBase::new()
        .hooks(engine())
        .edition(edition)
}

const EXPR_KIND_MACRO: &str = r#"
    macro_rules! kind {
        ($e:expr) => { struct Expr; };
        ($($t:tt)*) => { struct Other; };
    }
    macro_rules! kind_2021 {
        ($e:expr_2021) => { struct Expr; };
        ($($t:tt)*) => { struct Other; };
    }
    kind!(1 + 2);
    kind!(const { 1 });
    kind!(_);
    kind_2021!(1 + 2);
    kind_2021!(const { 1 });
    kind_2021!(_);
"#;

#[test]
fn expr_matches_const_block_and_underscore_in_edition_2024() {
    expansion(Edition::Edition2024).do_test(
        EXPR_KIND_MACRO,
        &[
            ("struct Expr;", None),
            ("struct Expr;", None),
            ("struct Expr;", None),
            ("struct Expr;", None),
            ("struct Other;", None),
            ("struct Other;", None),
        ],
    );
}

#[test]
fn expr_is_expr_2021_before_edition_2024() {
    for edition in [Edition::Edition2018, Edition::Edition2021] {
        expansion(edition).do_test(
            EXPR_KIND_MACRO,
            &[
                ("struct Expr;", None),
                ("struct Other;", None),
                ("struct Other;", None),
                ("struct Expr;", None),
                ("struct Other;", None),
                ("struct Other;", None),
            ],
        );
    }
}

#[test]
fn expr_2021_substitution_is_parenthesized() {
    expansion(Edition::Edition2024).do_test(
        r#"
        macro_rules! twice {
            ($e:expr_2021) => { fn f() -> i32 { $e * 2 } };
        }
        twice!(1 + 2);
    "#,
        &[("fn f() -> i32 { (1 + 2) * 2 }", None)],
    );
}

#[test]
fn count() {
    expansion(Edition::Edition2021).do_test(
        r#"
        macro_rules! count {
            ($($x:ident),*) => { const N: usize = ${count($x)}; };
        }
        count!(a, b, c);
        count!();
    "#,
        &[("const N: usize = 3;", None), ("const N: usize = 0;", None)],
    );
}

#[test]
fn count_with_depth() {
    expansion(Edition::Edition2021).do_test(
        r#"
        macro_rules! count {
            ($($($x:ident)*);*) => {
                const OUTER: usize = ${count($x, 1)};
                const ALL: usize = ${count($x)};
                const INNER: [usize; ${count($x, 1)}] = [$(${count($x)}),*];
            };
        }
        count!(a b c; d; e f);
    "#,
        &[(
            "const OUTER: usize = 3; const ALL: usize = 6; const INNER: [usize; 3] = [3, 1, 2];",
            None,
        )],
    );
}

#[test]
fn index_and_len() {
    expansion(Edition::Edition2021).do_test(
        r#"
        macro_rules! idx {
            ($($x:ident),*) => { $(const $x: (usize, usize) = (${index()}, ${len()});)* };
        }
        idx!(A, B, C);
    "#,
        &[(
            "const A: (usize, usize) = (0, 3); \
             const B: (usize, usize) = (1, 3); \
             const C: (usize, usize) = (2, 3);",
            None,
        )],
    );
}

#[test]
fn index_and_len_with_depth() {
    expansion(Edition::Edition2021).do_test(
        r#"
        macro_rules! idx {
            ($($($x:ident)*);*) => {
                $($(const $x: [usize; 4] = [${index(1)}, ${len(1)}, ${index()}, ${len()}];)*)*
            };
        }
        idx!(A B; C);
    "#,
        &[(
            "const A: [usize; 4] = [0, 2, 0, 2]; \
             const B: [usize; 4] = [0, 2, 1, 2]; \
             const C: [usize; 4] = [1, 2, 0, 1];",
            None,
        )],
    );
}

#[test]
fn ignore() {
    expansion(Edition::Edition2021).do_test(
        r#"
        macro_rules! units {
            ($($x:ident),*) => { $(${ignore($x)} struct Unit;)* };
        }
        units!(a, b);
    "#,
        &[("struct Unit; struct Unit;", None)],
    );
}

#[test]
fn dollar_dollar() {
    expansion(Edition::Edition2021).do_test(
        r#"
        macro_rules! outer {
            ($name:ident) => {
                macro_rules! $name {
                    ($$x:expr) => { $$x };
                    ($$($$y:ident)*) => { $$($$y)* };
                }
            };
        }
        outer!(inner);
    "#,
        &[(
            "macro_rules! inner { ($x:expr) => { $x }; ($($y:ident)*) => { $($y)* }; }",
            None,
        )],
    );
}

#[test]
fn concat() {
    expansion(Edition::Edition2021).do_test(
        r#"
        macro_rules! make_fn {
            ($name:ident, $($arg:ident),*) => {
                fn ${concat(run_, $name)}() -> usize {
                    ${count($arg)}
                }
            };
        }
        make_fn!(alpha, a, b, c);
    "#,
        &[("fn run_alpha() -> usize { 3 }", None)],
    );
}

#[test]
fn concat_of_literals_and_repeated_vars() {
    expansion(Edition::Edition2021).do_test(
        r#"
        macro_rules! getters {
            ($($field:ident),*) => { $(fn ${concat(get_, $field, "_value", 2)}() {})* };
        }
        getters!(a, b);
    "#,
        &[("fn get_a_value2() {} fn get_b_value2() {}", None)],
    );
}

const MAKE_FN: &str = r#"
    macro_rules! make_fn {
        ($name:ident, $($arg:ident),*) => {
            fn ${concat(run_, $name)}() -> usize {
                ${count($arg)}
            }
        };
    }
    make_fn!(alpha, a, b, c);
"#;

#[test]
fn concat_generated_function_resolves() {
    RsResolveTestBase::new()
        .hooks(engine())
        .descriptor(ProjectDescriptor::Default)
        .resolve_by_file_tree(&format!(
            "//- main.rs{MAKE_FN}
    fn main() {{
        run_alpha();
    }} //^ main.rs
"
        ));
}

#[test]
fn concat_generated_function_type() {
    RsTypificationTestBase::new()
        .hooks(engine())
        .test_expr(&format!(
            "{MAKE_FN}
    fn main() {{
        let x = run_alpha();
        x;
    }} //^ usize
"
        ));
}
