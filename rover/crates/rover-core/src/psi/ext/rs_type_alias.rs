//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsTypeAlias.kt

use rover_base::icons::RsIcon;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsTypeAlias;
use rover_syntax::red::SyntaxToken;

use crate::psi::element::PsiNode;
use crate::psi::ext::RsAbstractable;

impl RsAbstractable for PsiNode<RsTypeAlias> {
    /// A type alias without a type is abstract.
    fn is_abstract(&self, db: &RoverDb) -> bool {
        self.type_reference(db).is_none()
    }

    fn icon(&self, db: &RoverDb, flags: u32, allow_name_resolution: bool) -> RsIcon {
        todo!()
    }
}

pub trait RsTypeAliasExt {
    /// The `default` keyword.
    fn default(&self, db: &RoverDb) -> Option<SyntaxToken>;
}

impl RsTypeAliasExt for PsiNode<RsTypeAlias> {
    fn default(&self, db: &RoverDb) -> Option<SyntaxToken> {
        todo!()
    }
}
