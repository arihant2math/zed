//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsEnumItem.kt

use rover_base::icons::RsIcon;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsEnumItem, RsEnumVariant};

use crate::psi::element::PsiNode;
use crate::stubs::stub_implementations::RsStubNode;
use crate::types::ty::TyInteger;

pub trait RsEnumItemExt {
    /// Whether the enum is `Option` or `Result` of the standard library.
    fn is_std_option_or_result(&self, db: &RoverDb) -> bool;

    fn variants(&self, db: &RoverDb) -> Vec<PsiNode<RsEnumVariant>>;

    /// The type of the discriminant: the last integer type of the `#[repr]` attributes,
    /// `isize` by default.
    fn repr_type(&self, db: &RoverDb) -> TyInteger;

    fn icon(&self, db: &RoverDb, flags: u32) -> RsIcon;
}

impl RsEnumItemExt for PsiNode<RsEnumItem> {
    fn is_std_option_or_result(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn variants(&self, db: &RoverDb) -> Vec<PsiNode<RsEnumVariant>> {
        self.enum_body(db)
            .map(|body| body.enum_variant_list(db))
            .unwrap_or_default()
    }

    fn repr_type(&self, db: &RoverDb) -> TyInteger {
        todo!()
    }

    fn icon(&self, db: &RoverDb, flags: u32) -> RsIcon {
        todo!()
    }
}

pub trait RsEnumItemRsStubNodeExt<'a> {
    /// The variant stubs of an enum stub.
    fn variants(&self) -> Vec<RsStubNode<'a>>;
}

impl<'a> RsEnumItemRsStubNodeExt<'a> for RsStubNode<'a> {
    fn variants(&self) -> Vec<RsStubNode<'a>> {
        self.enum_body()
            .map(|body| body.children_of_kind(SyntaxKind::ENUM_VARIANT).collect())
            .unwrap_or_default()
    }
}
