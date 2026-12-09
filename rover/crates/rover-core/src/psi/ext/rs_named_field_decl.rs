//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsNamedFieldDecl.kt

use rover_base::icons::{RsIcon, RsIcons};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsNamedFieldDecl;

use crate::psi::element::PsiNode;
use crate::psi::ext::{AnyRsFieldsOwner, RsFieldDeclExt, RsVisibilityRsVisibilityOwnerExt};

pub trait RsNamedFieldDeclExt {
    /// The field icon, with the visibility of the field unless it is a field of an enum
    /// variant.
    fn icon(&self, db: &RoverDb, flags: u32) -> RsIcon;
}

impl RsNamedFieldDeclExt for PsiNode<RsNamedFieldDecl> {
    fn icon(&self, db: &RoverDb, flags: u32) -> RsIcon {
        if matches!(self.owner(db), Some(AnyRsFieldsOwner::EnumVariant(_))) {
            RsIcons::FIELD
        } else {
            self.icon_with_visibility(db, flags, RsIcons::FIELD)
        }
    }
}
