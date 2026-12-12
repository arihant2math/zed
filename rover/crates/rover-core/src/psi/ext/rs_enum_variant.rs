//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsEnumVariant.kt

use rover_base::icons::{RsIcon, RsIcons};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsEnumItem, RsEnumVariant};

use crate::psi::element::PsiNode;
use crate::psi::ext::PsiElementExt;

pub trait RsEnumVariantExt {
    fn parent_enum(&self, db: &RoverDb) -> PsiNode<RsEnumItem>;

    fn icon(&self, db: &RoverDb, flags: u32) -> RsIcon;
}

impl RsEnumVariantExt for PsiNode<RsEnumVariant> {
    fn parent_enum(&self, db: &RoverDb) -> PsiNode<RsEnumItem> {
        self.stub_ancestor_strict(db)
            .expect("invariant: an enum variant is inside an enum")
    }

    fn icon(&self, _db: &RoverDb, _flags: u32) -> RsIcon {
        RsIcons::ENUM_VARIANT
    }
}
