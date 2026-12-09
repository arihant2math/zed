//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsMembers.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsConstant, RsFunction, RsMembers, RsTypeAlias};

use crate::psi::element::{FromPsiNode, PsiElement, PsiNode, RsNode};
use crate::psi::ext::{
    AnyRsAbstractable, AnyRsAttrProcMacroOwner, AnyRsPossibleMacroCall, RsAttrProcMacroOwner,
    RsPossibleMacroCallExt,
};
use crate::psi::proc_macro_attribute::ProcMacroAttribute;

pub trait RsMembersExt {
    /// All members, including those produced by macros.
    fn expanded_members(&self, db: &RoverDb) -> Vec<AnyRsAbstractable>;
}

impl RsMembersExt for PsiNode<RsMembers> {
    fn expanded_members(&self, db: &RoverDb) -> Vec<AnyRsAbstractable> {
        // Iterative DFS for macros
        let mut stack: Vec<AnyRsAttrProcMacroOwner> = reversed_children(db, &self.upcast())
            .into_iter()
            .filter_map(AnyRsAttrProcMacroOwner::from_psi_node)
            .collect();
        let mut members = Vec::new();

        while let Some(member_or_macro_call) = stack.pop() {
            let macro_call = match member_or_macro_call.proc_macro_attribute(db) {
                Some(ProcMacroAttribute::Attr { attr, .. }) => {
                    Some(AnyRsPossibleMacroCall::from(attr))
                }
                Some(ProcMacroAttribute::Derive { .. }) => None,
                None => match member_or_macro_call {
                    AnyRsAttrProcMacroOwner::MacroCall(call) => {
                        Some(AnyRsPossibleMacroCall::from(call))
                    }
                    ref other => {
                        if let Some(member) = AnyRsAbstractable::from_psi_node(other.psi()) {
                            members.push(member);
                        }
                        None
                    }
                },
            };
            let Some(expansion) = macro_call.and_then(|call| call.expansion(db)) else {
                continue;
            };
            for expanded_element in expansion.elements().into_iter().rev() {
                if let Some(owner) = expanded_element.cast::<AnyRsAttrProcMacroOwner>() {
                    stack.push(owner);
                }
            }
        }

        members
    }
}

/// The children of a stubbed element in reverse order, taken from the stub when available.
fn reversed_children(db: &RoverDb, element: &PsiNode<RsNode>) -> Vec<PsiNode<RsNode>> {
    if element.is_stub_based()
        && let Some(stub) = element.stub(db)
    {
        return stub
            .children()
            .rev()
            .filter_map(|child| child.psi())
            .collect();
    }
    let mut children: Vec<_> = element
        .syntax(db)
        .children()
        .map(|child| PsiNode::new(RsNode::from(child)))
        .collect();
    children.reverse();
    children
}

pub trait RsMembersAbstractablesExt {
    fn functions(&self) -> Vec<PsiNode<RsFunction>>;

    fn constants(&self) -> Vec<PsiNode<RsConstant>>;

    fn types(&self) -> Vec<PsiNode<RsTypeAlias>>;
}

impl RsMembersAbstractablesExt for [AnyRsAbstractable] {
    fn functions(&self) -> Vec<PsiNode<RsFunction>> {
        self.iter()
            .filter_map(|it| match it {
                AnyRsAbstractable::Function(it) => Some(it.clone()),
                _ => None,
            })
            .collect()
    }

    fn constants(&self) -> Vec<PsiNode<RsConstant>> {
        self.iter()
            .filter_map(|it| match it {
                AnyRsAbstractable::Constant(it) => Some(it.clone()),
                _ => None,
            })
            .collect()
    }

    fn types(&self) -> Vec<PsiNode<RsTypeAlias>> {
        self.iter()
            .filter_map(|it| match it {
                AnyRsAbstractable::TypeAlias(it) => Some(it.clone()),
                _ => None,
            })
            .collect()
    }
}
