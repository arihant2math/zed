//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsTraitAlias.kt

use rover_base::icons::{RsIcon, RsIcons};
use rover_db::RoverDb;
use rover_syntax::ast_traits::support;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsTraitAlias;
use rover_syntax::red::SyntaxToken;

use crate::psi::element::PsiNode;
use crate::psi::ext::RsVisibilityRsVisibilityOwnerExt;

pub trait RsTraitAliasExt {
    /// The `default` keyword.
    fn default(&self, db: &RoverDb) -> Option<SyntaxToken>;

    fn icon(&self, db: &RoverDb, flags: u32) -> RsIcon;
}

impl RsTraitAliasExt for PsiNode<RsTraitAlias> {
    fn default(&self, db: &RoverDb) -> Option<SyntaxToken> {
        support::token(&self.syntax(db), SyntaxKind::DEFAULT.raw())
    }

    fn icon(&self, db: &RoverDb, flags: u32) -> RsIcon {
        self.icon_with_visibility(db, flags, RsIcons::TRAIT)
    }
}
