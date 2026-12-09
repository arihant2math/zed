//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsStructItem.kt

use rover_base::icons::{RsIcon, RsIcons};
use rover_db::RoverDb;
use rover_syntax::ast_traits::support;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsStructItem;
use rover_syntax::red::SyntaxToken;

use crate::psi::element::PsiNode;
use crate::psi::ext::{PsiElementPsiNodeExt, RsVisibilityRsVisibilityOwnerExt};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RsStructKind {
    Struct,
    Union,
}

pub trait RsStructItemExt {
    /// The `union` keyword.
    fn union(&self, db: &RoverDb) -> Option<SyntaxToken>;

    /// Whether the item is a struct or a union, IntelliJ-Rust's `RsStructItem.kind`.
    fn struct_kind(&self, db: &RoverDb) -> RsStructKind;

    fn is_tuple_struct(&self, db: &RoverDb) -> bool;

    fn icon(&self, db: &RoverDb, flags: u32) -> RsIcon;
}

impl RsStructItemExt for PsiNode<RsStructItem> {
    fn union(&self, db: &RoverDb) -> Option<SyntaxToken> {
        support::token(&self.syntax(db), SyntaxKind::UNION.raw())
    }

    fn struct_kind(&self, db: &RoverDb) -> RsStructKind {
        let has_union = match self.green_stub(db) {
            Some(stub) => stub.is_union(),
            None => self.union(db).is_some(),
        };
        if has_union {
            RsStructKind::Union
        } else {
            RsStructKind::Struct
        }
    }

    fn is_tuple_struct(&self, db: &RoverDb) -> bool {
        self.tuple_fields(db).is_some()
    }

    fn icon(&self, db: &RoverDb, flags: u32) -> RsIcon {
        let base_icon = match self.struct_kind(db) {
            RsStructKind::Struct => RsIcons::STRUCT,
            RsStructKind::Union => RsIcons::UNION,
        };
        self.icon_with_visibility(db, flags, base_icon)
    }
}
