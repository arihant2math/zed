//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/NameResolution.kt
//!
//! The name resolution algorithm.
//!
//! The entry points are the `process_*_resolve_variants(..., processor)` functions.
//! Conceptually, each of them produces the named elements visible at the reference location.
//! During completion, all of them are presented as completion variants, and during resolve
//! only the ones with the name matching the reference are selected.
//!
//! Instead of iterators, a callback ([`RsResolveProcessor`]) is used, because it gives much
//! nicer stack traces. The processor operates on [`ScopeEntry`](crate::resolve::ScopeEntry)s
//! rather than on named elements directly, which allows to change the effective name of an
//! element (for aliases) and to retrieve the actual element lazily.
//!
//! The `process_*_declarations` functions list the named elements belonging to a particular
//! element (for example, the variants of an enum).
//!
//! Technicalities:
//!
//! * Name resolution can get into an infinite loop. This is handled by `RsReferenceCached`,
//!   which also caches the results of name resolution.
//! * Ideally, everything except for lexical declarations should be processed using stubs
//!   only.
//! * Rust uses separate namespaces for declarations; the necessary namespaces are determined
//!   by the syntactic position of the reference and passed down to the declaration
//!   processing functions.
//! * Contexts are used instead of parents when walking up the tree, so that code fragments
//!   attached to existing files and macro expansions see the declarations of their context.

use std::cell::OnceCell;
use std::sync::Arc;

use rover_base::cancel::check_canceled_current;
use rover_base::constants::MOD_RS_FILE;
use rover_base::openapiext::Testmark;
use rover_base::openapiext::utils::is_unit_test_mode;
use rover_cargo::project::workspace::{CargoWorkspace, Package, PackageOrigin};
use rover_cargo::util::rust_crate_util::AutoInjectedCrates;
use rover_db::cache::{CacheKey, CacheNs};
use rover_db::{GlobalSearchScope, RoverDb};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    self, RsAssocTypeBinding, RsBinaryOp, RsEnumItem, RsExpr, RsExternCrateItem, RsFunction,
    RsLabel, RsLifetime, RsMacro, RsMacroCall, RsMacroReference, RsModDeclItem, RsModItem, RsPat,
    RsPatBinding, RsPatFieldFull, RsPath, RsStructLiteralField, RsTraitItem, RsTypeQual, RsUseItem,
    RsUseSpeck,
};
use rover_syntax::red::Direction;
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;

use crate::crate_::{CrateExt, CrateGraphServiceExt, CrateRef};
use crate::macros::decl::MACRO_DOLLAR_CRATE_IDENTIFIER;
use crate::macros::rs_expanded_element::{
    RsExpandedElement, RsExpandedElementPsiElementExt, RsExpandedElementSyntaxTokenExt,
};
use crate::psi::completion_utils::original_or_self;
use crate::psi::element::{
    AnyRsElement, AnyRsItemElement, AnyRsMod, AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode,
    RsElement, RsFileNode, RsNode, StubRef,
};
use crate::psi::ext::{
    AnyOverloadableBinaryOperator, AnyRsAbstractable, AnyRsFieldDecl, AnyRsFieldsOwner,
    AnyRsGenericDeclaration, AnyRsItemsOwner, AnyRsLabeledExpression, AnyRsMacroDefinitionBase,
    AnyRsPossibleMacroCall, AnyRsTypeDeclarationElement, CfgUtilsExt, OverloadableBinaryOperator,
    PsiElementExt, RsAssocTypeBindingExt, RsBlockExprExt, RsBlockExt, RsDocAndAttributeOwnerExt,
    RsDocAndAttributeOwnerRsOuterAttributeOwnerExt, RsElementExt, RsElementPsiElementExt,
    RsEnumItemExt, RsExternCrateItemExt, RsFieldsOwnerExt, RsFunctionExt, RsGenericDeclarationExt,
    RsItemsOwnerExt, RsLabeledExpression, RsLambdaExprExt, RsLifetimeExt, RsMacroCallExt,
    RsMembersAbstractablesExt, RsMembersExt, RsMetaItemRsMetaItemPsiOrStubExt, RsMod,
    RsModDeclItemExt, RsModExt, RsModItemExt, RsNameIdentifierOwner, RsNamedElement,
    RsPatBindingExt, RsPatFieldFullExt, RsPathExt, RsPossibleMacroCallExt, RsReferenceElement,
    RsReferenceElementBase, RsSelfParameterExt, RsStructLiteralFieldExt,
    RsTraitItemBoundElementExt, RsTraitOrImpl, RsTraitOrImplExt, RsTraitRefExt,
    RsTupleFieldDeclExt, RsTypeDeclarationElement, RsUseSpeckExt, RsVisibilityRsVisibleExt,
    RsVisible,
};
use crate::psi::openapiext::{TreeStatus, process_elements_with_macros};
use crate::psi::rs_code_fragment::RsCodeFragment;
use crate::psi::rs_code_fragment_factory::RsCodeFragmentFactory;
use crate::psi::rs_file::{Attributes, RsFile, RsFileBase};
use crate::psi::rs_psi_manager::rust_structure_or_any_psi_modification_tracker;
use crate::resolve::impl_lookup::{ImplLookup, TraitImplSource};
use crate::resolve::indexes::rs_lang_item_index::RsLangItemIndex;
use crate::resolve::indexes::rs_macro_index::RsMacroIndex;
use crate::resolve::known_items::{KNOWN_DERIVABLE_TRAITS, KnownItemsRsElementExt};
use crate::resolve::namespace::{
    ENUM_VARIANT_NS, LIFETIMES, MACROS, TYPES, TYPES_N_VALUES, VALUES,
};
use crate::resolve::path_resolution_context::{PathResolutionContext, RsPathResolveKind};
use crate::resolve::processors::{
    AnyScopeEntry, AssocItemScopeEntry, ProcessorsRsResolveProcessorBaseExt,
    ProcessorsRsResolveProcessorExt, RsMethodResolveProcessor, RsResolveProcessor,
    RsResolveProcessorBase, collect_resolve_variants, create_processor, pick_first_resolve_entry,
    pick_first_resolve_variant, process_all_scope_entries, process_all_with_subst,
};
use crate::resolve::ref_::{
    AnyDotExprResolveVariant, FieldResolveVariant, MethodResolveVariant, RsMacroPathReferenceImpl,
    RsPathReferenceImplExt,
};
use crate::resolve::rs_cached_impl_item::MembersByName;
use crate::resolve::scope_entry::{Namespaces, ScopeEntry, SimpleScopeEntry};
use crate::resolve2::def_map_service::DefMapServiceExt;
use crate::resolve2::facade_resolve::{
    FacadeResolveMapExt, FacadeResolveRsMacroCallExt, FacadeResolveRsPossibleMacroCallExt,
    get_mod_info, process_item_declarations, process_item_declarations_in_mod,
    process_item_declarations_using_mod_info, process_macros,
};
use crate::resolve2::{ItemProcessingMode, RsModInfo};
use crate::stubs::index::rs_modules_index::RsModulesIndex;
use crate::stubs::index::rs_named_element_index::RsNamedElementIndex;
use crate::stubs::stub_implementations::{PathKind, RsStubPayload};
use crate::types::bound_element::BoundElement;
use crate::types::consts::const_::{Const, ConstKind, CtInferVar};
use crate::types::extensions::{ExtensionsRsExprExt, ExtensionsRsTypeReferenceExt};
use crate::types::infer::fold::FoldExt;
use crate::types::infer::type_inference::TypeInferenceRsGenericDeclarationExt;
use crate::types::substitution::{FxIndexMap, Substitution, TypeSubstExt};
use crate::types::ty::{
    AnyRsStructOrEnumItemElement, Mutability, Ty, TyInfer, TyKind, TyPrimitive, TyReference,
    TyTypeParameter, TyVar,
};

mod assoc;
mod lexical;
mod macros;
mod modules;
mod path;

pub use self::assoc::{
    process_dot_expr_resolve_variants, process_field_expr_resolve_variants,
    process_method_call_expr_resolve_variants, process_struct_literal_field_resolve_variants,
    process_struct_pattern_field_resolve_variants,
};
pub use self::lexical::{
    process_label_resolve_variants, process_lifetime_resolve_variants, process_local_variables,
    process_nested_scopes_upwards, process_nested_scopes_upwards_with_ctx,
    process_pat_binding_resolve_variants, resolve_label_reference,
};
pub use self::macros::{
    process_derive_trait_resolve_variants, process_macro_call_path_resolve_variants,
    process_macro_call_variants_in_scope, process_macro_reference_variants,
    process_proc_macro_resolve_variants,
};
pub use self::modules::{
    find_dependency_crate_by_name, find_dependency_crate_by_name_path,
    process_extern_crate_resolve_variants, process_extern_crate_resolve_variants_with_self,
    process_extern_prelude_resolve_variants, process_mod_decl_resolve_variants,
};
pub use self::path::{
    NameResolutionRsPathExt, process_path_resolve_variants,
    process_path_resolve_variants_path_resolution_context,
};

use self::assoc::{
    assoc_member_namespaces, assoc_members_ns_filter, process_associated_items_with_self_subst,
    process_field_declarations,
};
use self::path::process_qualified_path_resolve_variants;

/// Resolves an absolute path like `std::iter::Iterator` in `workspace`. `is_std` restricts
/// the package to the standard library (`Some(true)`) or to other packages (`Some(false)`).
pub fn resolve_string_path(
    db: &RoverDb,
    path: &str,
    workspace: &CargoWorkspace,
    is_std: Option<bool>,
) -> Option<(AnyRsNamedElement, Package)> {
    let (pkg_name, crate_relative_path) = split_absolute_path(path)?;
    let Some(pkg) = workspace.find_package_by_name(pkg_name, is_std) else {
        // Tests can set a fake path for an item with a lang attribute, e.g.
        // `#[lang = "std::iter::Iterator"]`.
        if !is_unit_test_mode() {
            return None;
        }
        let item = RsLangItemIndex::find_lang_item(db, path, AutoInjectedCrates::CORE)?;
        return Some((item, workspace.packages().next()?));
    };

    let factory = RsCodeFragmentFactory::new(db);
    let element = pkg
        .targets()
        .filter_map(|target| factory.create_crate_relative_path(crate_relative_path, &target))
        .filter(|it| {
            let Some(RsFileBase::CodeFragment(fragment)) = it.containing_file(db) else {
                return false;
            };
            let Some(crate_root) = RsFile::from_psi_node(fragment.context().psi()) else {
                return false;
            };
            let Some(crate_id) = crate_root
                .containing_crate(db)
                .as_not_fake()
                .and_then(|it| it.id())
            else {
                return false;
            };
            // Ignores e.g. test/bench non-workspace crates.
            db.def_map_service()
                .get_or_update_if_needed(db, crate_id)
                .is_some()
        })
        .filter_map(|it| it.reference(db)?.resolve(db))
        .find_map(|it| AnyRsNamedElement::from_psi_node(it.psi()))?;
    Some((element, pkg))
}

/// `crate_name::mod1::mod2` -> `(crate_name, mod1::mod2)`.
pub fn split_absolute_path(path: &str) -> Option<(&str, &str)> {
    debug_assert!(!path.starts_with("::"));
    path.split_once("::")
}

pub fn process_binary_op_variants(
    db: &RoverDb,
    element: &PsiNode<RsBinaryOp>,
    operator: AnyOverloadableBinaryOperator,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    let Some(binary_expr) = element.ancestor_strict::<PsiNode<nodes::RsBinaryExpr>>(db) else {
        return false;
    };
    let binary_expr = binary_expr.syntax_node(db);
    let Some(right) = binary_expr.right() else {
        return false;
    };
    let Some(left) = binary_expr.left() else {
        return false;
    };
    let rhs_type = PsiNode::new(right).type_(db);
    let lhs_type = PsiNode::new(left).type_(db);
    let lookup = ImplLookup::relative_to(db, element);
    let function = lookup
        .find_overloaded_op_impl(&lhs_type, &rhs_type, operator)
        .map(|it| it.expanded_members(db))
        .unwrap_or_default()
        .functions()
        .into_iter()
        .find(|it| it.name(db).as_deref() == Some(operator.fn_name()));
    match function {
        Some(function) => processor.process_named_element(db, &function.into(), VALUES),
        None => false,
    }
}

pub fn process_assoc_type_variants_rs_assoc_type_binding(
    db: &RoverDb,
    element: &PsiNode<RsAssocTypeBinding>,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    let trait_ = element
        .parent_path(db)
        .and_then(|it| it.reference(db))
        .and_then(|it| it.resolve(db))
        .and_then(|it| it.cast::<PsiNode<RsTraitItem>>());
    match trait_ {
        Some(trait_) => process_assoc_type_variants_rs_trait_item(db, &trait_, processor),
        None => false,
    }
}

pub fn process_assoc_type_variants_rs_trait_item(
    db: &RoverDb,
    trait_: &PsiNode<RsTraitItem>,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    trait_
        .associated_types_transitively(db)
        .into_iter()
        .any(|it| processor.process_named_element(db, &it.into(), TYPES))
}

/// Calls `f` with a processor hiding the namespaces of entries already occupied by the
/// entries of `prev_scope`, then adds the namespaces of the entries `f` processed to
/// `prev_scope`.
pub fn process_with_shadowing_and_update_scope(
    prev_scope: &mut FxHashMap<SmolStr, Namespaces>,
    ns: Namespaces,
    processor: &mut RsResolveProcessor<'_>,
    f: impl FnOnce(&mut RsResolveProcessor<'_>) -> bool,
) -> bool {
    let mut curr_scope = FxHashMap::default();
    let result = {
        let mut shadowing_processor = processor.wrap_with_shadowing_processor_and_update_scope(
            prev_scope,
            &mut curr_scope,
            ns,
        );
        f(&mut shadowing_processor)
    };
    prev_scope.extend(curr_scope);
    result
}

/// Calls `f` with a processor hiding the namespaces of entries already occupied by the
/// entries of `prev_scope`.
pub fn process_with_shadowing(
    prev_scope: &FxHashMap<SmolStr, Namespaces>,
    ns: Namespaces,
    processor: &mut RsResolveProcessor<'_>,
    f: impl FnOnce(&mut RsResolveProcessor<'_>) -> bool,
) -> bool {
    let mut shadowing_processor = processor.wrap_with_shadowing_processor(prev_scope, ns);
    f(&mut shadowing_processor)
}

/// Calls `processor` on the leaf use specks of the imports visible from `context` that don't
/// resolve.
pub fn process_unresolved_imports(
    db: &RoverDb,
    context: &impl RsElement,
    mut processor: impl FnMut(PsiNode<RsUseSpeck>),
) {
    walk_up(
        db,
        &context.psi(),
        |it| AnyRsMod::can_cast(it.raw_kind()),
        true,
        |_, scope| {
            let Some(scope) = scope.cast::<AnyRsItemsOwner>() else {
                return false;
            };
            for import in &scope.expanded_items_cached(db).imports {
                if !import.exists_after_expansion(db) {
                    continue;
                }
                let Some(use_speck) = import.use_speck(db) else {
                    continue;
                };
                use_speck.for_each_leaf_speck(db, &mut |use_speck| {
                    if use_speck.is_star_import(db) {
                        return;
                    }
                    let unresolved = use_speck
                        .path(db)
                        .and_then(|it| it.reference(db))
                        .is_some_and(|it| it.multi_resolve(db).is_empty());
                    if unresolved {
                        processor(use_speck);
                    }
                });
            }
            false
        },
    );
}

pub fn find_prelude(db: &RoverDb, element: &impl RsElement) -> Option<AnyRsMod> {
    let info = get_mod_info(db, &AnyRsItemsOwner::from(element.containing_mod(db)?))?;
    let prelude = info.def_map.prelude.read().clone()?;
    let mut mods = prelude.to_rs_mod_rs_mod_info(db, &info);
    if mods.len() == 1 { mods.pop() } else { None }
}

fn find_prelude_using_mod_info(db: &RoverDb, info: &RsModInfo) -> Option<RsModInfo> {
    let prelude_mod_data = info.def_map.prelude.read().clone()?;
    let prelude_crate = db
        .crate_graph()
        .find_crate_by_id(db, prelude_mod_data.crate_)?;
    let prelude_def_map = if prelude_mod_data.crate_ == info.def_map.crate_ {
        info.def_map.clone()
    } else {
        info.def_map
            .all_dependencies_def_maps()
            .get(&prelude_mod_data.crate_)?
            .clone()
    };
    Some(RsModInfo::new(
        prelude_def_map,
        prelude_mod_data,
        prelude_crate,
        None,
    ))
}

/// The `mod` declaration of the file, IntelliJ-Rust's `RsFile.declaration`.
fn file_declaration(db: &RoverDb, file: &PsiNode<RsFileNode>) -> Option<PsiNode<RsModDeclItem>> {
    let RsFileBase::File(original) = RsFile::new(file.clone()).original_file(db) else {
        return None;
    };
    if original.psi_node().is_crate_root(db) {
        return None;
    }
    RsModulesIndex::get_declarations_for(db, &original)
        .into_iter()
        .next()
}

/// The crate attributes of the file that control the injection of the standard library
/// crates, IntelliJ-Rust's `RsFile.stdlibAttributes`.
fn stdlib_attributes(db: &RoverDb, file: &RsFile) -> Attributes {
    if let Some(stub) = file.stub(db)
        && let Some(RsStubPayload::File(file_stub)) = stub.payload::<RsStubPayload>()
        && !file_stub.may_have_stdlib_attributes()
    {
        return Attributes::None;
    }
    let attributes = file.psi_node().query_attributes(db);
    if attributes.has_atom_attribute(db, "no_core") {
        Attributes::NoCore
    } else if attributes.has_atom_attribute(db, "no_std") {
        Attributes::NoStd
    } else {
        Attributes::None
    }
}

/// The implicit extern crate from stdlib: `std`, or `core` for `#![no_std]` crates.
fn implicit_stdlib_crate(db: &RoverDb, scope: &RsFile) -> Option<ImplicitStdlibCrate> {
    let name = match stdlib_attributes(db, scope) {
        Attributes::NoCore => return None,
        Attributes::NoStd => AutoInjectedCrates::CORE,
        Attributes::None => AutoInjectedCrates::STD,
    };
    let crate_root = scope.find_dependency_crate_root(db, name)?;
    Some(ImplicitStdlibCrate { name, crate_root })
}

/// Calls `processor` on the contexts of `start` (with the child they are reached from), up to
/// and including the first one accepted by `stop_after`. Unless `stop_at_file_boundary`, goes
/// from files to their parent modules.
/// Whether `came_from` is a part of the declaration of a type other than the bodies of the
/// members of an impl or a trait.
fn is_type_declaration_header(scope: &AnyRsElement, came_from: &PsiNode<RsNode>) -> bool {
    matches!(
        scope.kind(),
        SyntaxKind::STRUCT_ITEM
            | SyntaxKind::ENUM_ITEM
            | SyntaxKind::TRAIT_ITEM
            | SyntaxKind::IMPL_ITEM
            | SyntaxKind::TYPE_ALIAS
    ) && came_from.kind() != SyntaxKind::MEMBERS
}

fn walk_up(
    db: &RoverDb,
    start: &PsiNode<RsNode>,
    stop_after: impl Fn(&AnyRsElement) -> bool,
    stop_at_file_boundary: bool,
    mut processor: impl FnMut(&PsiNode<RsNode>, &AnyRsElement) -> bool,
) -> bool {
    let mut came_from = start.clone();
    let mut scope = start.context(db).and_then(AnyRsElement::from_psi_node);
    while let Some(current) = scope {
        check_canceled_current();
        if processor(&came_from, &current) {
            return true;
        }
        if stop_after(&current) {
            break;
        }
        came_from = current.psi();
        scope = came_from.context(db).and_then(AnyRsElement::from_psi_node);
        if !stop_at_file_boundary && scope.is_none() && came_from.kind() == SyntaxKind::FILE {
            scope = AnyRsMod::from_psi_node(came_from.clone())
                .and_then(|it| it.super_(db))
                .map(Into::into);
        }
    }
    false
}

/// Whether private imports of `resolved_path` are visible through `path`: for `crate::`
/// paths to the modules containing the path, and for `self::`/`super::` chains.
pub fn with_private_imports(
    db: &RoverDb,
    path: &PsiNode<RsPath>,
    resolved_path: &AnyRsElement,
) -> bool {
    if path.base_path(db).path_kind(db) == PathKind::Crate {
        let Some(resolved_mod) = resolved_path.cast::<AnyRsMod>() else {
            return false;
        };
        return path
            .containing_mod(db)
            .is_some_and(|it| it.super_mods(db).contains(&resolved_mod));
    }
    is_super_chain(db, path)
}

fn is_super_chain(db: &RoverDb, path: &PsiNode<RsPath>) -> bool {
    let qualifier = path.qualifier(db);
    matches!(path.path_kind(db), PathKind::Super | PathKind::Self_)
        && qualifier.is_none_or(|it| is_super_chain(db, &it))
}

#[derive(Debug, Clone, Copy)]
pub struct NameResolutionTestmarks;

impl NameResolutionTestmarks {
    pub const DOLLAR_CRATE_MAGIC_IDENTIFIER: Testmark =
        Testmark::new("NameResolutionTestmarks.DollarCrateMagicIdentifier");
    pub const SELF_IN_GROUP: Testmark = Testmark::new("NameResolutionTestmarks.SelfInGroup");
    pub const CRATE_ROOT_MODULE: Testmark =
        Testmark::new("NameResolutionTestmarks.CrateRootModule");
    pub const MOD_RS_FILE: Testmark = Testmark::new("NameResolutionTestmarks.ModRsFile");
    pub const SELF_RELATED_TYPE_SPECIAL_CASE: Testmark =
        Testmark::new("NameResolutionTestmarks.SelfRelatedTypeSpecialCase");
    pub const SKIP_ASSOC_TYPE_FROM_IMPL: Testmark =
        Testmark::new("NameResolutionTestmarks.SkipAssocTypeFromImpl");
    pub const UPDATE_DEF_MAPS_FOR_ALL_CRATES_WHEN_FINDING_MOD_DATA: Testmark =
        Testmark::new("NameResolutionTestmarks.UpdateDefMapsForAllCratesWhenFindingModData");
    pub const TYPE_ALIAS_TO_IMPL: Testmark =
        Testmark::new("NameResolutionTestmarks.TypeAliasToImpl");
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ImplicitStdlibCrate {
    name: &'static str,
    crate_root: RsFile,
}

#[cfg(test)]
mod tests {
    use super::modules::name_without_extension;
    use super::*;

    #[test]
    fn split_absolute_paths() {
        assert_eq!(
            split_absolute_path("std::iter::Iterator"),
            Some(("std", "iter::Iterator"))
        );
        assert_eq!(split_absolute_path("std"), None);
    }

    #[test]
    fn names_without_extension() {
        assert_eq!(name_without_extension("foo.rs"), "foo");
        assert_eq!(name_without_extension("foo.bar.rs"), "foo.bar");
        assert_eq!(name_without_extension("foo"), "foo");
    }

    #[test]
    fn assoc_member_namespace_filters() {
        assert!(assoc_members_ns_filter(LIFETIMES).is_none());
        assert!(assoc_members_ns_filter(MACROS).is_none());
        assert!(assoc_members_ns_filter(TYPES).is_some());
        assert!(assoc_members_ns_filter(VALUES).is_some());
        assert!(assoc_members_ns_filter(TYPES_N_VALUES).is_some());
    }
}
