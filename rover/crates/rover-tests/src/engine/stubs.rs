//! The stub element types seen node by node: `IStubElementType.shouldCreateStub` and
//! `RsFileStub.Type.builder.skipChildProcessingWhenBuildingStubs`, evaluated for any node of a
//! fully parsed tree instead of during the walk of the stub builder.

use rover_core::stubs::stub_builder::BlockMayHaveStubsHeuristic;
use rover_core::stubs::stub_implementations::{StubCreationRule, stub_creation_rule};
use rover_syntax::generated::SyntaxKind::{self, *};
use rover_syntax::red::SyntaxNode;
use rover_syntax::token_set::TokenSet;
use rover_syntax::token_type::{RS_DOC_COMMENTS, RS_ITEMS, RS_MOD_OR_FILE, token_set_of};
use rover_test_harness::hooks::HookResult;

const RS_ITEMS_AND_INNER_ATTR: TokenSet = RS_ITEMS.union(token_set_of(&[MACRO, INNER_ATTR]));

/// `node.elementType.shouldCreateStub(node)`; `false` for elements that are not stub based.
pub(super) fn should_create_stub(node: &SyntaxNode) -> HookResult<bool> {
    Ok(creates_stub(node))
}

/// `RsFileStub.Type.builder.skipChildProcessingWhenBuildingStubs(parent, node)`.
pub(super) fn skip_child_processing_when_building_stubs(
    parent: &SyntaxNode,
    node: &SyntaxNode,
) -> HookResult<bool> {
    let kind = node.kind();
    Ok(kind == MACRO_ARGUMENT.raw()
        || kind == MACRO_BODY.raw()
        || RS_DOC_COMMENTS.contains(kind)
        || kind == BLOCK.raw()
            && parent.kind() == FUNCTION.raw()
            && !BlockMayHaveStubsHeuristic::block_may_have_stubs(node))
}

fn creates_stub(node: &SyntaxNode) -> bool {
    let Some(rule) = SyntaxKind::from_raw(node.kind()).and_then(stub_creation_rule) else {
        return false;
    };
    match rule {
        StubCreationRule::Always => true,
        StubCreationRule::IfParentIsStub => parent_is_stub(node),
        StubCreationRule::MacroCall => {
            let Some(parent) = node.parent() else {
                return false;
            };
            let parent_kind = parent.kind();
            is_file_or_mod(&parent)
                || parent_kind == MEMBERS.raw()
                || [MACRO_EXPR, MACRO_TYPE, BLOCK]
                    .iter()
                    .any(|kind| kind.raw() == parent_kind)
                    && is_stub_parent(&parent)
        }
        StubCreationRule::InnerAttr => node
            .parent()
            .is_some_and(|parent| is_function_body(&parent) || is_stub_parent(&parent)),
        StubCreationRule::Block => {
            if node
                .parent()
                .is_some_and(|parent| parent.kind() == FUNCTION.raw())
            {
                has_child_in(node, RS_ITEMS_AND_INNER_ATTR) || contains_items(node)
            } else {
                parent_is_stub(node) || has_child_in(node, RS_ITEMS)
            }
        }
        StubCreationRule::Stmt => {
            should_create_expr_stub(node)
                || node
                    .children()
                    .any(|child| child.kind() == OUTER_ATTR.raw())
                    && contains_items(node)
        }
        StubCreationRule::Expr => should_create_expr_stub(node),
        StubCreationRule::Never => false,
    }
}

/// `createStubIfParentIsStub`: the parent is the file or creates a stub itself.
fn parent_is_stub(node: &SyntaxNode) -> bool {
    node.parent().is_some_and(|parent| is_stub_parent(&parent))
}

fn is_stub_parent(parent: &SyntaxNode) -> bool {
    parent.parent().is_none() || creates_stub(parent)
}

fn is_file_or_mod(node: &SyntaxNode) -> bool {
    node.parent().is_none() || RS_MOD_OR_FILE.contains(node.kind())
}

fn is_function_body(node: &SyntaxNode) -> bool {
    node.kind() == BLOCK.raw()
        && node
            .parent()
            .is_some_and(|parent| parent.kind() == FUNCTION.raw())
}

fn has_child_in(node: &SyntaxNode, kinds: TokenSet) -> bool {
    node.children().any(|child| kinds.contains(child.kind()))
}

/// `ItemSeekingVisitor.containsItems`.
fn contains_items(node: &SyntaxNode) -> bool {
    node.descendants()
        .any(|it| RS_ITEMS.contains(it.kind()) || it.kind() == MACRO.raw())
}

/// `RsExprStubType.shouldCreateStub`: expressions get stubs only outside of function bodies.
fn should_create_expr_stub(node: &SyntaxNode) -> bool {
    let element = node.ancestors().find(|it| {
        it.parent()
            .is_some_and(|parent| RS_ITEMS.contains(parent.kind()) || parent.parent().is_none())
    });
    element.is_some_and(|element| !is_function_body(&element)) && parent_is_stub(node)
}
