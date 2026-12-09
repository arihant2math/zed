//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/ref/RsMacroPathReferenceImpl.kt

use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsPath;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::psi::element::{AnyRsElement, AnyRsNamedElement, PsiNode};
use crate::psi::ext::RsReferenceElementBase;
use crate::resolve::name_resolution::process_macro_call_path_resolve_variants;
use crate::resolve::processors::pick_first_resolve_variant;
use crate::resolve::ref_::rs_path_reference::RsPathReference;
use crate::resolve::ref_::rs_reference::RsReference;
use crate::resolve::ref_::rs_reference_base::RsReferenceBase;
use crate::resolve::ref_::rs_resolve_cache::{ResolveCacheDependency, RsResolveCache};

/// A reference of the path of a macro call:
///
/// ```text
/// foo!();
/// //^ this path
/// foo::bar!();
///     //^ or this path
/// ```
///
/// Unlike `RsPathReferenceImpl`, it always points to a (declarative or procedural) macro.
/// Macro paths can't have generic arguments and macros can't be multiresolved, so only a single
/// optional element is cached.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsMacroPathReferenceImpl {
    base: RsReferenceBase<RsPath>,
}

impl RsMacroPathReferenceImpl {
    pub fn new(element: PsiNode<RsPath>) -> RsMacroPathReferenceImpl {
        RsMacroPathReferenceImpl {
            base: RsReferenceBase::new(element),
        }
    }

    pub fn element(&self) -> &PsiNode<RsPath> {
        &self.base.element
    }

    /// The macro the path resolves to.
    pub fn resolve_macro(&self, db: &RoverDb) -> Option<AnyRsNamedElement> {
        RsResolveCache::get_instance(db)
            .resolve_with_caching(
                db,
                &self.base.element,
                ResolveCacheDependency::LocalAndRustStructure,
                |path| resolve_macro_call_path(db, path),
            )
            .flatten()
    }

    /// The macro the path resolves to if it is already resolved and cached.
    pub fn resolve_if_cached(&self, db: &RoverDb) -> Option<AnyRsNamedElement> {
        RsResolveCache::get_instance(db)
            .get_cached::<Option<AnyRsNamedElement>>(
                db,
                &self.base.element,
                ResolveCacheDependency::LocalAndRustStructure,
            )
            .flatten()
    }
}

impl RsReference for RsMacroPathReferenceImpl {
    fn element(&self) -> AnyRsElement {
        self.base.element.clone().into()
    }

    fn resolve(&self, db: &RoverDb) -> Option<AnyRsElement> {
        self.resolve_macro(db).map(AnyRsElement::from)
    }

    fn multi_resolve(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        self.resolve(db).into_iter().collect()
    }

    fn range_in_element(&self, db: &RoverDb) -> TextRange {
        self.base.range_in_element(db)
    }

    /// Macro paths reference macro definitions and procedural macro functions.
    fn is_reference_to(&self, db: &RoverDb, element: &AnyRsElement) -> bool {
        matches!(
            element,
            AnyRsElement::Macro(_) | AnyRsElement::Macro2(_) | AnyRsElement::Function(_)
        ) && self.base.is_reference_to(db, self, element)
    }

    fn handle_element_rename(&self, db: &RoverDb, editor: &mut SyntaxEditor, new_name: &str) {
        self.base.handle_element_rename(db, editor, new_name)
    }
}

impl RsPathReference for RsMacroPathReferenceImpl {
    fn path(&self) -> PsiNode<RsPath> {
        self.base.element.clone()
    }
}

/// The resolver of [`RsMacroPathReferenceImpl`]: the first macro named by `path`.
fn resolve_macro_call_path(db: &RoverDb, path: &PsiNode<RsPath>) -> Option<AnyRsNamedElement> {
    pick_first_resolve_variant(db, path.reference_name(db).as_deref(), |processor| {
        process_macro_call_path_resolve_variants(db, path, false, processor)
    })
    .and_then(|element| element.cast::<AnyRsNamedElement>())
}
