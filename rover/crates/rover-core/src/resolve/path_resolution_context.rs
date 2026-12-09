//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/PathResolutionContext.kt

use std::cell::OnceCell;

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsAssocTypeBinding, RsPath, RsTypeQual};

use rover_cargo::project::workspace::Edition;
use rover_syntax::generated::SyntaxKind;

use crate::macros::decl::MACRO_DOLLAR_CRATE_IDENTIFIER;
use crate::psi::completion_utils::original_or_self;
use crate::psi::element::{AnyRsElement, AnyRsMod, PsiNode, RsElement, RsNode};
use crate::psi::ext::{
    PsiElementExt, RsElementExt, RsElementPsiElementExt, RsPathExt, RsReferenceElementBase,
};
use crate::resolve::impl_lookup::ImplLookup;
use crate::resolve::scope_entry::Namespaces;
use crate::resolve2::{RsModInfo, get_mod_info};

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
        self.lazy_containing_mod.get_or_init(|| {
            self.context
                .containing_mod(self.db)
                .expect("invariant: every element is contained in a module")
        })
    }

    pub fn containing_mod_info(&self) -> Option<&RsModInfo> {
        self.lazy_containing_mod_info
            .get_or_init(|| get_mod_info(self.db, &self.containing_mod().clone().into()))
            .as_ref()
    }

    pub fn impl_lookup(&self) -> &ImplLookup<'db> {
        self.impl_lookup
            .get_or_init(|| ImplLookup::relative_to(self.db, &self.context))
    }

    pub fn is_at_least_edition2018(&self) -> bool {
        let edition = self
            .crate_root
            .as_ref()
            .and_then(|root| root.edition(self.db))
            .unwrap_or_default();
        edition >= Edition::Edition2018
    }

    /// The mod info of the containing module, which is known to be `known_containing_mod`;
    /// saves the computation of the containing module.
    pub fn get_containing_mod_info(&self, known_containing_mod: &AnyRsMod) -> Option<&RsModInfo> {
        if let Some(info) = self.lazy_containing_mod_info.get() {
            return info.as_ref();
        }
        let known_containing_mod = original_or_self(self.db, known_containing_mod);
        if let Some(containing_mod) = self.lazy_containing_mod.get() {
            debug_assert!(*containing_mod == known_containing_mod);
        }
        let mod_info = get_mod_info(self.db, &known_containing_mod.clone().into());
        let _ = self.lazy_containing_mod.set(known_containing_mod);
        self.lazy_containing_mod_info
            .get_or_init(|| mod_info)
            .as_ref()
    }

    /// Classifies a non-macro path.
    pub fn classify_path(&self, path: &PsiNode<RsPath>) -> RsPathResolveKind {
        let db = self.db;
        let parent = path.stub_parent(db);
        if let Some(parent) = &parent {
            match parent.kind() {
                SyntaxKind::MACRO_CALL => {
                    tracing::error!(
                        "Tried to use `process_path_resolve_variants` for macro path. See `RsMacroPathReferenceImpl`"
                    );
                }
                SyntaxKind::ASSOC_TYPE_BINDING => {
                    if let Some(parent) = parent.cast::<RsAssocTypeBinding>() {
                        return RsPathResolveKind::AssocTypeBindingPath { parent };
                    }
                }
                _ => {}
            }
        }

        let qualifier = path.qualifier(db);
        let type_qual = path.type_qual(db);
        let ns = path.allowed_namespaces(db, self.is_completion, parent.as_ref());

        match (qualifier, type_qual) {
            // foo::bar
            (Some(qualifier), _) => RsPathResolveKind::QualifiedPath {
                path: path.clone(),
                ns,
                qualifier,
                parent,
            },
            // `<T as Trait>::Item` or `<T>::Item`
            (None, Some(type_qual)) => {
                RsPathResolveKind::ExplicitTypeQualifiedPath { ns, type_qual }
            }
            (None, None) => self.classify_unqualified_path(path, ns),
        }
    }

    fn classify_unqualified_path(
        &self,
        path: &PsiNode<RsPath>,
        ns: Namespaces,
    ) -> RsPathResolveKind {
        let db = self.db;
        // Path starts with `::`
        let has_colon_colon = path.has_colon_colon(db);
        if !has_colon_colon {
            // hacks around $crate macro metavar. See `expand_dollar_crate_var` function docs
            let reference_name = path.reference_name(db);
            if reference_name.as_deref() == Some(MACRO_DOLLAR_CRATE_IDENTIFIER) {
                return RsPathResolveKind::MacroDollarCrateIdentifier { path: path.clone() };
            }
        }

        let is_at_least_edition2018 = self.is_at_least_edition2018();

        // In 2015 edition a path is crate-relative (global) if it's inside use item,
        // inside "visibility restriction" or if it starts with `::`
        // ```rust, edition2015
        // use foo::bar; // `foo` is crate-relative
        // let a = ::foo::bar; // `foo` is also crate-relative
        // pub(in foo::bar) fn baz() {}
        //       //^ crate-relative path too
        // ```
        // Starting 2018 edition a path is crate-relative if it starts with `crate::` (handled above)
        // or if it's inside "visibility restriction". `::`-qualified path since 2018 edition means that
        // such path is a name of some dependency crate (that should be resolved without `extern crate`)
        let root_parent_kind = path.root_path(db).parent(db).map(|parent| parent.kind());
        let is_crate_relative = (!is_at_least_edition2018
            && (has_colon_colon || root_parent_kind == Some(SyntaxKind::USE_SPECK)))
            || root_parent_kind == Some(SyntaxKind::VIS_RESTRICTION);
        // see https://doc.rust-lang.org/edition-guide/rust-2018/module-system/path-clarity.html#the-crate-keyword-refers-to-the-current-crate
        let is_extern_crate = is_at_least_edition2018 && has_colon_colon;
        if is_crate_relative {
            RsPathResolveKind::CrateRelativePath {
                path: path.clone(),
                ns,
                has_colon_colon,
            }
        } else if is_extern_crate {
            RsPathResolveKind::ExternCratePath
        } else {
            RsPathResolveKind::UnqualifiedPath { ns }
        }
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
