//! Search scopes of Find Usages and Rename: the reverse dependencies of the crate of the
//! searched item, only the defining crate for crate-visible items, and only the enclosing
//! method for `self`. Files outside of the scope must not even be parsed.

use std::sync::Arc;

use rover_base::ids::FileId;
use rover_base::openapiext::set_unit_test_mode;
use rover_base::text::TextSize;
use rover_core::crate_::{CrateGraphServiceExt, CrateRef};
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{RsElementExt, search_references_to_any};
use rover_core::resolve2::DefMapServiceExt;
use rover_db::{GlobalSearchScope, RoverDb};
use rover_syntax::generated::SyntaxKind;
use rover_test_harness::descriptors::ProjectDescriptor;
use rover_test_harness::fixture::{RsTestBase, TestFixture};
use rover_test_harness::hooks::expect_hook;

use crate::engine::RoverEngine;

fn base(descriptor: ProjectDescriptor) -> RsTestBase {
    set_unit_test_mode(true);
    RsTestBase::new()
        .hooks(Arc::new(RoverEngine::new()))
        .descriptor(descriptor)
}

fn file(fixture: &TestFixture, relative: &str) -> FileId {
    fixture
        .vfs()
        .file_id(&fixture.path(relative))
        .unwrap_or_else(|| panic!("no file `{relative}`"))
}

/// Builds all def maps, then forbids parsing `forbidden`, so that the search fails if it
/// visits them.
fn forbid_parsing(fixture: &TestFixture, forbidden: &[&str]) {
    let db = fixture.db();
    db.def_map_service()
        .update_def_map_for_all_crates(db, false);
    let forbidden: Vec<FileId> = forbidden.iter().map(|it| file(fixture, it)).collect();
    for &file_id in &forbidden {
        db.unload_ast(file_id);
    }
    db.check_ast_not_loaded(move |file_id| forbidden.contains(&file_id));
}

/// `(path, line)` of the usages of the named element whose name is at the `//^` marker.
fn find_usages(fixture: &TestFixture, dialog: Option<bool>) -> Vec<(String, u32)> {
    let offset = fixture.find_marker("^").offset;
    let usages = expect_hook(fixture.hooks().find_usages(
        fixture.db(),
        fixture.file_id(),
        offset,
        dialog,
    ));
    let mut usages: Vec<(String, u32)> = usages
        .into_iter()
        .map(|usage| {
            let file_id = fixture.vfs().file_id(&usage.file).expect("usage file");
            let text = fixture.db().file_text(file_id).expect("usage text");
            let line = text[..usize::from(usage.offset)].matches('\n').count() as u32;
            let path = usage
                .file
                .relative_to(fixture.project_dir())
                .unwrap_or_else(|| usage.file.as_str().to_owned());
            (path, line)
        })
        .collect();
    usages.sort();
    usages
}

fn crate_named(db: &RoverDb, name: &str) -> CrateRef {
    db.crate_graph()
        .top_sorted_crates(db)
        .iter()
        .find(|it| it.presentable_name() == name)
        .cloned()
        .unwrap_or_else(|| panic!("no crate `{name}`"))
}

fn presentable_names(crates: &[CrateRef]) -> Vec<String> {
    let mut names: Vec<String> = crates.iter().map(|it| it.presentable_name()).collect();
    names.sort();
    names.dedup();
    names
}

#[test]
fn reverse_dependencies_closure_is_transitive() {
    base(ProjectDescriptor::WithDependency).run(|fixture| {
        fixture.configure_by_file_tree(
            r#"
        //- main.rs
            fn main() {}/*caret*/
        //- trans-lib-2/lib.rs
            pub fn f() {}
        "#,
        );
        let db = fixture.db();
        let trans_lib_2 = crate_named(db, "trans-lib-2");
        let rdeps = db
            .crate_graph()
            .reverse_dependencies_closure(db, &[trans_lib_2]);
        let names = presentable_names(&rdeps);
        for expected in ["trans-lib-2", "trans-lib", "dep-lib-target", "test-package"] {
            assert!(names.iter().any(|it| it == expected), "{names:?}");
        }
        for unexpected in [
            "dep-lib-target-2",
            "trans-common-lib",
            "dep-lib-with-cyclic-dep",
        ] {
            assert!(!names.iter().any(|it| it == unexpected), "{names:?}");
        }
    });
}

#[test]
fn reverse_dependencies_closure_follows_cyclic_dev_dependencies() {
    base(ProjectDescriptor::WithDependency).run(|fixture| {
        fixture.configure_by_file_tree(
            r#"
        //- main.rs
            fn main() {}/*caret*/
        //- cyclic-dep-lib-dev-dep/lib.rs
            pub fn f() {}
        "#,
        );
        let db = fixture.db();
        let dev_dep = crate_named(db, "cyclic-dep-lib-dev-dep");
        let rdeps = db
            .crate_graph()
            .reverse_dependencies_closure(db, &[dev_dep]);
        let names = presentable_names(&rdeps);
        assert_eq!(
            names,
            ["cyclic-dep-lib-dev-dep", "dep-lib-with-cyclic-dep"],
            "{names:?}"
        );
    });
}

#[test]
fn pub_item_of_leaf_crate_is_not_searched_in_sibling_crates() {
    base(ProjectDescriptor::WithWorkspace).run(|fixture| {
        fixture.configure_by_file_tree(
            r#"
        //- crate-a/lib.rs
            pub fn foo() {}
                 //^
            pub fn use_foo() { foo(); }
        //- crate-a/main.rs
            fn main() { crate_a::foo(); }
        //- crate-b/lib.rs
            pub fn foo() {}
            pub fn use_foo() { foo(); }
        //- crate-b/main.rs
            fn main() { crate_b::foo(); }
        "#,
        );
        forbid_parsing(fixture, &["crate-b/lib.rs", "crate-b/main.rs"]);
        assert_eq!(
            find_usages(fixture, None),
            [
                ("crate-a/lib.rs".to_owned(), 2),
                ("crate-a/main.rs".to_owned(), 0)
            ]
        );
    });
}

#[test]
fn pub_item_of_dependency_is_searched_only_in_its_reverse_dependencies() {
    base(ProjectDescriptor::WithDependency).run(|fixture| {
        fixture.configure_by_file_tree(
            r#"
        //- main.rs
            fn main() { dep_lib_target_2::foo(); }
        //- dep-lib-2/lib.rs
            pub fn foo() {}
                 //^
        //- dep-lib/lib.rs
            pub fn foo() {}
            pub fn bar() { foo(); }
        //- trans-lib/lib.rs
            pub fn foo() {}
        "#,
        );
        forbid_parsing(fixture, &["dep-lib/lib.rs", "trans-lib/lib.rs"]);
        assert_eq!(find_usages(fixture, None), [("main.rs".to_owned(), 0)]);
    });
}

#[test]
fn trait_impl_member_is_searched_only_in_reverse_dependencies_of_the_impl() {
    base(ProjectDescriptor::WithDependency).run(|fixture| {
        fixture.configure_by_file_tree(
            r#"
        //- trans-common-lib/lib.rs
            pub trait Tr { fn foo(&self); }
        //- dep-lib-2/lib.rs
            pub struct S2;
            impl trans_common_lib::Tr for S2 { fn foo(&self) {} }
                                                //^
            pub fn bar() { use trans_common_lib::Tr; S2.foo(); }
        //- dep-lib/lib.rs
            pub struct S1;
            impl trans_common_lib::Tr for S1 { fn foo(&self) {} }
            pub fn bar() { use trans_common_lib::Tr; S1.foo(); }
        //- main.rs
            use trans_common_lib::Tr;
            fn main() { dep_lib_target_2::S2.foo(); }
        "#,
        );
        forbid_parsing(fixture, &["dep-lib/lib.rs"]);
        assert_eq!(
            find_usages(fixture, Some(false)),
            [
                ("dep-lib-2/lib.rs".to_owned(), 3),
                ("main.rs".to_owned(), 1)
            ]
        );
    });
}

#[test]
fn trait_member_usages_include_impl_usages_in_one_pass() {
    base(ProjectDescriptor::WithDependency).run(|fixture| {
        fixture.configure_by_file_tree(
            r#"
        //- trans-common-lib/lib.rs
            pub trait Tr { fn foo(&self); }
                              //^
        //- dep-lib-2/lib.rs
            pub struct S2;
            impl trans_common_lib::Tr for S2 { fn foo(&self) {} }
            pub fn bar() { use trans_common_lib::Tr; S2.foo(); }
        //- dep-lib/lib.rs
            pub struct S1;
            impl trans_common_lib::Tr for S1 { fn foo(&self) {} }
            pub fn bar() { use trans_common_lib::Tr; S1.foo(); }
        //- trans-lib/lib.rs
            pub fn foo() {}
            pub fn bar() { foo(); }
        "#,
        );
        forbid_parsing(fixture, &["trans-lib/lib.rs"]);
        assert_eq!(
            find_usages(fixture, None),
            [
                ("dep-lib-2/lib.rs".to_owned(), 2),
                ("dep-lib/lib.rs".to_owned(), 2)
            ]
        );
    });
}

#[test]
fn crate_visible_item_is_searched_only_in_defining_crate() {
    base(ProjectDescriptor::WithWorkspace).run(|fixture| {
        fixture.configure_by_file_tree(
            r#"
        //- crate-a/lib.rs
            mod inner;
            pub(crate) fn foo() {}
                        //^
        //- crate-a/inner.rs
            fn bar() { crate::foo(); }
        //- crate-a/main.rs
            fn foo() {}
            fn main() { foo(); }
        //- crate-a/bin/a.rs
            fn foo() {}
            fn main() { foo(); }
        "#,
        );
        forbid_parsing(fixture, &["crate-a/main.rs", "crate-a/bin/a.rs"]);
        assert_eq!(
            find_usages(fixture, None),
            [("crate-a/inner.rs".to_owned(), 0)]
        );
    });
}

#[test]
fn self_parameter_is_searched_only_in_enclosing_method() {
    base(ProjectDescriptor::WithWorkspace).run(|fixture| {
        fixture.configure_by_file_tree(
            r#"
        //- crate-a/lib.rs
            mod inner;
            pub struct S;
            impl S {
                pub fn foo(&self) -> &Self { self.bar(); self }
                pub fn bar(&self) { let _ = self; }
            }
            fn main() {}/*caret*/
        //- crate-a/inner.rs
            impl crate::S {
                fn baz(&self) -> &Self { self }
            }
        //- crate-a/main.rs
            fn main() {}
        "#,
        );
        let lib = file(fixture, "crate-a/lib.rs");
        forbid_parsing(fixture, &["crate-a/inner.rs", "crate-a/main.rs"]);
        let db = fixture.db();
        let text = db.file_text(lib).expect("lib text");
        let self_offset = TextSize::new(text.find("foo(&self)").expect("foo") as u32 + 5);
        let root = db.rust_syntax(lib).expect("lib syntax");
        let self_parameter = root
            .token_at_offset(self_offset)
            .right_biased()
            .and_then(|token| {
                token
                    .parent_ancestors()
                    .find(|it| it.kind() == SyntaxKind::SELF_PARAMETER.raw())
            })
            .and_then(|node| AnyRsElement::from_psi_node(PsiNode::new(RsNode::from(node))))
            .expect("self parameter");

        let method_range =
            text.find("pub fn foo").expect("method")..text.find("pub fn bar").expect("next method");
        let expected: Vec<usize> = text[method_range.clone()]
            .match_indices("self")
            .map(|(index, _)| method_range.start + index)
            .filter(|&offset| offset != usize::from(self_offset))
            .collect();
        let starts = |references: Vec<Box<dyn rover_core::resolve::ref_::RsReference>>| {
            let mut starts: Vec<usize> = references
                .iter()
                .map(|it| usize::from(it.element().psi().text_range().start()))
                .collect();
            starts.sort();
            starts
        };
        assert_eq!(starts(self_parameter.search_references(db, None)), expected);
        assert_eq!(
            starts(search_references_to_any(
                db,
                std::slice::from_ref(&self_parameter),
                Some(GlobalSearchScope::All)
            )),
            expected
        );
    });
}
