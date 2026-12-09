//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/PathResolutionContext.kt

use std::cell::OnceCell;

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsAssocTypeBinding, RsPath, RsTypeQual};

use crate::psi::element::{AnyRsElement, AnyRsMod, PsiNode, RsNode};
use crate::psi::ext::RsElementExt;
use crate::resolve::impl_lookup::ImplLookup;
use crate::resolve::scope_entry::Namespaces;
use crate::resolve2::RsModInfo;

/// The state shared by the resolution of a path: the path element, the resolution mode, and
/// lazily computed facts about the location of the path.
pub struct PathResolutionContext<'db> {
    pub db: &'db RoverDb,
    pub context: AnyRsElement,
    pub is_completion: bool,
    pub process_assoc_items: bool,
    pub crate_root: Option<AnyRsMod>,
    lazy_containing_mod: OnceCell<AnyRsMod>,
    lazy_containing_mod_info: OnceCell<Option<RsModInfo>>,
    impl_lookup: OnceCell<ImplLookup<'db>>,
}

impl<'db> PathResolutionContext<'db> {
    pub fn new(
        db: &'db RoverDb,
        context: AnyRsElement,
        is_completion: bool,
        process_assoc_items: bool,
        given_impl_lookup: Option<ImplLookup<'db>>,
    ) -> PathResolutionContext<'db> {
        let crate_root = context.crate_root(db);
        let impl_lookup = OnceCell::new();
        if let Some(lookup) = given_impl_lookup {
            let _ = impl_lookup.set(lookup);
        }
        PathResolutionContext {
            db,
            context,
            is_completion,
            process_assoc_items,
            crate_root,
            lazy_containing_mod: OnceCell::new(),
            lazy_containing_mod_info: OnceCell::new(),
            impl_lookup,
        }
    }

    /// The module of [`PathResolutionContext::context`] (in the original file during
    /// completion).
    pub fn containing_mod(&self) -> &AnyRsMod {
        todo!()
    }

    pub fn containing_mod_info(&self) -> Option<&RsModInfo> {
        todo!()
    }

    pub fn impl_lookup(&self) -> &ImplLookup<'db> {
        self.impl_lookup
            .get_or_init(|| ImplLookup::relative_to(self.db, &self.context))
    }

    pub fn is_at_least_edition2018(&self) -> bool {
        todo!()
    }

    /// The mod info of the containing module, which is known to be `known_containing_mod`;
    /// saves the computation of the containing module.
    pub fn get_containing_mod_info(&self, known_containing_mod: &AnyRsMod) -> Option<&RsModInfo> {
        todo!()
    }

    /// Classifies a non-macro path.
    pub fn classify_path(&self, path: &PsiNode<RsPath>) -> RsPathResolveKind {
        todo!()
    }

    fn classify_unqualified_path(
        &self,
        path: &PsiNode<RsPath>,
        ns: Namespaces,
    ) -> RsPathResolveKind {
        todo!()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RsPathResolveKind {
    /// A path consisting of a single identifier, e.g. `foo`.
    UnqualifiedPath { ns: Namespaces },
    /// `bar` in `foo::bar` or `use foo::{bar}`.
    QualifiedPath {
        path: PsiNode<RsPath>,
        ns: Namespaces,
        qualifier: PsiNode<RsPath>,
        parent: Option<PsiNode<RsNode>>,
    },
    /// `<Foo>::bar` or `<Foo as Bar>::baz`.
    ExplicitTypeQualifiedPath {
        ns: Namespaces,
        type_qual: PsiNode<RsTypeQual>,
    },
    /// A path starting with the `$crate` identifier of macro expansions, see
    /// [`MACRO_DOLLAR_CRATE_IDENTIFIER`](crate::macros::decl::MACRO_DOLLAR_CRATE_IDENTIFIER).
    MacroDollarCrateIdentifier { path: PsiNode<RsPath> },
    /// A crate-relative path:
    ///
    /// ```rust,ignore
    /// pub (in foo) struct Bar;
    ///       //^ this path is crate-relative
    /// ```
    ///
    /// Also, in 2015 edition a path is crate-relative if it starts with `::` or it is a first
    /// path segment in a `use` item.
    CrateRelativePath {
        path: PsiNode<RsPath>,
        ns: Namespaces,
        has_colon_colon: bool,
    },
    /// A path starting with `::` since 2018 edition.
    ExternCratePath,
    /// `Item` path in `dyn Iterator<Item = u8>`.
    AssocTypeBindingPath { parent: PsiNode<RsAssocTypeBinding> },
}
