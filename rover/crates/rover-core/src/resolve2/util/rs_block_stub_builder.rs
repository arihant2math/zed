//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/util/RsBlockStubBuilder.kt

use rover_db::stubs::{StubTree, StubTreeBuilder};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind::{self, *};
use rover_syntax::generated::nodes::RsBlock;
use rover_syntax::ptr::SyntaxNodePtr;
use rover_syntax::red::SyntaxNode;
use rover_syntax::token_set::TokenSet;
use rover_syntax::token_type::{RS_ITEMS, token_set_of};

use crate::stubs::stub_builder::BlockMayHaveStubsHeuristic;
use crate::stubs::stub_implementations::RsStubPayload;

const RS_ITEMS_AND_MACRO: TokenSet = RS_ITEMS
    .difference(token_set_of(&[IMPL_ITEM]))
    .union(token_set_of(&[MACRO]));

/// Builds the stubs of the items and macros of a block for name resolution. The result is not a
/// real stub tree of the file: only the stubs needed to collect the items of the block are
/// created.
struct RsBlockStubBuilder;

impl RsBlockStubBuilder {
    /// A stub tree whose root is the stub of `root`.
    fn build_stub_tree_for(root: &RsBlock) -> Option<StubTree> {
        let root = root.syntax();
        let mut builder = StubTreeBuilder::new(SyntaxNodePtr::new(root), create_payload(root));
        Self::visit_children(&mut builder, root);
        Some(builder.finish())
    }

    fn visit_children(builder: &mut StubTreeBuilder<RsStubPayload>, node: &SyntaxNode) {
        for child in node.children() {
            if Self::skip_child_processing_when_building_stubs(node, &child) {
                continue;
            }
            builder.start_node(SyntaxNodePtr::new(&child), create_payload(&child));
            Self::visit_children(builder, &child);
            builder.finish_node();
        }
    }

    /// Whether the children of `node` (a child of `parent`) are not visited.
    fn skip_child_processing_when_building_stubs(parent: &SyntaxNode, node: &SyntaxNode) -> bool {
        let (Some(parent_type), Some(node_type)) = (
            SyntaxKind::from_raw(parent.kind()),
            SyntaxKind::from_raw(node.kind()),
        ) else {
            return true;
        };
        !should_create_stub(Some(parent_type), node_type)
    }
}

fn create_payload(node: &SyntaxNode) -> RsStubPayload {
    let body_may_have_stubs = node.kind() != FUNCTION.raw()
        || node
            .children()
            .find(|child| child.kind() == BLOCK.raw())
            .is_none_or(|block| BlockMayHaveStubsHeuristic::block_may_have_stubs(&block));
    RsStubPayload::create(node, body_may_have_stubs)
}

/// Whether a stub is created for a node of `node_type` whose closest ancestor stub is of
/// `parent_type`, `None` meaning the file.
fn should_create_stub(parent_type: Option<SyntaxKind>, node_type: SyntaxKind) -> bool {
    match node_type {
        BLOCK => parent_type.is_none(),
        MACRO_CALL => parent_type.is_some_and(is_block_or_local_mod),
        PATH | USE_GROUP | USE_SPECK | ALIAS | ENUM_BODY | ENUM_VARIANT | VIS | VIS_RESTRICTION
        | OUTER_ATTR | META_ITEM | META_ITEM_ARGS => true,
        _ => {
            parent_type.is_some_and(is_block_or_local_mod)
                && RS_ITEMS_AND_MACRO.contains(node_type.raw())
        }
    }
}

fn is_block_or_local_mod(kind: SyntaxKind) -> bool {
    kind == BLOCK || kind == MOD_ITEM
}

pub trait RsBlockStubBuilderExt {
    /// Builds the stubs of the items, imports and macros of this block, see
    /// [`RsBlockStubBuilder`]. The root of the returned tree is the stub of the block.
    fn build_stub(&self) -> Option<StubTree>;
}

impl RsBlockStubBuilderExt for RsBlock {
    fn build_stub(&self) -> Option<StubTree> {
        RsBlockStubBuilder::build_stub_tree_for(self)
    }
}
