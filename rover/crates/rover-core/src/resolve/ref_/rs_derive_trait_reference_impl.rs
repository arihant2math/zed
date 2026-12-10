//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/ref/RsDeriveTraitReferenceImpl.kt

use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsMetaItem, RsPath, RsTraitItem};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::psi::element::{AnyRsElement, PsiNode};
use crate::psi::ext::{RsReferenceElementBase, RsTraitItemExt};
use crate::psi::rs_proc_macro_psi_util::RsProcMacroPsiUtil;
use crate::resolve::name_resolution::{
    process_derive_trait_resolve_variants, process_proc_macro_resolve_variants,
};
use crate::resolve::processors::collect_resolve_variants;
use crate::resolve::ref_::rs_path_reference::RsPathReference;
use crate::resolve::ref_::rs_reference::RsReference;
use crate::resolve::ref_::rs_reference_base::RsReferenceBase;
use crate::resolve::ref_::rs_reference_cached::RsReferenceCached;

/// A reference of a path in `#[derive(...)]`.
///
/// Standard derive macros (like `Debug` or `Clone`) resolve to their traits rather than to the
/// (empty) macros, which would make little sense to users, unless a derive macro of the same name
/// is imported; other paths resolve to procedural derive macros.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsDeriveTraitReferenceImpl {
    base: RsReferenceBase<RsPath>,
}

impl RsDeriveTraitReferenceImpl {
    pub fn new(element: PsiNode<RsPath>) -> RsDeriveTraitReferenceImpl {
        RsDeriveTraitReferenceImpl {
            base: RsReferenceBase::new(element),
        }
    }

    pub fn element(&self) -> &PsiNode<RsPath> {
        &self.base.element
    }
}

impl RsReference for RsDeriveTraitReferenceImpl {
    fn element(&self) -> AnyRsElement {
        self.base.element.clone().into()
    }

    fn multi_resolve(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        self.cached_multi_resolve(db)
    }

    fn range_in_element(&self, db: &RoverDb) -> TextRange {
        self.base.range_in_element(db)
    }

    fn is_reference_to(&self, db: &RoverDb, element: &AnyRsElement) -> bool {
        matches!(
            element,
            AnyRsElement::TraitItem(_) | AnyRsElement::Function(_)
        ) && self.base.is_reference_to(db, self, element)
    }

    fn handle_element_rename(&self, db: &RoverDb, editor: &mut SyntaxEditor, new_name: &str) {
        self.base.handle_element_rename(db, editor, new_name)
    }
}

impl RsReferenceCached for RsDeriveTraitReferenceImpl {
    fn resolve_inner(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        // A derive macro imported under the name of a std derive takes priority over the latter
        let element = &self.base.element;
        if element
            .parent(db)
            .and_then(|parent| parent.cast::<RsMetaItem>())
            .is_some_and(|meta| RsProcMacroPsiUtil::may_have_shadowed_std_derive(db, &meta))
        {
            let proc_macros = resolve_to_proc_macro(db, element);
            if !proc_macros.is_empty() {
                return proc_macros;
            }
        }
        let derived_traits: Vec<_> = resolve_to_derived_trait(db, &self.base.element)
            .into_iter()
            .filter(|it| it.is_known_derivable(db))
            .collect();
        if !derived_traits.is_empty() {
            return derived_traits
                .into_iter()
                .map(AnyRsElement::TraitItem)
                .collect();
        }
        resolve_to_proc_macro(db, &self.base.element)
    }
}

impl RsPathReference for RsDeriveTraitReferenceImpl {
    fn path(&self) -> PsiNode<RsPath> {
        self.base.element.clone()
    }
}

fn resolve_to_derived_trait(db: &RoverDb, path: &PsiNode<RsPath>) -> Vec<PsiNode<RsTraitItem>> {
    let Some(trait_name) = path.reference_name(db) else {
        return Vec::new();
    };
    collect_resolve_variants(db, Some(&trait_name), |processor| {
        process_derive_trait_resolve_variants(db, path, &trait_name, processor)
    })
    .into_iter()
    .filter_map(|it| match it {
        AnyRsElement::TraitItem(it) => Some(it),
        _ => None,
    })
    .collect()
}

fn resolve_to_proc_macro(db: &RoverDb, path: &PsiNode<RsPath>) -> Vec<AnyRsElement> {
    let Some(trait_name) = path.reference_name(db) else {
        return Vec::new();
    };
    collect_resolve_variants(db, Some(&trait_name), |processor| {
        process_proc_macro_resolve_variants(db, path, processor, false)
    })
}
