//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsTupleFieldDecl.kt

use rover_base::icons::RsIcon;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsTupleFieldDecl;
use smol_str::SmolStr;

use crate::psi::element::PsiNode;

pub trait RsTupleFieldDeclExt {
    /// The index of the field among the positional fields of its owner.
    fn position(&self, db: &RoverDb) -> Option<usize>;

    /// The position of the field as a name.
    fn name(&self, db: &RoverDb) -> Option<SmolStr> {
        self.position(db)
            .map(|position| SmolStr::new(position.to_string()))
    }

    /// The field icon, with the visibility of the field unless it is a field of an enum
    /// variant.
    fn icon(&self, db: &RoverDb, flags: u32) -> RsIcon;
}

impl RsTupleFieldDeclExt for PsiNode<RsTupleFieldDecl> {
    fn position(&self, db: &RoverDb) -> Option<usize> {
        todo!()
    }

    fn icon(&self, db: &RoverDb, flags: u32) -> RsIcon {
        todo!()
    }
}
