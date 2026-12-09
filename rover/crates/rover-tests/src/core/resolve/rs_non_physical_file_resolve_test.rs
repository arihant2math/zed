//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/resolve/RsNonPhysicalFileResolveTest.kt

use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::ext::RsReferenceElement;
use rover_core::psi::rs_file::RsFile;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};

const CLASS: &str = "RsNonPhysicalFileResolveTest";

pub fn register(runner: &mut CorpusRunner) {
    runner.register_ported(CLASS, "test resolve everything", test_resolve_everything);
    runner.register_ported(CLASS, "test macro 2", test_macro_2);
}

/// `memoryOnlyFile(code)`: a file without a virtual file.
fn memory_only_file(code: &str) -> RsFile {
    RsPsiFactory::new().create_file(code)
}

/// The elements of `file` that have a reference, in tree order.
fn references(db: &RoverDb, file: &RsFile) -> Vec<PsiNode<RsNode>> {
    file.syntax_node(db)
        .syntax()
        .descendants()
        .map(|node| PsiNode::new(RsNode::from(node)))
        .filter(|it| it.is_reference_element())
        .collect()
}

fn try_resolve_everything(db: &RoverDb, file: &RsFile) {
    for element in references(db, file) {
        if let Some(reference) = element.reference(db) {
            reference.resolve(db);
        }
    }
}

fn check_everything_is_resolved(db: &RoverDb, file: &RsFile) {
    for element in references(db, file) {
        if let Some(reference) = element.reference(db) {
            assert!(
                reference.resolve(db).is_some(),
                "{:?} `{}` should be resolved",
                element.kind(),
                element.text(db)
            );
        }
    }
}

fn test_resolve_everything(ctx: &MethodContext<'_>) {
    let code = "
            extern crate foo;

            use foo;
            use std::io;
            use self::bar;
            use super::baz;

            mod not_here;

            mod innner {
                mod not_there_either;
                use super::not_here;
                use super::super::super::quux;
            }

            fn main() {
                let h = ::std::collections::Vec::<i32>new();
            }

            struct S;

            trait T: foo::Bar {}
        ";
    ctx.run(|fixture| try_resolve_everything(fixture.db(), &memory_only_file(code)));
}

fn test_macro_2(ctx: &MethodContext<'_>) {
    let code = "
            macro macro2() {}
            fn main() {
                macro2!();
            }
        ";
    ctx.run(|fixture| check_everything_is_resolved(fixture.db(), &memory_only_file(code)));
}
