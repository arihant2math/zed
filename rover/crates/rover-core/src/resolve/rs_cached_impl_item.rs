//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/RsCachedImplItem.kt

use std::hash::{Hash, Hasher};
use std::sync::{Arc, OnceLock};

use rover_base::stdext::{mark_stack, recursion_guard};
use rover_cargo::project::workspace::PackageOrigin;
use rover_db::RoverDb;
use rover_db::cache::Deps;
use rover_db::index::SourceRootKind;
use rover_db::relocate::{Relocate, TreeRelocation};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsImplItem, RsTraitItem, RsTraitRef};
use rover_syntax::ptr::NodeKey;
use rover_syntax::red::TreeOrigin;
use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use crate::crate_::{CrateExt, CrateGraphServiceExt, CrateRef};
use crate::macros::{is_memory_expansion_file, macro_expansion_manager};
use crate::psi::element::{PsiElement, PsiNode, PsiNodeRepr, RsElement};
use crate::psi::ext::AnyRsGenericDeclaration;
use crate::psi::ext::psi_element::PsiElementExt;
use crate::psi::ext::{
    AnyRsAbstractable, CfgUtilsExt, RsElementExt, RsImplItemExt, RsMembersExt, RsNamedElement,
    RsTraitRefExt,
};
use crate::psi::rs_file::{RsFile, RsFileBase};
use crate::resolve::impl_lookup::TraitImplSource;
use crate::resolve2::{FileInclusionPoint, find_file_inclusion_points_for};
use crate::types::bound_element::BoundElement;
use crate::types::consts::const_::CtConstParameter;
use crate::types::extensions::ExtensionsRsTypeReferenceExt;
use crate::types::infer::type_inference::TypeInferenceRsGenericDeclarationExt;
use crate::types::ty::{Ty, TyTypeParameter};

/// The self type of an impl together with the type and const parameters of the impl.
pub type ImplTypeAndGenerics = (Ty, Vec<TyTypeParameter>, Vec<CtConstParameter>);

/// Impl and trait members grouped by name.
pub type MembersByName = FxHashMap<SmolStr, Vec<AnyRsAbstractable>>;

/// Used for optimization purposes, to reduce access to cache and PSI tree in some very hot
/// places, [`ImplLookup`](crate::resolve::ImplLookup) candidate assembly and associated item
/// processing in particular.
#[derive(Debug)]
pub struct RsCachedImplItem {
    pub impl_: PsiNode<RsImplItem>,
    trait_ref: Option<PsiNode<RsTraitRef>>,
    pub containing_crates: Vec<CrateRef>,
    pub is_valid: bool,
    pub is_negative_impl: bool,
    implemented_trait: OnceLock<Option<BoundElement<PsiNode<RsTraitItem>>>>,
    type_and_generics: OnceLock<Option<ImplTypeAndGenerics>>,
    impl_and_trait_expanded_members: OnceLock<Arc<MembersByName>>,
}

impl RsCachedImplItem {
    pub fn new(db: &RoverDb, impl_: PsiNode<RsImplItem>) -> RsCachedImplItem {
        let trait_ref = impl_.trait_ref(db);
        let is_negative_impl = impl_.is_negative_impl(db);
        let (is_valid, _, containing_crates) =
            is_valid_project_member_and_containing_crates(db, &impl_);
        let is_valid = is_valid && !impl_.is_reservation_impl(db);
        RsCachedImplItem {
            impl_,
            trait_ref,
            containing_crates,
            is_valid,
            is_negative_impl,
            implemented_trait: OnceLock::new(),
            type_and_generics: OnceLock::new(),
            impl_and_trait_expanded_members: OnceLock::new(),
        }
    }

    pub fn is_inherent(&self) -> bool {
        self.trait_ref.is_none()
    }

    /// The trait of `impl Trait for Foo`. A result computed during a recursive computation of
    /// the same value is not cached.
    pub fn implemented_trait(&self, db: &RoverDb) -> Option<BoundElement<PsiNode<RsTraitItem>>> {
        if let Some(cached) = self.implemented_trait.get() {
            return cached.clone();
        }
        let stamp = mark_stack();
        let resolved = recursion_guard(ImplementedTraitKey(self.impl_.node_key()), || {
            self.trait_ref
                .as_ref()
                .and_then(|trait_ref| trait_ref.resolve_to_bound_trait(db))
        })
        .flatten();
        if stamp.may_cache_now() {
            self.implemented_trait.get_or_init(|| resolved.clone());
        }
        resolved
    }

    pub fn type_and_generics(&self, db: &RoverDb) -> Option<&ImplTypeAndGenerics> {
        self.type_and_generics
            .get_or_init(|| {
                let type_ = self.impl_.type_reference(db)?.raw_type(db);
                let declaration = AnyRsGenericDeclaration::from(self.impl_.clone());
                Some((
                    type_,
                    declaration.generics(db),
                    declaration.const_generics(db),
                ))
            })
            .as_ref()
    }

    /// For `impl T for Foo` returns union of impl members and trait `T` members that are not
    /// overridden by the impl.
    pub fn impl_and_trait_expanded_members(&self, db: &RoverDb) -> Arc<MembersByName> {
        Arc::clone(self.impl_and_trait_expanded_members.get_or_init(|| {
            let mut members = MembersByName::default();
            let impl_members = self.impl_.members(db);
            for member in impl_members.iter().flat_map(|it| it.expanded_members(db)) {
                if let Some(name) = member.name(db) {
                    members.entry(name).or_default().push(member);
                }
            }
            let trait_members = self
                .implemented_trait(db)
                .and_then(|it| it.element.members(db))
                .map(|it| it.expanded_members(db));
            let Some(trait_members) = trait_members else {
                return Arc::new(members);
            };
            let impl_member_names: Vec<SmolStr> = members.keys().cloned().collect();
            for member in trait_members {
                let Some(name) = member.name(db) else {
                    continue;
                };
                if impl_member_names.contains(&name) {
                    continue;
                }
                members.entry(name).or_default().push(member);
            }
            Arc::new(members)
        }))
    }

    /// Whether the item, including what it computed so far, refers to no node `relocation`
    /// drops, see [`TreeRelocation::dropping`].
    pub fn survives(&self, relocation: &TreeRelocation) -> bool {
        self.impl_.relocate(relocation).is_some()
            && self.trait_ref.relocate(relocation).is_some()
            && self
                .implemented_trait
                .get()
                .is_none_or(|it| it.relocate(relocation).is_some())
            && self.type_and_generics.get().is_none_or(|it| {
                it.as_ref().is_none_or(|(type_, generics, const_generics)| {
                    type_.relocate(relocation).is_some()
                        && generics.relocate(relocation).is_some()
                        && const_generics.relocate(relocation).is_some()
                })
            })
            && self.impl_and_trait_expanded_members.get().is_none_or(|it| {
                it.values()
                    .all(|members| members.relocate(relocation).is_some())
            })
    }

    /// Whether the impl only belongs to crates outside the workspace, so that it only refers
    /// to nodes of dependencies.
    pub fn is_in_dependencies(&self) -> bool {
        !self.containing_crates.is_empty()
            && self
                .containing_crates
                .iter()
                .all(|it| it.origin() != PackageOrigin::Workspace)
    }

    pub fn explicit_impl(self: &Arc<RsCachedImplItem>) -> TraitImplSource {
        TraitImplSource::ExplicitImpl(Arc::clone(self))
    }

    pub fn for_impl(db: &RoverDb, impl_: &PsiNode<RsImplItem>) -> Arc<RsCachedImplItem> {
        impl_.cached_impl_item(db)
    }

    /// Pairs `cached_impl` with the dependencies of a value cached for `psi`: the structure
    /// of the workspace or of the dependencies (depending on the origin of
    /// `containing_crate`), plus the tree of `psi` if it is not a physical file.
    pub fn to_cached_result<T>(
        db: &RoverDb,
        psi: &impl RsElement,
        containing_crate: Option<&CrateRef>,
        cached_impl: T,
    ) -> (T, Deps) {
        let structure =
            if containing_crate.is_some_and(|it| it.origin() == PackageOrigin::Workspace) {
                Deps::RUST_STRUCTURE
            } else {
                Deps::DEPS_STRUCTURE
            };
        let deps = if is_tracked_by_tree(db, psi) {
            structure
        } else {
            // Non-physical PSI does not have an event system, but the changes of its tree
            // can be tracked
            structure.with_tree(psi.tree_id())
        };
        (cached_impl, deps)
    }
}

/// Whether changes of the tree of `psi` are reported as Rust structure changes.
fn is_tracked_by_tree(db: &RoverDb, psi: &impl RsElement) -> bool {
    if psi.tree_id().is_physical() {
        return true;
    }
    matches!(
        psi.syntax(db).root().origin(),
        TreeOrigin::MacroExpansion {
            file_id: Some(_),
            ..
        }
    )
}

#[derive(PartialEq)]
struct ImplementedTraitKey(NodeKey);

/// Whether the element belongs to a crate and is not excluded from the project by `#[cfg]`
/// on some level, the crate of the element and all the crates the file of the element belongs
/// to, `isValidProjectMemberAndContainingCrate`.
fn is_valid_project_member_and_containing_crates(
    db: &RoverDb,
    element: &PsiNode<RsImplItem>,
) -> (bool, Option<CrateRef>, Vec<CrateRef>) {
    let Some(file) = element.containing_rs_file_skipping_code_fragments(db) else {
        return (true, None, Vec::new());
    };
    let (crates, is_deeply_enabled_by_cfg) = file_crates(db, &file);
    if !is_deeply_enabled_by_cfg {
        return (false, None, Vec::new());
    }
    let Some(crate_) = element.containing_crate(db).as_not_fake() else {
        return (false, None, Vec::new());
    };
    if !element.exists_after_expansion_with_crate(db, Some(&crate_)) {
        return (false, None, Vec::new());
    }
    (true, Some(crate_), crates)
}

/// All the crates the file is a part of and whether the file is not disabled by `#[cfg]` in
/// any of its parent modules.
fn file_crates(db: &RoverDb, file: &RsFile) -> (Vec<CrateRef>, bool) {
    const DEFAULT: (Vec<CrateRef>, bool) = (Vec::new(), true);
    match file.original_file(db) {
        RsFileBase::File(original) if original != *file => return file_crates(db, &original),
        RsFileBase::CodeFragment(_) => return DEFAULT,
        RsFileBase::File(_) => {}
    }
    let origin = match file.psi_node().repr() {
        PsiNodeRepr::Stub { file_id, .. } => TreeOrigin::Physical(*file_id),
        PsiNodeRepr::Ast(node) => node.syntax().origin().clone(),
    };
    if let TreeOrigin::Doctest { host_file, .. } = origin {
        return match RsFile::from_file_id(db, host_file) {
            Some(host) => file_crates(db, &host),
            None => DEFAULT,
        };
    }
    let Some(file_id) = origin
        .file_id()
        .filter(|&file_id| !is_memory_expansion_file(db, file_id))
    else {
        // An in-memory file takes the data of the file of its context
        return file
            .psi()
            .context(db)
            .and_then(|context| context.containing_rs_file_skipping_code_fragments(db))
            .filter(|context_file| context_file != file)
            .map_or(DEFAULT, |context_file| file_crates(db, &context_file));
    };
    if db.source_root(file_id) == SourceRootKind::MacroExpansion {
        let crate_ = macro_expansion_manager(db)
            .get_crate_for_expansion_file(db, file_id)
            .and_then(|id| db.crate_graph().find_crate_by_id(db, id));
        return match crate_ {
            Some(crate_) => (vec![crate_], true),
            None => DEFAULT,
        };
    }
    let inclusion_points = find_file_inclusion_points_for(db, file);
    let Some(picked) = pick_single_inclusion_point(&inclusion_points) else {
        return DEFAULT;
    };
    let crates: Vec<CrateRef> = inclusion_points
        .iter()
        .filter_map(|it| db.crate_graph().find_crate_by_id(db, it.mod_data.crate_))
        .collect();
    if !crates
        .iter()
        .any(|it| it.id() == Some(picked.mod_data.crate_))
    {
        return DEFAULT;
    }
    (crates, picked.mod_data.is_deeply_enabled_by_cfg())
}

/// A Rust file can be included in multiple places, but only one inclusion point is supported.
fn pick_single_inclusion_point(points: &[FileInclusionPoint]) -> Option<&FileInclusionPoint> {
    points.iter().min_by_key(|point| point.mod_data.crate_)
}

impl PartialEq for RsCachedImplItem {
    fn eq(&self, other: &RsCachedImplItem) -> bool {
        self.impl_ == other.impl_
    }
}

impl Eq for RsCachedImplItem {}

impl Hash for RsCachedImplItem {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.impl_.hash(state);
    }
}
