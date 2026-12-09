//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsTraitAlias.kt

use rover_base::icons::RsIcon;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsTraitAlias;
use rover_syntax::red::SyntaxToken;

use crate::psi::element::PsiNode;

pub trait RsTraitAliasExt {
    /// The `default` keyword.
    fn default(&self, db: &RoverDb) -> Option<SyntaxToken>;

    fn icon(&self, db: &RoverDb, flags: u32) -> RsIcon;
}

impl RsTraitAliasExt for PsiNode<RsTraitAlias> {
    fn default(&self, db: &RoverDb) -> Option<SyntaxToken> {
        todo!()
    }

    fn icon(&self, db: &RoverDb, flags: u32) -> RsIcon {
        todo!()
    }
}
