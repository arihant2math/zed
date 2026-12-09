//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/doc/psi/impl/RsDocCommentImpl.kt

use std::fmt;
use std::sync::Arc;

use rover_base::ids::TreeId;
use rover_db::RoverDb;
use rover_db::cache::{CacheKey, CacheNs, Deps};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::red::SyntaxNode;
use rover_syntax::token_type::RS_DOC_COMMENTS;
use rustc_hash::FxHashMap;

use crate::doc::psi::impl_::psi::{RsDocCodeFenceImpl, RsDocElementImpl, RsDocLinkDefinitionImpl};
use crate::psi::element::{PsiElement, PsiNode, RsElement, RsNode};
use crate::psi::ext::AnyRsDocAndAttributeOwner;

const LINK_REFERENCE_MAP_KEY: CacheNs = CacheNs::new("RsDocCommentImpl.linkReferenceMap");

/// A doc comment token (one of `RS_DOC_COMMENTS`) whose contents are parsed as Markdown.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsDocCommentImpl(SyntaxNode);

impl AstNode for RsDocCommentImpl {
    fn can_cast(kind: RawSyntaxKind) -> bool {
        RS_DOC_COMMENTS.contains(kind)
    }

    fn cast(syntax: SyntaxNode) -> Option<RsDocCommentImpl> {
        RsDocCommentImpl::can_cast(syntax.kind()).then_some(RsDocCommentImpl(syntax))
    }

    fn syntax(&self) -> &SyntaxNode {
        &self.0
    }
}

impl PsiElement for RsDocCommentImpl {
    fn psi(&self) -> PsiNode<RsNode> {
        PsiNode::new(RsNode::from(self.0.clone()))
    }
}

impl RsElement for RsDocCommentImpl {}

impl fmt::Display for RsDocCommentImpl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PsiComment({:?})", self.token_type())
    }
}

impl RsDocCommentImpl {
    pub fn token_type(&self) -> SyntaxKind {
        SyntaxKind::from_raw(self.0.kind()).unwrap_or(SyntaxKind::ERROR)
    }

    pub fn tree_id(&self) -> TreeId {
        self.0.tree_id()
    }

    pub fn owner(&self, db: &RoverDb) -> Option<AnyRsDocAndAttributeOwner> {
        self.ancestor_strict(db)
    }

    pub fn code_fences(&self) -> Vec<RsDocCodeFenceImpl> {
        self.0
            .children()
            .filter_map(RsDocCodeFenceImpl::cast)
            .collect()
    }

    pub fn link_definitions(&self) -> Vec<RsDocLinkDefinitionImpl> {
        self.0
            .children()
            .filter_map(RsDocLinkDefinitionImpl::cast)
            .collect()
    }

    /// The link definitions of the comment by their markdown labels, valid until the file
    /// containing the comment changes.
    pub fn link_reference_map(
        &self,
        db: &RoverDb,
    ) -> Arc<FxHashMap<String, RsDocLinkDefinitionImpl>> {
        db.cached(
            CacheKey::new(LINK_REFERENCE_MAP_KEY, self.0.node_key()),
            Deps::NONE,
            || {
                Arc::new(
                    self.link_definitions()
                        .into_iter()
                        .map(|definition| (definition.link_label().markdown_value(), definition))
                        .collect(),
                )
            },
        )
    }
}
