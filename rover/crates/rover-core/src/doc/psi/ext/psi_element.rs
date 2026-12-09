//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/doc/psi/ext/PsiElement.kt

use rover_db::RoverDb;
use rover_syntax::token_type::RS_DOC_COMMENTS;

use crate::doc::psi::RsDocComment;
use crate::psi::element::{PsiElement, PsiNode};

pub trait PsiElementExt: PsiElement {
    fn containing_doc(&self, db: &RoverDb) -> Option<PsiNode<RsDocComment>> {
        self.ancestor_or_self(db)
    }

    fn is_in_doc_comment(&self, db: &RoverDb) -> bool {
        self.containing_doc(db)
            .is_some_and(|doc| RS_DOC_COMMENTS.contains(doc.raw_kind()))
    }
}

impl<T: PsiElement + ?Sized> PsiElementExt for T {}
