//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/psi/RsAttributeTest.kt

use rover_core::psi::element::{FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsDocAndAttributeOwner, AnyRsInnerAttributeOwner, AnyRsOuterAttributeOwner, RsAttrExt,
    RsDocAndAttributeOwnerExt, RsInnerAttributeOwner, RsOuterAttributeOwner,
};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsForeignModItem, RsStmt};
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::json_runner::{Arg, CorpusRunner, DriverContext, Unsupported};

use crate::psi_util::find_element_in_editor;

const CLASS: &str = "RsAttributeTest";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AttributeType {
    Outer,
    Inner,
    Both,
    None,
}

impl AttributeType {
    fn from_arg(arg: &Arg) -> Result<AttributeType, Unsupported> {
        match arg.symbol_name() {
            Some("Outer") => Ok(AttributeType::Outer),
            Some("Inner") => Ok(AttributeType::Inner),
            Some("Both") => Ok(AttributeType::Both),
            Some("None") => Ok(AttributeType::None),
            _ => Err(Unsupported::new(format!("unknown attribute type {arg:?}"))),
        }
    }
}

fn check_element(db: &RoverDb, element: &PsiNode<RsNode>, ty: AttributeType) {
    let inner_owner = AnyRsInnerAttributeOwner::from_psi_node(element.clone());
    let outer_owner = AnyRsOuterAttributeOwner::from_psi_node(element.clone());
    let attributes = AnyRsDocAndAttributeOwner::from_psi_node(element.clone())
        .map(|owner| owner.query_attributes(db));
    let is_inner = inner_owner.is_some();
    let has_inner = attributes
        .as_ref()
        .is_some_and(|it| it.has_attribute(db, "inner"));
    let is_outer = outer_owner.is_some();
    let has_outer = attributes
        .as_ref()
        .is_some_and(|it| it.has_attribute(db, "outer"));
    assert_eq!(
        is_inner, has_inner,
        "{element:?}: is an inner attribute owner: {is_inner}, has `#![inner]`: {has_inner}"
    );
    assert_eq!(
        is_outer, has_outer,
        "{element:?}: is an outer attribute owner: {is_outer}, has `#[outer]`: {has_outer}"
    );

    let matches = match ty {
        AttributeType::None => !is_inner && !is_outer,
        AttributeType::Both => is_inner && is_outer,
        AttributeType::Inner => is_inner && !is_outer,
        AttributeType::Outer => !is_inner && is_outer,
    };
    assert!(
        matches,
        "{element:?}: expected {ty:?}, but is an inner attribute owner: {is_inner}, \
         is an outer attribute owner: {is_outer}"
    );

    let is_owner =
        |owner: Option<AnyRsDocAndAttributeOwner>| owner.is_some_and(|it| it.psi() == *element);
    if let Some(owner) = outer_owner {
        assert!(
            owner
                .outer_attr_list(db)
                .iter()
                .all(|attr| is_owner(attr.owner(db))),
            "{element:?}: an outer attribute has another owner"
        );
    }
    if let Some(owner) = inner_owner {
        assert!(
            owner
                .inner_attr_list(db)
                .iter()
                .all(|attr| is_owner(attr.owner(db))),
            "{element:?}: an inner attribute has another owner"
        );
    }
}

/// `findElementInEditor<T>()`, which also checks the marker has no data.
fn element_in_editor<T: AstNode>(fixture: &TestFixture) -> PsiNode<RsNode> {
    assert!(
        fixture.find_marker("^").data.is_empty(),
        "Did not expect marker data"
    );
    find_element_in_editor::<T>(fixture).psi()
}

fn do_test(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = ctx.call.string(0)?;
    let ty = ctx
        .call
        .positional()
        .get(1)
        .ok_or_else(|| Unsupported::new("`doTest` without an attribute type"))
        .and_then(|it| AttributeType::from_arg(it))?;
    let find: fn(&TestFixture) -> PsiNode<RsNode> =
        match ctx.call.type_args.first().map(String::as_str) {
            None | Some("RsElement") => element_in_editor::<RsNode>,
            Some("RsStmt") => element_in_editor::<RsStmt>,
            Some("RsForeignModItem") => element_in_editor::<RsForeignModItem>,
            Some(other) => {
                return Err(Unsupported::new(format!("unknown PSI class `{other}`")));
            }
        };
    ctx.base().run(|fixture| {
        fixture.inline_file(code, "main.rs");
        let element = find(fixture);
        check_element(fixture.db(), &element, ty);
    });
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register(CLASS, "doTest", do_test);
    runner.register(CLASS, "doTest2", do_test);
}
