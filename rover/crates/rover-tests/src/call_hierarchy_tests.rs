//! Call hierarchy: preparing items at declarations and call sites, incoming calls through trait
//! methods and of concrete implementations, and outgoing calls in closures and macro calls.

use std::sync::Arc;

use rover_base::ids::FileId;
use rover_base::openapiext::set_unit_test_mode;
use rover_base::text::TextSize;
use rover_core::psi::element::{AnyRsElement, PsiNode};
use rover_core::psi::ext::{RsAbstractableExt, RsAbstractableOwner};
use rover_db::{GlobalSearchScope, RoverDb};
use rover_ide::framework::FilePosition;
use rover_ide::hierarchy::{
    CallDispatch, CallHierarchyItem, HierarchyCall, call_hierarchy_items, incoming_calls,
    outgoing_calls, rdeps_search_scope,
};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsFunction;
use rover_test_harness::descriptors::ProjectDescriptor;
use rover_test_harness::file_tree::file_tree_from_text;
use rover_test_harness::fixture::{RsTestBase, TestFixture};

use crate::engine::RoverEngine;

const STORAGE: &str = r#"
//- main.rs
trait Storage { fn save(&self); }
struct Disk;
struct Cloud;
impl Storage for Disk { fn save(&self) {} }
impl Storage for Cloud { fn save(&self) {} }
fn persist<S: Storage>(s: &S) { s.save(); }
fn persist_dyn(s: &dyn Storage) {
    s.save();
    s.save();
}
fn direct(d: &Disk) { d.save(); }
fn qualified(d: &Disk) { Storage::save(d); }
fn cloud(c: &Cloud) { c.save(); }
fn qualified_generic<S: Storage>(s: &S) { S::save(s); }
fn main() {
    let d = Disk;
    persist(&d);
    direct(&d);
}
"#;

fn run(descriptor: ProjectDescriptor, tree: &str, body: impl Fn(&mut TestFixture, &RoverDb)) {
    set_unit_test_mode(true);
    RsTestBase::new().descriptor(descriptor).run_with_hooks(
        Arc::new(RoverEngine::new()),
        |fixture| {
            fixture.create_file_tree(&file_tree_from_text(tree));
            let db = fixture.db().clone();
            body(fixture, &db);
        },
    );
}

fn file(fixture: &TestFixture, path: &str) -> FileId {
    fixture
        .find_file_in_temp_dir(path)
        .unwrap_or_else(|| panic!("no file `{path}`"))
}

/// The position of the `nth` occurrence of `needle` in `file`, shifted by `shift`.
fn position(db: &RoverDb, file: FileId, needle: &str, nth: usize, shift: u32) -> FilePosition {
    let text = db.file_text(file).unwrap();
    let (offset, _) = text
        .match_indices(needle)
        .nth(nth)
        .unwrap_or_else(|| panic!("no `{needle}` #{nth} in\n{text}"));
    FilePosition {
        file_id: file,
        offset: TextSize::new(offset as u32 + shift),
    }
}

fn single_item(db: &RoverDb, position: FilePosition) -> CallHierarchyItem {
    let items = call_hierarchy_items(db, position);
    assert_eq!(items.len(), 1, "{:?}", labels(db, &items));
    items.into_iter().next().unwrap()
}

fn function_label(db: &RoverDb, function: &PsiNode<RsFunction>) -> String {
    let name = CallHierarchyItem::Function(function.clone()).name(db);
    match function.owner(db) {
        RsAbstractableOwner::Trait(trait_) => {
            let trait_name = trait_.syntax_node(db).identifier().unwrap();
            format!("{}::{name}", trait_name.text())
        }
        RsAbstractableOwner::Impl { impl_, .. } => {
            let self_ty = impl_.syntax_node(db).type_reference().unwrap();
            format!("{}::{name}", self_ty.syntax().text())
        }
        _ => name.to_string(),
    }
}

fn label(db: &RoverDb, item: &CallHierarchyItem) -> String {
    match item {
        CallHierarchyItem::Function(function) => function_label(db, function),
        CallHierarchyItem::Closure(_) => format!("|{}|", item.name(db)),
    }
}

fn labels(db: &RoverDb, items: &[CallHierarchyItem]) -> Vec<String> {
    items.iter().map(|item| label(db, item)).collect()
}

/// `item [via dispatch] @ file:line, ..` for every call.
fn render(db: &RoverDb, calls: &[HierarchyCall]) -> Vec<String> {
    calls
        .iter()
        .map(|call| {
            let dispatch = match &call.dispatch {
                CallDispatch::Direct => String::new(),
                CallDispatch::Trait(method) => format!(" via trait {}", function_label(db, method)),
                CallDispatch::Implementation(method) => {
                    format!(" via impl {}", function_label(db, method))
                }
            };
            let ranges: Vec<String> = call
                .ranges
                .iter()
                .map(|range| {
                    let text = db.file_text(range.file_id).unwrap();
                    let line = text[..range.range.start().into()].lines().count();
                    let path = db.file_path(range.file_id).unwrap();
                    format!("{}:{line}", path.name())
                })
                .collect();
            format!(
                "{}{dispatch} @ {}",
                label(db, &call.item),
                ranges.join(", ")
            )
        })
        .collect()
}

#[test]
fn prepare_on_declarations_and_call_sites() {
    run(ProjectDescriptor::Default, STORAGE, |fixture, db| {
        let main = file(fixture, "main.rs");
        let at = |needle: &str, nth: usize, shift: u32| {
            label(db, &single_item(db, position(db, main, needle, nth, shift)))
        };
        assert_eq!(at("fn save", 0, 3), "Storage::save");
        assert_eq!(at("fn save", 1, 3), "Disk::save");
        assert_eq!(at("fn persist<", 0, 3), "persist");
        assert_eq!(at("persist(&d)", 0, 0), "persist");
        assert_eq!(at("persist(&d)", 0, 7), "persist");
        assert_eq!(at("d.save()", 0, 2), "Disk::save");
        assert_eq!(at("s.save()", 0, 2), "Storage::save");
        assert_eq!(at("Storage::save(d)", 0, 9), "Disk::save");
        assert!(call_hierarchy_items(db, position(db, main, "struct Disk", 0, 7)).is_empty());
        assert!(call_hierarchy_items(db, position(db, main, "let d", 0, 4)).is_empty());
    });
}

#[test]
fn incoming_calls_of_trait_impl_method() {
    run(ProjectDescriptor::Default, STORAGE, |fixture, db| {
        let main = file(fixture, "main.rs");
        let disk_save = single_item(db, position(db, main, "fn save", 1, 3));
        assert_eq!(
            render(db, &incoming_calls(db, &disk_save)),
            [
                "persist via trait Storage::save @ main.rs:6",
                "persist_dyn via trait Storage::save @ main.rs:8, main.rs:9",
                "direct @ main.rs:11",
                "qualified @ main.rs:12",
                "qualified_generic via trait Storage::save @ main.rs:14",
            ]
        );
    });
}

#[test]
fn incoming_calls_of_trait_method() {
    run(ProjectDescriptor::Default, STORAGE, |fixture, db| {
        let main = file(fixture, "main.rs");
        let trait_save = single_item(db, position(db, main, "fn save", 0, 3));
        assert_eq!(
            render(db, &incoming_calls(db, &trait_save)),
            [
                "persist via trait Storage::save @ main.rs:6",
                "persist_dyn via trait Storage::save @ main.rs:8, main.rs:9",
                "direct via impl Disk::save @ main.rs:11",
                "qualified via impl Disk::save @ main.rs:12",
                "cloud via impl Cloud::save @ main.rs:13",
                "qualified_generic via trait Storage::save @ main.rs:14",
            ]
        );
    });
}

#[test]
fn incoming_calls_of_free_function_and_inherent_method() {
    run(
        ProjectDescriptor::Default,
        r#"
        //- main.rs
        struct Counter(u32);
        impl Counter {
            fn new() -> Counter { Counter(start()) }
            fn bump(&mut self) { self.0 += step(); }
        }
        fn start() -> u32 { 0 }
        fn step() -> u32 { 1 }
        fn main() {
            let mut c = Counter::new();
            c.bump();
            let f = step;
            let twice = || { c.bump(); c.bump() };
            nested();
            fn nested() { let _ = start(); }
        }
        "#,
        |fixture, db| {
            let main = file(fixture, "main.rs");
            let start = single_item(db, position(db, main, "fn start", 0, 3));
            assert_eq!(
                render(db, &incoming_calls(db, &start)),
                ["Counter::new @ main.rs:3", "nested @ main.rs:14"]
            );
            let bump = single_item(db, position(db, main, "fn bump", 0, 3));
            assert_eq!(
                render(db, &incoming_calls(db, &bump)),
                ["main @ main.rs:10, main.rs:12, main.rs:12"]
            );
            let step = single_item(db, position(db, main, "fn step", 0, 3));
            assert_eq!(
                render(db, &incoming_calls(db, &step)),
                ["Counter::bump @ main.rs:4"]
            );
        },
    );
}

#[test]
fn outgoing_calls_in_closures_and_macros() {
    run(
        ProjectDescriptor::Default,
        r#"
        //- main.rs
        macro_rules! twice {
            ($e:expr) => { $e; $e; };
        }
        trait Storage { fn save(&self); }
        struct Disk;
        impl Storage for Disk { fn save(&self) {} }
        impl Disk { fn new() -> Disk { Disk } }
        fn log(_: u32) {}
        fn compute() -> u32 { 0 }
        fn run<S: Storage>(s: &S) {
            let d = Disk::new();
            d.save();
            s.save();
            let report = |x: u32| log(x);
            report(compute());
            twice!(log(1));
            fn nested() { compute(); }
            [1, 2].iter().for_each(|_| s.save());
        }
        "#,
        |fixture, db| {
            let main = file(fixture, "main.rs");
            let run_fn = single_item(db, position(db, main, "fn run", 0, 3));
            assert_eq!(
                render(db, &outgoing_calls(db, &run_fn)),
                [
                    "Disk::new @ main.rs:11",
                    "Disk::save @ main.rs:12",
                    "Storage::save via trait Storage::save @ main.rs:13, main.rs:18",
                    "log @ main.rs:14, main.rs:16",
                    "|report| @ main.rs:15",
                    "compute @ main.rs:15",
                ]
            );
        },
    );
}

#[test]
fn closures() {
    run(
        ProjectDescriptor::Default,
        r#"
        //- main.rs
        fn log(_: u32) {}
        fn main() {
            let report = |x: u32| log(x);
            report(1);
            report(2);
            let values: Vec<u32> = Vec::new();
            values.into_iter().for_each(move |x| log(x));
        }
        "#,
        |fixture, db| {
            let main = file(fixture, "main.rs");
            let report = single_item(db, position(db, main, "let report", 0, 4));
            assert_eq!(label(db, &report), "|report|");
            assert_eq!(
                single_item(db, position(db, main, "report(1)", 0, 0)),
                report
            );
            assert_eq!(
                single_item(db, position(db, main, "|x: u32|", 0, 0)),
                report
            );
            assert_eq!(
                render(db, &incoming_calls(db, &report)),
                ["main @ main.rs:4, main.rs:5"]
            );
            assert_eq!(
                render(db, &outgoing_calls(db, &report)),
                ["log @ main.rs:3"]
            );

            let anonymous = single_item(db, position(db, main, "move |x|", 0, 0));
            assert_eq!(label(db, &anonymous), "|{closure}|");
            assert!(incoming_calls(db, &anonymous).is_empty());
            assert_eq!(
                render(db, &outgoing_calls(db, &anonymous)),
                ["log @ main.rs:7"]
            );
        },
    );
}

#[test]
fn incoming_calls_in_macro_arguments() {
    run(
        ProjectDescriptor::Default,
        r#"
        //- main.rs
        macro_rules! call {
            ($f:ident) => { $f() };
        }
        fn target() {}
        fn caller() {
            call!(target);
        }
        fn printer() {
            println!("{:?}", target());
        }
        macro_rules! wrapper {
            ($name:ident, $callee:ident) => { fn $name() { $callee(); } };
        }
        wrapper!(generated, target);
        "#,
        |fixture, db| {
            let main = file(fixture, "main.rs");
            let target = single_item(db, position(db, main, "fn target", 0, 3));
            assert_eq!(
                render(db, &incoming_calls(db, &target)),
                [
                    "caller @ main.rs:6",
                    "printer @ main.rs:9",
                    "generated @ main.rs:14",
                ]
            );
        },
    );
}

#[test]
fn callers_are_searched_in_reverse_dependencies() {
    run(
        ProjectDescriptor::WithDependency,
        r#"
        //- trans-lib/lib.rs
        pub fn base() {}
        pub fn helper() {}
        //- dep-lib/lib.rs
        pub fn helper() { trans_lib::base(); }
        //- main.rs
        fn main() { dep_lib_target::helper(); }
        "#,
        |fixture, db| {
            let main = file(fixture, "main.rs");
            let dep = file(fixture, "dep-lib/lib.rs");
            let trans = file(fixture, "trans-lib/lib.rs");
            let helper = single_item(db, position(db, dep, "fn helper", 0, 3));
            let GlobalSearchScope::Files(files) = rdeps_search_scope(db, &helper.element()) else {
                panic!("the crate of `helper` is known");
            };
            assert!(files.contains(&main));
            assert!(files.contains(&dep));
            assert!(!files.contains(&trans));
            assert_eq!(
                render(db, &incoming_calls(db, &helper)),
                ["main @ main.rs:1"]
            );

            let base = single_item(db, position(db, trans, "fn base", 0, 3));
            let AnyRsElement::Function(_) = base.element() else {
                panic!("`base` is a function");
            };
            assert_eq!(
                render(db, &incoming_calls(db, &base)),
                ["helper @ lib.rs:1"]
            );
        },
    );
}

#[test]
fn default_trait_methods_called_on_concrete_types() {
    run(
        ProjectDescriptor::WithStdlib,
        r#"
        //- main.rs
        trait Named { fn name(&self) -> u8 { 0 } }
        struct Circle;
        struct Square;
        impl Named for Circle { fn name(&self) -> u8 { 1 } }
        impl Named for Square {}
        fn square(s: &Square) -> u8 { s.name() }
        fn circle(c: &Circle) -> u8 { c.name() }
        fn generic<N: Named>(n: &N) -> u8 { n.name() }
        fn boxed(b: Box<dyn Named>) -> u8 { b.name() }
        "#,
        |fixture, db| {
            let main = file(fixture, "main.rs");
            let trait_name = single_item(db, position(db, main, "fn name", 0, 3));
            assert_eq!(
                render(db, &incoming_calls(db, &trait_name)),
                [
                    "square @ main.rs:6",
                    "circle via impl Circle::name @ main.rs:7",
                    "generic via trait Named::name @ main.rs:8",
                    "boxed via trait Named::name @ main.rs:9",
                ]
            );
            let circle_name = single_item(db, position(db, main, "fn name", 1, 3));
            assert_eq!(
                render(db, &incoming_calls(db, &circle_name)),
                [
                    "circle @ main.rs:7",
                    "generic via trait Named::name @ main.rs:8",
                    "boxed via trait Named::name @ main.rs:9",
                ]
            );
            let square = single_item(db, position(db, main, "fn square", 0, 3));
            assert_eq!(
                render(db, &outgoing_calls(db, &square)),
                ["Named::name @ main.rs:6"]
            );
            let generic = single_item(db, position(db, main, "fn generic", 0, 3));
            assert_eq!(
                render(db, &outgoing_calls(db, &generic)),
                ["Named::name via trait Named::name @ main.rs:8"]
            );
        },
    );
}
