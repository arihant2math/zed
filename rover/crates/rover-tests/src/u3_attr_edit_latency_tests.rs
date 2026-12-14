//! Regression tests for edits inside the input of attribute and derive macros (U3F03): a change
//! of the body of an item under a procedural macro updates the expansion of the item without
//! rebuilding the def map of the crate, unless the items of the expansion change.

use std::sync::Arc;

use rover_base::openapiext::set_unit_test_mode;
use rover_ide::annotator::{
    AnnotatorBase, RsErrorAnnotator, attribute_macro_member_problems, macro_expansion_problems,
};
use rover_ide::framework::Annotation;
use rover_syntax::generated::SyntaxKind;
use rover_test_harness::descriptors::ProjectDescriptor;
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::harness::RsTypificationTestBase;
use rover_test_harness::hooks::expect_hook;

use crate::engine::RoverEngine;

fn engine() -> Arc<RoverEngine> {
    set_unit_test_mode(true);
    Arc::new(RoverEngine::new())
}

fn typification() -> RsTypificationTestBase {
    RsTypificationTestBase::new()
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithProcMacros)
}

fn def_map_timestamp(fixture: &TestFixture) -> i64 {
    expect_hook(
        fixture
            .hooks()
            .def_map_timestamp(fixture.db(), fixture.file_id()),
    )
}

fn type_at_marker(fixture: &TestFixture) -> Option<String> {
    let marker = fixture.find_marker("^");
    expect_hook(
        fixture
            .hooks()
            .expr_type_at(fixture.db(), fixture.file_id(), marker.offset, false),
    )
}

/// Replaces the text of `main.rs` and lets the macro expansion task run, as after an edit.
fn edit(fixture: &mut TestFixture, text: &str) {
    fixture.configure_by_text_named("main.rs", text);
}

/// Opens `before`, then edits it to each of `edits` in turn, checking the type at the `//^`
/// marker after every version and whether the def map was rebuilt by the edit.
fn check_edits(before: &str, ty: &str, edits: &[(&str, &str, bool)]) {
    typification().run(|fixture| {
        fixture.inline_file(before, "main.rs");
        assert_eq!(type_at_marker(fixture).as_deref(), Some(ty));
        for &(after, ty, rebuilds) in edits {
            let timestamp = def_map_timestamp(fixture);
            edit(fixture, after);
            assert_eq!(
                def_map_timestamp(fixture) != timestamp,
                rebuilds,
                "the def map should {}be rebuilt by the edit to\n{after}",
                if rebuilds { "" } else { "not " },
            );
            assert_eq!(
                type_at_marker(fixture).as_deref(),
                Some(ty),
                "after the edit to\n{after}"
            );
        }
    });
}

const ATTR_IMPL: &str = r#"
    use test_proc_macros::attr_as_is;
    struct S;
    #[attr_as_is]
    impl S {
        fn foo(&self) -> u16 {
            let edited = "cannot saturate spot color";
            0
        }
    }
    fn main() {
        let x = S.foo();
        x;
    } //^
"#;

#[test]
fn edit_in_string_literal_in_attr_macro_impl_does_not_rebuild_def_map() {
    check_edits(
        ATTR_IMPL,
        "u16",
        &[
            (&ATTR_IMPL.replace("saturate", "saturatex"), "u16", false),
            (ATTR_IMPL, "u16", false),
        ],
    );
}

#[test]
fn edit_of_method_in_attr_macro_impl_updates_expansion_without_rebuild() {
    let renamed = ATTR_IMPL
        .replace("fn foo(&self) -> u16", "fn bar(&self) -> u32")
        .replace("S.foo()", "S.bar()");
    check_edits(
        ATTR_IMPL,
        "u16",
        &[(&renamed, "u32", false), (ATTR_IMPL, "u16", false)],
    );
}

#[test]
fn edit_changing_items_of_attr_macro_expansion_rebuilds_def_map() {
    let before = r#"
        use test_proc_macros::attr_replace_with_attr;
        #[attr_replace_with_attr(struct A; impl A { fn get(&self) -> u8 { 0 } })]
        struct S;
        fn main() {
            let x = A.get();
            x;
        } //^
    "#;
    let after = before
        .replace(
            "struct A; impl A { fn get(&self) -> u8",
            "struct B; impl B { fn get(&self) -> u16",
        )
        .replace("A.get()", "B.get()");
    check_edits(before, "u8", &[(&after, "u16", true), (before, "u8", true)]);
}

#[test]
fn edit_in_field_of_struct_with_derive_macro_does_not_rebuild_def_map() {
    let before = r#"
        use test_proc_macros::DeriveImplForFoo;
        #[derive(DeriveImplForFoo)] // impl Foo { fn foo(&self) -> Bar {} }
        struct Foo {
            field: u8,
        }
        struct Bar;
        fn main() {
            let x = Foo { field: 0 }.foo();
            x;
        } //^
    "#;
    let after = before.replace("field: u8", "field: u16");
    check_edits(
        before,
        "Bar",
        &[(&after, "Bar", false), (before, "Bar", false)],
    );
}

#[test]
fn changing_self_type_of_attr_macro_impl_rebuilds_def_map() {
    let before = ATTR_IMPL.replace("struct S;", "struct S;\n    struct T;");
    let after = before
        .replace("impl S", "impl T")
        .replace("S.foo()", "T.foo()");
    check_edits(
        &before,
        "u16",
        &[(&after, "u16", true), (&before, "u16", true)],
    );
}

/// The problems of a member of an item expanded by an attribute macro, which the diagnostics of
/// an edit check, are those of the expansion of the whole item in the member.
#[test]
fn problems_of_attr_macro_member_are_those_of_whole_expansion() {
    typification().run(|fixture| {
        fixture.inline_file(
            r#"
            use test_proc_macros::attr_as_is;
            struct S;
            #[attr_as_is]
            impl S {
                fn first(&self) {
                    break;
                }
                fn second(&self) {
                    let _ = 1;
                    continue;
                }
                fn third(&self) {}
            }
            fn main() {}
        "#,
            "main.rs",
        );
        let db = fixture.db();
        RsErrorAnnotator::enable_annotator(db);
        let file = fixture.file_id();
        let root = db.rust_syntax(file).expect("main.rs is a Rust file");
        let owner = root
            .descendants()
            .find(|node| node.kind() == SyntaxKind::IMPL_ITEM.raw())
            .expect("the impl exists");
        let summary = |annotations: &[Annotation]| {
            annotations
                .iter()
                .map(|it| (it.range, it.message.clone(), it.error_code.clone()))
                .collect::<Vec<_>>()
        };
        let whole = macro_expansion_problems(db, file, &root, &owner);
        for (name, problems) in [("fn first", 1), ("fn second", 1), ("fn third", 0)] {
            let member = owner
                .descendants()
                .find(|node| {
                    node.kind() == SyntaxKind::FUNCTION.raw()
                        && node.text().to_string().starts_with(name)
                })
                .expect("the member exists");
            let range = member.text_range();
            let expected: Vec<_> = summary(&whole)
                .into_iter()
                .filter(|(it, ..)| range.contains_range(*it))
                .collect();
            assert_eq!(expected.len(), problems, "{name}: {:?}", summary(&whole));
            let found = attribute_macro_member_problems(db, file, &root, &owner, &member);
            assert_eq!(summary(&found), expected, "{name}");
        }
    });
}
