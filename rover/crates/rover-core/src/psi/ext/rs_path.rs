//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsPath.kt

use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsPath;
use rover_syntax::red::SyntaxToken;
use rover_syntax::token_set::TokenSet;
use smol_str::SmolStr;

use crate::psi::element::{PsiNode, RsNode};
use crate::psi::ext::{RsPathReferenceElement, RsReferenceElement, RsReferenceElementBase};
use crate::resolve::ref_::RsPathReference;
use crate::resolve::scope_entry::Namespaces;
use crate::stubs::common::RsPathPsiOrStub;
pub use crate::stubs::stub_implementations::PathKind;

/// The tokens a path segment can be named by.
const RS_PATH_KINDS: TokenSet = TokenSet::new(&[
    SyntaxKind::IDENTIFIER.raw(),
    SyntaxKind::SELF.raw(),
    SyntaxKind::SUPER.raw(),
    SyntaxKind::CSELF.raw(),
    SyntaxKind::CRATE.raw(),
]);

impl RsReferenceElementBase for PsiNode<RsPath> {
    /// The identifier, `self`, `super`, `Self` or `crate` token of the last segment.
    fn reference_name_element(&self, db: &RoverDb) -> Option<SyntaxToken> {
        todo!()
    }

    fn reference_name(&self, db: &RoverDb) -> Option<SmolStr> {
        todo!()
    }
}

impl RsReferenceElement for PsiNode<RsPath> {
    type Reference = dyn RsPathReference;

    /// The reference of the path, depending on where the path is: a macro path, a derived
    /// trait, an attribute procedural macro or a regular path. `None` for paths without a name
    /// and paths in the meta items of builtin attributes.
    fn reference(&self, db: &RoverDb) -> Option<Box<dyn RsPathReference>> {
        todo!()
    }
}

impl RsPathReferenceElement for PsiNode<RsPath> {}

/// Whether a path resolves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PathResolveStatus {
    Resolved,
    Unresolved,
    NoReference,
}

pub trait RsPathExt {
    /// Whether the last segment is `Self`.
    fn has_cself(&self, db: &RoverDb) -> bool {
        self.path_kind(db) == PathKind::CSelf
    }

    /// The innermost qualifier of the path, the path itself if it is not qualified.
    fn base_path(&self, db: &RoverDb) -> PsiNode<RsPath>;

    /// The outermost path this path is a qualifier of.
    fn root_path(&self, db: &RoverDb) -> PsiNode<RsPath>;

    /// The range of the name and the generic arguments of the last segment.
    fn text_range_of_last_segment(&self, db: &RoverDb) -> Option<TextRange>;

    /// The qualifier of the path, including the prefix of an enclosing use group.
    fn qualifier(&self, db: &RoverDb) -> Option<PsiNode<RsPath>>;

    /// Whether the path is inside an intra-doc link.
    fn is_inside_doc_link(&self, db: &RoverDb) -> bool;

    /// The namespaces the path can refer to, given its `parent`.
    fn allowed_namespaces(
        &self,
        db: &RoverDb,
        is_completion: bool,
        parent: Option<&PsiNode<RsNode>>,
    ) -> Namespaces;

    fn resolve_status(&self, db: &RoverDb) -> PathResolveStatus;

    /// Whether the path starts with `::` or has `::` before its last segment.
    fn has_colon_colon(&self, db: &RoverDb) -> bool;

    /// The kind of the last segment, IntelliJ-Rust's `RsPath.kind`.
    fn path_kind(&self, db: &RoverDb) -> PathKind;
}

impl RsPathExt for PsiNode<RsPath> {
    fn base_path(&self, db: &RoverDb) -> PsiNode<RsPath> {
        let mut path = self.clone();
        while let Some(qualifier) = path.path(db) {
            path = qualifier;
        }
        path
    }

    fn root_path(&self, db: &RoverDb) -> PsiNode<RsPath> {
        todo!()
    }

    fn text_range_of_last_segment(&self, db: &RoverDb) -> Option<TextRange> {
        todo!()
    }

    fn qualifier(&self, db: &RoverDb) -> Option<PsiNode<RsPath>> {
        todo!()
    }

    fn is_inside_doc_link(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn allowed_namespaces(
        &self,
        db: &RoverDb,
        is_completion: bool,
        parent: Option<&PsiNode<RsNode>>,
    ) -> Namespaces {
        todo!()
    }

    fn resolve_status(&self, db: &RoverDb) -> PathResolveStatus {
        todo!()
    }

    fn has_colon_colon(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn path_kind(&self, db: &RoverDb) -> PathKind {
        todo!()
    }
}

impl RsPathPsiOrStub for PsiNode<RsPath> {
    fn path(&self, db: &RoverDb) -> Option<PsiNode<RsPath>> {
        PsiNode::<RsPath>::path(self, db)
    }

    fn reference_name(&self, db: &RoverDb) -> Option<SmolStr> {
        RsReferenceElementBase::reference_name(self, db)
    }

    fn has_colon_colon(&self, db: &RoverDb) -> bool {
        RsPathExt::has_colon_colon(self, db)
    }

    fn kind(&self, db: &RoverDb) -> PathKind {
        self.path_kind(db)
    }
}
