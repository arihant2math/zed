//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsMembers.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsConstant, RsFunction, RsMembers, RsTypeAlias};

use crate::psi::element::{PsiNode, RsNode};
use crate::psi::ext::AnyRsAbstractable;

pub trait RsMembersExt {
    /// All members, including those produced by macros.
    fn expanded_members(&self, db: &RoverDb) -> Vec<AnyRsAbstractable>;
}

impl RsMembersExt for PsiNode<RsMembers> {
    fn expanded_members(&self, db: &RoverDb) -> Vec<AnyRsAbstractable> {
        todo!()
    }
}

/// The children of a stubbed element in reverse order, taken from the stub when available.
fn reversed_children(db: &RoverDb, element: &PsiNode<RsNode>) -> Vec<PsiNode<RsNode>> {
    todo!()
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
