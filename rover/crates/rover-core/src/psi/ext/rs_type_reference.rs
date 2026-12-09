//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsTypeReference.kt

use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsParenType, RsTypeReference};

use crate::psi::element::{PsiElement, PsiNode};

pub trait RsTypeReferenceExt {
    /// The type inside any number of parentheses.
    fn skip_parens(&self, db: &RoverDb) -> PsiNode<RsTypeReference>;

    /// The outermost type reference this one is nested in through paths, tuples and
    /// references.
    fn owner(&self, db: &RoverDb) -> PsiNode<RsTypeReference>;
}

impl RsTypeReferenceExt for PsiNode<RsTypeReference> {
    fn skip_parens(&self, db: &RoverDb) -> PsiNode<RsTypeReference> {
        let mut current = self.clone();
        while let Some(paren) = current.cast::<RsParenType>() {
            match paren.type_reference(db) {
                Some(inner) => current = inner,
                None => break,
            }
        }
        current
    }

    fn owner(&self, db: &RoverDb) -> PsiNode<RsTypeReference> {
        self.ancestors(db)
            .filter(|it| !matches!(it.kind(), SyntaxKind::TYPE_ARGUMENT_LIST | SyntaxKind::PATH))
            .take_while(|it| RsTypeReference::can_cast(it.raw_kind()))
            .last()
            .and_then(|it| it.cast())
            .expect("invariant: a type reference is its own first ancestor")
    }
}
