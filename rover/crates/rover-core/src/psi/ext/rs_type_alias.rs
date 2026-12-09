//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsTypeAlias.kt

use rover_base::icons::{RsIcon, RsIcons};
use rover_db::RoverDb;
use rover_syntax::ast_traits::support;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsTypeAlias;
use rover_syntax::red::SyntaxToken;

use crate::psi::element::PsiNode;
use crate::psi::ext::{
    RsAbstractable, RsAbstractableExt, RsAbstractableOwner, RsVisibilityRsVisibilityOwnerExt,
};

impl RsAbstractable for PsiNode<RsTypeAlias> {
    /// A type alias without a type is abstract.
    fn is_abstract(&self, db: &RoverDb) -> bool {
        self.type_reference(db).is_none()
    }

    fn icon(&self, db: &RoverDb, flags: u32, allow_name_resolution: bool) -> RsIcon {
        let owner = if allow_name_resolution {
            self.owner(db)
        } else {
            self.owner_by_syntax_only(db)
        };
        let base_icon = match &owner {
            RsAbstractableOwner::Free | RsAbstractableOwner::Foreign => RsIcons::TYPE_ALIAS,
            RsAbstractableOwner::Trait(_) => {
                if self.is_abstract(db) {
                    RsIcons::ABSTRACT_ASSOC_TYPE_ALIAS
                } else {
                    RsIcons::ASSOC_TYPE_ALIAS
                }
            }
            RsAbstractableOwner::Impl { .. } => RsIcons::ASSOC_TYPE_ALIAS,
        };
        if owner.is_impl_or_trait() && !owner.is_inherent_impl() {
            base_icon
        } else {
            self.icon_with_visibility(db, flags, base_icon)
        }
    }
}

pub trait RsTypeAliasExt {
    /// The `default` keyword.
    fn default(&self, db: &RoverDb) -> Option<SyntaxToken>;
}

impl RsTypeAliasExt for PsiNode<RsTypeAlias> {
    fn default(&self, db: &RoverDb) -> Option<SyntaxToken> {
        support::token(&self.syntax(db), SyntaxKind::DEFAULT.raw())
    }
}
