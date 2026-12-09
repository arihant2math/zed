//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/psi/RsCodeFragmentFactoryTest.kt

use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiNode};
use rover_core::psi::ext::*;
use rover_core::psi::rs_code_fragment_factory::RsCodeFragmentFactory;
use rover_core::resolve::Namespaces;
use rover_syntax::generated::nodes::{RsLoopExpr, RsPatBinding, RsStructItem};
use rover_syntax::parser::rust_parser_util::PathParsingMode;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::util::{single_workspace, trim_indent};

use crate::psi_util::find_element_in_editor;

const CLASS: &str = "RsCodeFragmentFactoryTest";

pub fn register(runner: &mut CorpusRunner) {
    runner.register_ported(CLASS, "test resolve string path", test_resolve_string_path);
    runner.register_ported(
        CLASS,
        "test resolve local variable by name",
        test_resolve_local_variable_by_name,
    );
}

fn test_resolve_string_path(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        fixture.inline_main("mod foo { struct S; }");
        let db = fixture.db();
        let workspace = single_workspace(&**fixture.cargo_projects().service());
        let mut packages = workspace.packages();
        let pkg = match (packages.next(), packages.next()) {
            (Some(pkg), None) => pkg,
            _ => panic!("Expected a single package"),
        };
        let target = pkg.targets().next().expect("the package has a target");
        let path = RsCodeFragmentFactory::new(db)
            .create_crate_relative_path("foo::S", &target)
            .expect("a path");
        let declaration = path
            .reference(db)
            .and_then(|it| it.resolve(db))
            .and_then(|it| it.cast::<PsiNode<RsStructItem>>())
            .expect("the path resolves to a struct");
        assert!(declaration.name(db).as_deref() == Some("S"));
    });
}

fn test_resolve_local_variable_by_name(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        fixture.inline_main(&trim_indent(
            r#"
            fn foo() {
                let x = 92;
                loop { println!("", x) }
                //^
            }
        "#,
        ));
        let db = fixture.db();
        let loop_expr = find_element_in_editor::<RsLoopExpr>(fixture);
        let context = AnyRsElement::from_psi_node(loop_expr.upcast()).expect("an element");
        let path = RsCodeFragmentFactory::new(db)
            .create_path(
                "x",
                &context,
                PathParsingMode::Type,
                Namespaces::TYPES_N_VALUES,
            )
            .expect("a path");
        let declaration = path
            .reference(db)
            .and_then(|it| it.resolve(db))
            .and_then(|it| it.cast::<PsiNode<RsPatBinding>>())
            .expect("the path resolves to a binding");
        assert!(declaration.name(db).as_deref() == Some("x"));
    });
}
