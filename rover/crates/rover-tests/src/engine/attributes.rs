//! Attribute owners: `ProcMacroAttributeTest.findItemWithAttrs` and what the test checks of
//! the found item.

use rover_base::ids::FileId;
use rover_core::psi::element::{FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsAttrProcMacroOwner, AnyRsOuterAttributeOwner, PsiElementExt, RsAttrProcMacroOwner,
    RsDocAndAttributeOwner, RsPossibleMacroCallRsAttrProcMacroOwnerExt,
};
use rover_core::psi::proc_macro_attribute::ProcMacroAttribute;
use rover_core::stubs::stub_builder::BlockMayHaveStubsHeuristic;
use rover_core::stubs::stub_implementations::RsStubPayload;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsMetaItem;
use rover_syntax::red::SyntaxNode;
use rover_test_harness::hooks::{
    AttrProcMacroOwnerInfo, HookError, HookResult, ItemWithAttrs, ProcMacroAttributeKind,
    ProcMacroStubbedText,
};

use super::resolve::rust_root;

pub fn item_with_attrs(db: &RoverDb, file: FileId) -> HookResult<ItemWithAttrs> {
    let root = rust_root(db, file)?;
    let mut owners: Vec<AnyRsOuterAttributeOwner> = root
        .descendants()
        .skip(1)
        .filter_map(|node| {
            AnyRsOuterAttributeOwner::from_psi_node(PsiNode::new(RsNode::from(node)))
        })
        .collect();
    if owners.len() != 1 {
        owners.retain(|it| !it.raw_meta_items(db).is_empty());
    }
    let [item] = owners.as_slice() else {
        return Err(HookError::Failed(
            "The code snippet must contain only one item".to_owned(),
        ));
    };
    let psi = item.psi();
    Ok(ItemWithAttrs {
        kind: format!("{:?}", psi.kind()),
        proc_macro_owner: AnyRsAttrProcMacroOwner::from_psi_node(psi)
            .map(|owner| attr_proc_macro_owner_info(db, &owner)),
    })
}

fn attr_proc_macro_owner_info(
    db: &RoverDb,
    owner: &AnyRsAttrProcMacroOwner,
) -> AttrProcMacroOwnerInfo {
    let attribute = owner.proc_macro_attribute(db).map(|it| match it {
        ProcMacroAttribute::Derive { .. } => ProcMacroAttributeKind::Derive,
        ProcMacroAttribute::Attr { attr, index } => ProcMacroAttributeKind::Attr {
            path: PsiNode::<RsMetaItem>::path(&attr, db)
                .map(|path| path.text(db))
                .unwrap_or_default(),
            index,
        },
    });
    let item = ProcMacroStubbedText {
        stubbed_text: owner.stubbed_text(db),
        start_offset: owner.start_offset(),
        end_of_attrs_offset: owner.end_of_attrs_offset(db),
    };
    let payload = create_stub_payload(&owner.syntax(db));
    let stub = payload
        .as_attr_proc_macro_owner()
        .map(|stub| ProcMacroStubbedText {
            stubbed_text: stub.stubbed_text().map(str::to_owned),
            start_offset: stub.start_offset(),
            end_of_attrs_offset: stub.end_of_attrs_offset(),
        });
    AttrProcMacroOwnerInfo {
        attribute,
        item,
        stub,
    }
}

/// `IStubElementType.createStub` for the node of a stubbed element.
fn create_stub_payload(node: &SyntaxNode) -> RsStubPayload {
    let body_may_have_stubs = SyntaxKind::from_raw(node.kind()) != Some(SyntaxKind::FUNCTION)
        || node
            .children()
            .find(|child| SyntaxKind::from_raw(child.kind()) == Some(SyntaxKind::BLOCK))
            .is_none_or(|block| BlockMayHaveStubsHeuristic::block_may_have_stubs(&block));
    RsStubPayload::create(node, body_may_have_stubs)
}
