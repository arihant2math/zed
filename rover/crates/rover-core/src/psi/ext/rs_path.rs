//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsPath.kt

use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_syntax::ast_traits::{AstNode, support};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsMacroCall, RsMetaItem, RsPatStruct, RsPatTupleStruct, RsPath, RsPathExpr, RsStructLiteral,
    RsTraitRef, RsTypeArgumentList, RsTypeReference, RsUseSpeck,
};
use rover_syntax::literal::unescape_identifier;
use rover_syntax::red::SyntaxToken;
use rover_syntax::token_set::TokenSet;
use smol_str::SmolStr;

use crate::doc::psi::RsDocPathLinkParent;
use crate::psi::element::{FromPsiNode, PsiElement, PsiNode, RsNode};
use crate::psi::ext::{
    PsiElementExt, PsiElementPsiNodeExt, RsPathReferenceElement, RsReferenceElement,
    RsReferenceElementBase, RsUseSpeckExt,
};
use crate::psi::rs_code_fragment::RsCodeFragment;
use crate::psi::rs_code_fragment_factory::PATH_CODE_FRAGMENT_NAMESPACES;
use crate::psi::rs_proc_macro_psi_util::{RsProcMacroPsiUtil, is_derived_trait_meta_item};
use crate::resolve::ref_::{
    RsAttributeProcMacroReferenceImpl, RsDeriveTraitReferenceImpl, RsMacroPathReferenceImpl,
    RsPathReference, RsPathReferenceImpl, RsReference,
};
use crate::resolve::scope_entry::Namespaces;
use crate::stubs::common::RsPathPsiOrStub;
pub use crate::stubs::stub_implementations::PathKind;
use crate::types::ty::TyPrimitive;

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
        support::token_in(&self.syntax(db), RS_PATH_KINDS)
    }

    fn reference_name(&self, db: &RoverDb) -> Option<SmolStr> {
        if let Some(stub) = self.green_stub(db) {
            return stub.reference_name.clone();
        }
        let name_element = self.reference_name_element(db)?;
        Some(SmolStr::new(unescape_identifier(name_element.text())))
    }
}

impl RsReferenceElement for PsiNode<RsPath> {
    type Reference = dyn RsPathReference;

    /// The reference of the path, depending on where the path is: a macro path, a derived
    /// trait, an attribute procedural macro or a regular path. `None` for paths without a name
    /// and paths in the meta items of builtin attributes.
    fn reference(&self, db: &RoverDb) -> Option<Box<dyn RsPathReference>> {
        RsReferenceElementBase::reference_name(self, db)?;
        let parent = self.parent(db);
        let Some(parent) = parent else {
            return Some(Box::new(RsPathReferenceImpl::new(self.clone())));
        };
        match parent.kind() {
            SyntaxKind::MACRO_CALL => Some(Box::new(RsMacroPathReferenceImpl::new(self.clone()))),
            SyntaxKind::META_ITEM => {
                let meta = parent.cast::<RsMetaItem>()?;
                if is_derived_trait_meta_item(db, &meta) {
                    Some(Box::new(RsDeriveTraitReferenceImpl::new(self.clone())))
                } else if RsProcMacroPsiUtil::can_be_proc_macro_call(db, &meta) {
                    Some(Box::new(RsAttributeProcMacroReferenceImpl::new(
                        self.clone(),
                    )))
                } else {
                    None
                }
            }
            SyntaxKind::PATH => {
                let root_path_parent = parent.cast::<RsPath>()?.root_path(db).parent(db);
                let accepted = match root_path_parent {
                    Some(root_path_parent) if root_path_parent.kind() == SyntaxKind::META_ITEM => {
                        root_path_parent.cast::<RsMetaItem>().is_some_and(|meta| {
                            RsProcMacroPsiUtil::can_be_proc_macro_call(db, &meta)
                        })
                    }
                    _ => true,
                };
                accepted.then(|| {
                    Box::new(RsPathReferenceImpl::new(self.clone())) as Box<dyn RsPathReference>
                })
            }
            _ => Some(Box::new(RsPathReferenceImpl::new(self.clone()))),
        }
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
        let mut path = self.clone();
        while let Some(parent) = path.parent(db).and_then(|parent| parent.cast::<RsPath>()) {
            path = parent;
        }
        path
    }

    fn text_range_of_last_segment(&self, db: &RoverDb) -> Option<TextRange> {
        let name_element = self.reference_name_element(db)?;
        let start = name_element.text_range().start();
        let end = match self.type_argument_list(db) {
            Some(type_arguments) => type_arguments.text_range().end(),
            None => name_element.text_range().end(),
        };
        Some(TextRange::new(start, end))
    }

    fn qualifier(&self, db: &RoverDb) -> Option<PsiNode<RsPath>> {
        if let Some(path) = self.path(db) {
            return Some(path);
        }
        let mut context = self.context(db);
        while let Some(path) = context.as_ref().and_then(|ctx| ctx.cast::<RsPath>()) {
            context = path.context(db);
        }
        context?.cast::<RsUseSpeck>()?.qualifier(db)
    }

    fn is_inside_doc_link(&self, db: &RoverDb) -> bool {
        let Some(parent) = self.root_path(db).parent(db) else {
            return false;
        };
        if RsDocPathLinkParent::can_cast(parent.raw_kind()) {
            return true;
        }
        if RsTypeReference::can_cast(parent.raw_kind()) {
            return parent
                .ancestor_strict::<PsiNode<RsPath>>(db)
                .is_some_and(|path| path.is_inside_doc_link(db));
        }
        false
    }

    fn allowed_namespaces(
        &self,
        db: &RoverDb,
        is_completion: bool,
        parent: Option<&PsiNode<RsNode>>,
    ) -> Namespaces {
        let Some(parent) = parent else {
            return Namespaces::TYPES_N_VALUES;
        };
        let kind = parent.raw_kind();
        if RsTypeReference::can_cast(kind) {
            let in_type_arguments = parent
                .stub_parent(db)
                .is_some_and(|it| RsTypeArgumentList::can_cast(it.raw_kind()));
            // `type A = Foo<T>`: `T` can be either a type or a const argument
            return if in_type_arguments
                && self.type_argument_list(db).is_none()
                && self.value_parameter_list(db).is_none()
            {
                Namespaces::TYPES_N_VALUES
            } else {
                Namespaces::TYPES
            };
        }
        if RsPath::can_cast(kind)
            || RsTraitRef::can_cast(kind)
            || RsStructLiteral::can_cast(kind)
            || RsPatStruct::can_cast(kind)
        {
            Namespaces::TYPES
        } else if let Some(use_speck) = parent.cast::<RsUseSpeck>() {
            // `use foo::bar::{self, baz};` and `use foo::bar::*;`
            if use_speck.use_group(db).is_some() || use_speck.is_star_import(db) {
                Namespaces::TYPES
            } else {
                Namespaces::TYPES_N_VALUES_N_MACROS
            }
        } else if RsPathExpr::can_cast(kind) {
            // unqualified macros are special-cased in `RsCommonCompletionProvider::process_path_variants`
            match (is_completion, self.qualifier(db).is_some()) {
                (true, true) => Namespaces::TYPES_N_VALUES_N_MACROS,
                (true, false) => Namespaces::TYPES_N_VALUES,
                (false, _) => Namespaces::VALUES,
            }
        } else if RsPatTupleStruct::can_cast(kind) {
            if is_completion {
                Namespaces::TYPES_N_VALUES
            } else {
                Namespaces::VALUES
            }
        } else if RsMacroCall::can_cast(kind) {
            Namespaces::MACROS
        } else if kind == SyntaxKind::TYPE_PATH_CODE_FRAGMENT_ELEMENT.raw()
            || kind == SyntaxKind::VALUE_PATH_CODE_FRAGMENT_ELEMENT.raw()
        {
            let namespaces = self
                .syntax_node(db)
                .syntax()
                .tree_root()
                .user_data()
                .get(&PATH_CODE_FRAGMENT_NAMESPACES);
            namespaces.map_or(Namespaces::TYPES_N_VALUES, |it| *it)
        } else if RsDocPathLinkParent::can_cast(kind) {
            Namespaces::TYPES_N_VALUES_N_MACROS
        } else {
            Namespaces::TYPES_N_VALUES
        }
    }

    fn resolve_status(&self, db: &RoverDb) -> PathResolveStatus {
        let Some(reference) = self.reference(db) else {
            return PathResolveStatus::NoReference;
        };
        if TyPrimitive::from_path(db, self, true, None).is_none()
            && reference.multi_resolve(db).is_empty()
        {
            PathResolveStatus::Unresolved
        } else {
            PathResolveStatus::Resolved
        }
    }

    fn has_colon_colon(&self, db: &RoverDb) -> bool {
        match self.green_stub(db) {
            Some(stub) => stub.has_colon_colon,
            None => self.syntax_node(db).coloncolon().is_some(),
        }
    }

    fn path_kind(&self, db: &RoverDb) -> PathKind {
        if let Some(stub) = self.green_stub(db) {
            return stub.kind;
        }
        match self.reference_name_element(db).map(|token| token.kind()) {
            Some(kind) if kind == SyntaxKind::IDENTIFIER.raw() => PathKind::Identifier,
            Some(kind) if kind == SyntaxKind::SELF.raw() => PathKind::Self_,
            Some(kind) if kind == SyntaxKind::SUPER.raw() => PathKind::Super,
            Some(kind) if kind == SyntaxKind::CSELF.raw() => PathKind::CSelf,
            Some(kind) if kind == SyntaxKind::CRATE.raw() => PathKind::Crate,
            _ => PathKind::Malformed,
        }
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
