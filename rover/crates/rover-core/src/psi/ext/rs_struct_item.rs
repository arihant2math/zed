//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsStructItem.kt

use rover_base::icons::RsIcon;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsStructItem;
use rover_syntax::red::SyntaxToken;

use crate::psi::element::PsiNode;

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
        todo!()
    }

    fn struct_kind(&self, db: &RoverDb) -> RsStructKind {
        todo!()
    }

    fn is_tuple_struct(&self, db: &RoverDb) -> bool {
        self.tuple_fields(db).is_some()
    }

    fn icon(&self, db: &RoverDb, flags: u32) -> RsIcon {
        todo!()
    }
}
