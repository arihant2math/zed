//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/macros/RsMacroExpansionRangeMappingTest.kt

use rover_core::macros::rs_expanded_element::name_identifier;
use rover_core::macros::{RsExpandedElementPsiElementExt, RsExpandedElementSyntaxTokenExt};
use rover_core::psi::attr_cache::AttrCache;
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsAttrProcMacroOwner, RsAttrProcMacroOwner, RsPossibleMacroCallBodyExt,
    RsPossibleMacroCallExt, RsReferenceElement,
};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsBinaryExpr, RsMetaItem};
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::hooks::expect_hook;
use rover_test_harness::json_runner::{
    Arg, CorpusRunner, DriverContext, MethodContext, Unsupported,
};
use rover_test_harness::markers::has_caret_marker;
use rover_test_harness::register_ported;
use rover_test_harness::util::trim_indent;

use crate::engine::resolve::{element_at_marker, rust_root};

const CLASS: &str = "RsMacroExpansionRangeMappingTest";

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsMacroExpansionRangeMappingTest",
        [test_expression]
    );
    runner.register(CLASS, "checkOffset", check_offset_driver);
    runner.register(CLASS, "checkNotFound", check_not_found_driver);
    runner.register(CLASS, "checkFullyMapped", check_fully_mapped_driver);
}

type Refiner = fn(&RoverDb, &AnyRsElement) -> SyntaxElement;

fn identity(db: &RoverDb, element: &AnyRsElement) -> SyntaxElement {
    element.syntax(db).into()
}

/// `SELECT_NAME`: `(e as RsNameIdentifierOwner).nameIdentifier!!`.
fn select_name(db: &RoverDb, element: &AnyRsElement) -> SyntaxElement {
    name_identifier(db, &element.psi())
        .expect("the resolved element has a name identifier")
        .into()
}

fn refiner_arg(ctx: &DriverContext<'_>, method: &str) -> Result<Refiner, Unsupported> {
    match ctx.call.positional().get(1) {
        None => Ok(identity),
        Some(Arg::Symbol { name }) if name == "SELECT_NAME" => Ok(select_name),
        Some(other) => Err(Unsupported::new(format!(
            "`{method}` refiner {other:?} is not supported"
        ))),
    }
}

/// `checkOffset(code, refiner)` with the refiner `{ it }` or `SELECT_NAME`.
fn check_offset_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = ctx.call.string(0)?;
    let refiner = refiner_arg(ctx, "checkOffset")?;
    ctx.base()
        .run(|fixture| check_offset(fixture, code, refiner));
    Ok(())
}

/// `checkNotFound(code, refiner)` with the refiner `{ it }` or `SELECT_NAME`.
fn check_not_found_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = ctx.call.string(0)?;
    let refiner = refiner_arg(ctx, "checkNotFound")?;
    ctx.base()
        .run(|fixture| check_not_found(fixture, code, refiner));
    Ok(())
}

/// `checkFullyMapped(code)`.
fn check_fully_mapped_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = ctx.call.string(0)?;
    ctx.base().run(|fixture| check_fully_mapped(fixture, code));
    Ok(())
}

/// Resolves the reference at `//^`, refines the result and returns it together with the element
/// of the macro call body it was expanded from.
fn resolve_in_expansion(
    fixture: &TestFixture,
    refiner: Refiner,
) -> (SyntaxElement, Option<SyntaxToken>) {
    let db = fixture.db();
    let marker = fixture.find_marker("^");
    assert!(marker.data.is_empty(), "Did not expect marker data");
    let reference = expect_hook(element_at_marker(
        db,
        fixture.file_id(),
        marker.offset,
        false,
        |it| it.is_reference_element(),
    ))
    .expect("no reference element at the marker");
    let resolved = reference
        .reference(db)
        .and_then(|it| it.resolve(db))
        .unwrap_or_else(|| panic!("Failed to resolve {}", reference.text(db)));
    let element_in_expansion = refiner(db, &resolved);
    let (is_expanded_from_macro, expanded_from) = match &element_in_expansion {
        SyntaxElement::Node(node) => {
            let node = PsiNode::new(RsNode::from(node.clone()));
            (
                node.is_expanded_from_macro(db),
                node.find_element_expanded_from(db, true),
            )
        }
        SyntaxElement::Token(token) => (
            token.is_expanded_from_macro(db),
            token.find_element_expanded_from(db, true),
        ),
    };
    assert!(is_expanded_from_macro, "Must resolve to macro expansion");
    (element_in_expansion, expanded_from)
}

fn check_not_found(fixture: &mut TestFixture, code: &str, refiner: Refiner) {
    fixture.inline_main(code);
    let (_, element_in_call_body) = resolve_in_expansion(fixture, refiner);
    assert!(
        element_in_call_body.is_none(),
        "Expected no element expanded from, got: {element_in_call_body:?}"
    );
}

fn check_offset(fixture: &mut TestFixture, code: &str, refiner: Refiner) {
    assert!(
        has_caret_marker(code),
        "Please, add `/*caret*/` marker to\n{code}"
    );
    fixture.inline_main(code);
    let (element_in_expansion, expanded_from) = resolve_in_expansion(fixture, refiner);
    let db = fixture.db();
    let element_in_call_body = expanded_from.expect("Failed to find element expanded from");
    assert_eq!(
        fixture.caret_offset(),
        element_in_call_body.text_range().start()
    );

    // do reverse translation of offsets and check that they are equal to original
    let recovered_elements_in_expansion: Vec<SyntaxToken> = element_in_call_body
        .find_expansion_elements(db, &AttrCache::NoCache)
        .expect("recoveredElementsInExpansion must not be null");
    let [recovered_element_in_expansion] = recovered_elements_in_expansion.as_slice() else {
        panic!("Expected list of 1 element, got: {recovered_elements_in_expansion:?}");
    };
    assert_eq!(
        element_in_expansion.text_range().start(),
        recovered_element_in_expansion.text_range().start()
    );
}

/// Checks that the body of the only attribute macro call of `code` is mapped to its expansion
/// by a single range that covers the `/*<selection>*/` part of `code`.
fn check_fully_mapped(fixture: &mut TestFixture, code: &str) {
    let prepared_code = trim_indent(code)
        .replace("/*<selection>*/", "<selection><caret>")
        .replace("/*</selection>*/", "</selection>");
    fixture.inline_main(&prepared_code);
    let db = fixture.db();
    let root = expect_hook(rust_root(db, fixture.file_id()));
    let macro_calls: Vec<PsiNode<RsMetaItem>> = root
        .descendants()
        .skip(1)
        .filter_map(|node| {
            AnyRsAttrProcMacroOwner::from_psi_node(PsiNode::new(RsNode::from(node)))
        })
        .filter_map(|owner| owner.proc_macro_attribute(db)?.attr().cloned())
        .collect();
    let [macro_call] = macro_calls.as_slice() else {
        panic!(
            "Expected a single attribute macro call, found {}",
            macro_calls.len()
        );
    };
    let expansion = macro_call
        .expansion_result(db)
        .unwrap_or_else(|err| panic!("Failed to expand the macro call: {err:?}"));
    let ranges = expansion.ranges(db);
    let ranges = ranges.ranges();
    assert!(
        ranges.len() == 1,
        "Expected `1` mappable range, found `{}` ranges",
        ranges.len()
    );
    let body_start = macro_call
        .body_text_range(db)
        .expect("the macro call has a body")
        .start();
    let mapped_source_range = ranges[0].src_range() + body_start;
    fixture.with_editor(|_, editor| {
        editor.set_selection(mapped_source_range.start(), mapped_source_range.end());
    });
    fixture.check_result(&prepared_code);
}

fn test_expression(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        check_offset(
            fixture,
            "
        macro_rules! gen_foo {
            ($ e:expr) => { fn foo() { $ e; } };
        }
        gen_foo! {
            /*caret*/2 + 2
        }
        use self::foo;
                //^
    ",
            |db, it| {
                it.descendant_of_type_strict::<PsiNode<RsBinaryExpr>>(db)
                    .expect("the function has a binary expression")
                    .syntax(db)
                    .into()
            },
        );
    });
}
