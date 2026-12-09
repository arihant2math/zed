//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsNamedFieldDecl.kt

use rover_base::icons::RsIcon;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsNamedFieldDecl;

use crate::psi::element::PsiNode;

pub trait RsNamedFieldDeclExt {
    /// The field icon, with the visibility of the field unless it is a field of an enum
    /// variant.
    fn icon(&self, db: &RoverDb, flags: u32) -> RsIcon;
}

impl RsNamedFieldDeclExt for PsiNode<RsNamedFieldDecl> {
    fn icon(&self, db: &RoverDb, flags: u32) -> RsIcon {
        todo!()
    }
}
