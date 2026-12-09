//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/doc/psi/RsDocComment.kt

use rover_db::RoverDb;
use rover_db::cache::{CacheKey, CacheNs, Deps};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::red::SyntaxNode;
use rover_syntax::token_type::RS_DOC_COMMENTS;
use rustc_hash::FxHashMap;

use crate::doc::psi::psi::{
    RsDocCodeFence, RsDocElement, RsDocLinkDefinition, RsDocLinkDefinitionExt,
};
use crate::psi::element::{AnyRsElement, PsiElement, PsiNode};
use crate::psi::ext::AnyRsDocAndAttributeOwner;

const LINK_REFERENCE_MAP: CacheNs = CacheNs::new("RS_DOC_LINK_REFERENCE_MAP");

/// Psi element for [Rust documentation comments](https://doc.rust-lang.org/reference/comments.html#doc-comments)
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsDocComment(SyntaxNode);

impl AstNode for RsDocComment {
    fn can_cast(kind: RawSyntaxKind) -> bool {
        RS_DOC_COMMENTS.contains(kind)
    }

    fn cast(syntax: SyntaxNode) -> Option<RsDocComment> {
        RsDocComment::can_cast(syntax.kind()).then(|| RsDocComment(syntax))
    }

    fn syntax(&self) -> &SyntaxNode {
        &self.0
    }
}

pub trait RsDocCommentExt {
    /// The `RsDocAndAttributeOwner` the comment documents.
    fn owner(&self, db: &RoverDb) -> Option<AnyRsElement>;

    fn code_fences(&self, db: &RoverDb) -> Vec<PsiNode<RsDocCodeFence>>;

    fn link_definitions(&self, db: &RoverDb) -> Vec<PsiNode<RsDocLinkDefinition>>;

    /// The link definitions by their link label.
    fn link_reference_map(&self, db: &RoverDb) -> FxHashMap<String, PsiNode<RsDocLinkDefinition>>;
}

impl RsDocCommentExt for PsiNode<RsDocComment> {
    fn owner(&self, db: &RoverDb) -> Option<AnyRsElement> {
        self.ancestor_strict::<AnyRsDocAndAttributeOwner>(db)
            .map(AnyRsElement::from)
    }

    fn code_fences(&self, db: &RoverDb) -> Vec<PsiNode<RsDocCodeFence>> {
        self.children_of_type(db)
    }

    fn link_definitions(&self, db: &RoverDb) -> Vec<PsiNode<RsDocLinkDefinition>> {
        self.children_of_type(db)
    }

    fn link_reference_map(&self, db: &RoverDb) -> FxHashMap<String, PsiNode<RsDocLinkDefinition>> {
        let key = CacheKey::new(LINK_REFERENCE_MAP, self.node_key());
        let deps = Deps::NONE.with_tree(self.tree_id());
        db.cached(key, deps, || {
            self.link_definitions(db)
                .into_iter()
                .map(|definition| (definition.link_label(db).markdown_value(db), definition))
                .collect()
        })
    }
}
