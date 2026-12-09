//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsUseGroup.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsUseGroup, RsUseSpeck};
use rover_syntax::token_type::RS_COMMENTS;

use crate::psi::element::PsiNode;
use crate::psi::ext::RsUseSpeckExt;

pub trait RsUseGroupExt {
    /// The use speck the group belongs to.
    fn parent_use_speck(&self, db: &RoverDb) -> PsiNode<RsUseSpeck>;

    /// The only speck of a group that can be written without braces: not `{self}` and
    /// without comments.
    fn as_trivial(&self, db: &RoverDb) -> Option<PsiNode<RsUseSpeck>>;
}

impl RsUseGroupExt for PsiNode<RsUseGroup> {
    fn parent_use_speck(&self, db: &RoverDb) -> PsiNode<RsUseSpeck> {
        self.parent(db)
            .and_then(|parent| parent.cast())
            .expect("invariant: a use group is a child of a use speck")
    }

    fn as_trivial(&self, db: &RoverDb) -> Option<PsiNode<RsUseSpeck>> {
        let mut specks = self.use_speck_list(db).into_iter();
        let speck = specks.next().filter(|_| specks.next().is_none())?;
        // Do not collapse {self}
        if speck.alias(db).is_none()
            && !speck.is_identifier(db)
            && speck.path(db).and_then(|path| path.path(db)).is_none()
        {
            return None;
        }
        // Do not change use-groups with comments
        let has_comment = self
            .syntax(db)
            .descendants_with_tokens()
            .any(|it| RS_COMMENTS.contains(it.kind()));
        if has_comment {
            return None;
        }
        Some(speck)
    }
}
