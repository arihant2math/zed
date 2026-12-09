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

use std::sync::Arc;

use rover_base::openapiext::Testmark;
use rover_cargo::project::workspace::{CargoWorkspace, Package};
use rover_db::RoverDb;
use rover_db::cache::CacheNs;
use rover_syntax::generated::nodes::{
    RsAssocTypeBinding, RsBinaryOp, RsEnumItem, RsExpr, RsExternCrateItem, RsFunction, RsLabel,
    RsLifetime, RsMacro, RsMacroCall, RsMacroReference, RsModDeclItem, RsModItem, RsPat,
    RsPatBinding, RsPatFieldFull, RsPath, RsStructLiteralField, RsTraitItem, RsTypeQual, RsUseItem,
    RsUseSpeck,
};
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;

use crate::crate_::CrateRef;
use crate::psi::element::{
    AnyRsElement, AnyRsMod, AnyRsNamedElement, PsiNode, RsElement, RsNode, StubRef,
};
use crate::psi::ext::{
    AnyOverloadableBinaryOperator, AnyRsAbstractable, AnyRsFieldsOwner, AnyRsItemsOwner,
};
use crate::psi::rs_file::{RsFile, RsFileBase};
use crate::resolve::impl_lookup::{ImplLookup, TraitImplSource};
use crate::resolve::path_resolution_context::{PathResolutionContext, RsPathResolveKind};
use crate::resolve::processors::{
    AnyScopeEntry, AssocItemScopeEntry, ProcessorsRsResolveProcessorBaseExt,
    RsMethodResolveProcessor, RsResolveProcessor, RsResolveProcessorBase,
};
use crate::resolve::ref_::{AnyDotExprResolveVariant, FieldResolveVariant};
use crate::resolve::rs_cached_impl_item::MembersByName;
use crate::resolve::scope_entry::{Namespaces, ScopeEntry};
use crate::resolve2::{ItemProcessingMode, RsModInfo};
use crate::types::bound_element::BoundElement;
use crate::types::substitution::Substitution;
use crate::types::ty::Ty;

const EXPORTED_MACROS: CacheNs = CacheNs::new("EXPORTED_KEY");
const VISIBLE_MACROS: CacheNs = CacheNs::new("VISIBLE_MACROS");

pub fn process_dot_expr_resolve_variants(
    db: &RoverDb,
    lookup: &ImplLookup<'_>,
    receiver_type: &Ty,
    context: &AnyRsElement,
    processor: &mut dyn RsResolveProcessorBase<AnyDotExprResolveVariant>,
) -> bool {
    todo!()
}

pub fn process_field_expr_resolve_variants(
    db: &RoverDb,
    lookup: &ImplLookup<'_>,
    receiver_type: &Ty,
    original_processor: &mut dyn RsResolveProcessorBase<FieldResolveVariant>,
) -> bool {
    todo!()
}

pub fn process_struct_literal_field_resolve_variants(
    db: &RoverDb,
    field: &PsiNode<RsStructLiteralField>,
    is_completion: bool,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    todo!()
}

pub fn process_struct_pattern_field_resolve_variants(
    db: &RoverDb,
    field: &PsiNode<RsPatFieldFull>,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    todo!()
}

pub fn process_method_call_expr_resolve_variants(
    db: &RoverDb,
    lookup: &ImplLookup<'_>,
    receiver_type: &Ty,
    context: &AnyRsElement,
    processor: &mut RsMethodResolveProcessor<'_>,
) -> bool {
    process_method_declarations_with_deref(db, lookup, receiver_type, context, processor)
}

/// Looks up the file corresponding to the module designated by a module declaration item:
///
/// ```rust,ignore
/// // foo.rs
/// pub mod bar; // looks up `bar.rs` or `bar/mod.rs` in the same dir if `foo` is crate root,
///              // `foo/bar.rs` or `foo/bar/mod.rs` otherwise
///
/// pub mod nested {
///     pub mod baz; // looks up `nested/baz.rs` or `nested/baz/mod.rs` if `foo` is crate root,
///                  // `foo/nested/baz.rs` or `foo/nested/baz/mod.rs` otherwise
/// }
/// ```
///
/// A module without a body is loaded from an external file, by default with the same name as
/// the module, plus the `.rs` extension. When a nested sub-module is loaded from an external
/// file, it is loaded from a subdirectory path that mirrors the module hierarchy.
///
/// See <https://github.com/rust-lang-nursery/reference/blob/master/src/items/modules.md>
pub fn process_mod_decl_resolve_variants(
    db: &RoverDb,
    mod_decl: &PsiNode<RsModDeclItem>,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    todo!()
}

/// The variants of [`process_extern_crate_resolve_variants`] plus all renamings
/// `extern crate name as alias;`, see
/// <https://doc.rust-lang.org/reference/names/preludes.html#extern-prelude>
pub fn process_extern_prelude_resolve_variants(
    db: &RoverDb,
    ctx: &PathResolutionContext<'_>,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    todo!()
}

/// Processes the dependency crates (specified in `Cargo.toml`), and the crate itself unless in
/// completion.
pub fn process_extern_crate_resolve_variants(
    db: &RoverDb,
    element: &impl RsElement,
    is_completion: bool,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    process_extern_crate_resolve_variants_with_self(
        db,
        element,
        is_completion,
        !is_completion,
        processor,
    )
}

pub fn process_extern_crate_resolve_variants_with_self(
    db: &RoverDb,
    element: &impl RsElement,
    is_completion: bool,
    with_self: bool,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    todo!()
}

/// The root of the crate named by the single-segment `path`: a dependency, `crate` or the
/// crate `$crate` refers to.
pub fn find_dependency_crate_by_name_path(
    db: &RoverDb,
    context: &impl RsElement,
    path: &PsiNode<RsPath>,
) -> Option<RsFile> {
    todo!()
}

pub fn find_dependency_crate_by_name(
    db: &RoverDb,
    context: &impl RsElement,
    name: &str,
) -> Option<RsFile> {
    todo!()
}

pub fn process_path_resolve_variants(
    db: &RoverDb,
    lookup: Option<&ImplLookup<'_>>,
    path: &PsiNode<RsPath>,
    is_completion: bool,
    process_assoc_items: bool,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    todo!()
}

pub fn process_path_resolve_variants_path_resolution_context(
    db: &RoverDb,
    ctx: &PathResolutionContext<'_>,
    path_kind: &RsPathResolveKind,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    todo!()
}

/// Passes only the first entry named `Self`: the innermost `Self` shadows the outer ones.
fn with_ignoring_secondary_c_self<'a, 'p>(
    processor: &'a mut RsResolveProcessor<'p>,
) -> IgnoringSecondaryCSelfProcessor<'a, 'p> {
    IgnoringSecondaryCSelfProcessor {
        original: processor,
        has_self_item: false,
    }
}

struct IgnoringSecondaryCSelfProcessor<'a, 'p> {
    original: &'a mut RsResolveProcessor<'p>,
    has_self_item: bool,
}

impl RsResolveProcessorBase<AnyScopeEntry> for IgnoringSecondaryCSelfProcessor<'_, '_> {
    fn process(&mut self, entry: AnyScopeEntry) -> bool {
        if entry.name() == "Self" {
            if self.has_self_item {
                return false;
            }
            self.has_self_item = true;
        }
        self.original.process(entry)
    }

    fn names(&self) -> Option<&FxHashSet<SmolStr>> {
        self.original.names()
    }
}

/// ```text
/// foo::bar
/// |    |
/// |    path
/// qualifier
/// ```
///
/// `ctx` is `None` only for macro call paths.
fn process_qualified_path_resolve_variants(
    db: &RoverDb,
    ctx: Option<&PathResolutionContext<'_>>,
    is_completion: bool,
    ns: Namespaces,
    qualifier: &PsiNode<RsPath>,
    path: &PsiNode<RsPath>,
    parent: Option<&PsiNode<RsNode>>,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    todo!()
}

fn process_qualified_path_resolve_variants1(
    db: &RoverDb,
    ctx: Option<&PathResolutionContext<'_>>,
    is_completion: bool,
    ns: Namespaces,
    qualifier: &PsiNode<RsPath>,
    resolved_qualifier: &BoundElement<AnyRsElement>,
    path: &PsiNode<RsPath>,
    parent: Option<&PsiNode<RsNode>>,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    todo!()
}

fn process_enum_variants_with_shadowing(
    db: &RoverDb,
    base_ty: &Ty,
    prev_scope: &mut FxHashMap<SmolStr, Namespaces>,
    ns: Namespaces,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    todo!()
}

fn process_enum_variants(
    db: &RoverDb,
    processor: &mut RsResolveProcessor<'_>,
    item: &PsiNode<RsEnumItem>,
    subst: &Substitution,
) -> bool {
    todo!()
}

/// `<T as Trait>::Item` or `<T>::Item`.
fn process_explicit_type_qualified_path_resolve_variants(
    db: &RoverDb,
    ctx: &PathResolutionContext<'_>,
    ns: Namespaces,
    type_qual: &PsiNode<RsTypeQual>,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    todo!()
}

fn process_self_super_crate(
    db: &RoverDb,
    ns: Namespaces,
    ctx: &PathResolutionContext<'_>,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    todo!()
}

fn process_macro_dollar_crate_resolve_variants(
    db: &RoverDb,
    path: &PsiNode<RsPath>,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    todo!()
}

pub trait NameResolutionRsPathExt {
    /// The crate the `$crate` identifier of the path refers to: the crate of the macro the
    /// path is expanded from.
    fn resolve_dollar_crate_identifier(&self, db: &RoverDb) -> Option<CrateRef>;
}

impl NameResolutionRsPathExt for PsiNode<RsPath> {
    fn resolve_dollar_crate_identifier(&self, db: &RoverDb) -> Option<CrateRef> {
        todo!()
    }
}

fn process_type_qualified_path_resolve_variants(
    db: &RoverDb,
    ctx: &PathResolutionContext<'_>,
    processor: &mut RsResolveProcessor<'_>,
    ns: Namespaces,
    base_ty: &Ty,
) -> bool {
    todo!()
}

/// For `Item` in `<T as Trait>::Item;`, processes the members of `Trait`.
fn process_type_as_trait_ufcs_qualified_path_resolve_variants(
    db: &RoverDb,
    ns: Namespaces,
    base_ty: &Ty,
    restricted_traits: &[BoundElement<PsiNode<RsTraitItem>>],
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    todo!()
}

/// `TraitName::foo`.
fn process_trait_relative_path(
    db: &RoverDb,
    base_bound_trait: &BoundElement<PsiNode<RsTraitItem>>,
    ns: Namespaces,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    todo!()
}

fn process_trait_members(
    db: &RoverDb,
    trait_: &PsiNode<RsTraitItem>,
    ns: Namespaces,
    subst: &Substitution,
    self_ty: &Ty,
    source: &TraitImplSource,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    todo!()
}

pub fn process_pat_binding_resolve_variants(
    db: &RoverDb,
    binding: &PsiNode<RsPatBinding>,
    is_completion: bool,
    original_processor: &mut RsResolveProcessor<'_>,
) -> bool {
    todo!()
}

pub fn process_label_resolve_variants(
    db: &RoverDb,
    label: &PsiNode<RsLabel>,
    processor: &mut RsResolveProcessor<'_>,
    process_beyond_label_barriers: bool,
) -> bool {
    todo!()
}

/// Whether labels can't be referenced across `scope`: closures, functions, constants, and
/// async or const blocks.
fn is_label_barrier(db: &RoverDb, scope: &PsiNode<RsNode>) -> bool {
    todo!()
}

pub fn resolve_label_reference(
    db: &RoverDb,
    element: &PsiNode<RsLabel>,
    process_beyond_label_barriers: bool,
) -> Vec<AnyRsElement> {
    todo!()
}

pub fn process_lifetime_resolve_variants(
    db: &RoverDb,
    lifetime: &PsiNode<RsLifetime>,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    todo!()
}

/// Calls `original_processor` on the local variables visible at `place`.
pub fn process_local_variables(
    db: &RoverDb,
    place: &impl RsElement,
    original_processor: impl FnMut(PsiNode<RsPatBinding>),
) {
    todo!()
}

/// Resolves an absolute path like `std::iter::Iterator` in `workspace`. `is_std` restricts
/// the package to the standard library (`Some(true)`) or to other packages (`Some(false)`).
pub fn resolve_string_path(
    db: &RoverDb,
    path: &str,
    workspace: &CargoWorkspace,
    is_std: Option<bool>,
) -> Option<(AnyRsNamedElement, Package)> {
    todo!()
}

/// `crate_name::mod1::mod2` -> `(crate_name, mod1::mod2)`.
pub fn split_absolute_path(path: &str) -> Option<(&str, &str)> {
    debug_assert!(!path.starts_with("::"));
    path.split_once("::")
}

pub fn process_macro_reference_variants(
    db: &RoverDb,
    ref_: &PsiNode<RsMacroReference>,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    todo!()
}

pub fn process_proc_macro_resolve_variants(
    db: &RoverDb,
    path: &PsiNode<RsPath>,
    original_processor: &mut RsResolveProcessor<'_>,
    is_completion: bool,
) -> bool {
    todo!()
}

pub fn process_derive_trait_resolve_variants(
    db: &RoverDb,
    element: &PsiNode<RsPath>,
    trait_name: &str,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    todo!()
}

pub fn process_binary_op_variants(
    db: &RoverDb,
    element: &PsiNode<RsBinaryOp>,
    operator: AnyOverloadableBinaryOperator,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    todo!()
}

pub fn process_assoc_type_variants_rs_assoc_type_binding(
    db: &RoverDb,
    element: &PsiNode<RsAssocTypeBinding>,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    todo!()
}

pub fn process_assoc_type_variants_rs_trait_item(
    db: &RoverDb,
    trait_: &PsiNode<RsTraitItem>,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    todo!()
}

pub fn process_macro_call_path_resolve_variants(
    db: &RoverDb,
    path: &PsiNode<RsPath>,
    is_completion: bool,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    todo!()
}

fn process_macros_exported_by_crate_path(
    db: &RoverDb,
    context: &AnyRsElement,
    crate_name: &PsiNode<RsPath>,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    todo!()
}

fn process_macros_exported_by_crate(
    db: &RoverDb,
    crate_root: &RsFile,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    todo!()
}

pub fn process_macro_call_variants_in_scope(
    db: &RoverDb,
    path: &PsiNode<RsPath>,
    ignore_legacy_macros: bool,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    todo!()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MacroResolveResult {
    result: bool,
    used_new_resolve: bool,
}

impl MacroResolveResult {
    const TRUE: MacroResolveResult = MacroResolveResult::new(true, false);
    const FALSE: MacroResolveResult = MacroResolveResult::new(false, false);

    const fn new(result: bool, used_new_resolve: bool) -> MacroResolveResult {
        MacroResolveResult {
            result,
            used_new_resolve,
        }
    }
}

/// Resolves macro calls by walking the macro definitions and imports preceding the call in
/// lexical order.
struct MacroResolver<'a, 'p> {
    db: &'a RoverDb,
    processor: &'a mut RsResolveProcessor<'p>,
    path: PsiNode<RsPath>,
    visitor: MacroResolvingVisitor,
}

impl<'a, 'p> MacroResolver<'a, 'p> {
    fn process_macros_in_lexical_order_upward_from(
        db: &'a RoverDb,
        path: &PsiNode<RsPath>,
        ignore_legacy_macros: bool,
        processor: &'a mut RsResolveProcessor<'p>,
    ) -> MacroResolveResult {
        let mut resolver = MacroResolver {
            db,
            processor,
            path: path.clone(),
            visitor: MacroResolvingVisitor::new(true, ignore_legacy_macros),
        };
        resolver.process_macros_in_lexical_order_upward(path.upcast())
    }

    fn process_macros_in_lexical_order_upward(
        &mut self,
        start_element: PsiNode<RsNode>,
    ) -> MacroResolveResult {
        todo!()
    }

    /// Processes the left siblings of the element, then the left siblings of the parent
    /// (without the parent itself) and so on until the root (file), then goes up to the module
    /// declaration of the file (`mod foo;`) and processes its siblings, and so on until the
    /// crate root.
    fn process_scopes_in_lexical_order_upward(
        &mut self,
        start_element: PsiNode<RsNode>,
    ) -> MacroResolveResult {
        todo!()
    }

    fn psi_based_process_scopes_in_lexical_order_upward(
        &mut self,
        element: PsiNode<RsNode>,
    ) -> MacroResolveResult {
        todo!()
    }

    fn stub_based_process_scopes_in_lexical_order_upward(
        &mut self,
        element: StubRef,
    ) -> MacroResolveResult {
        todo!()
    }

    /// Macros often invoke themselves recursively. If the expansion of `foo` contains a `foo`
    /// macro call, it is the same macro as the calling one, whose resolve result is already
    /// cached, so the result is taken from the cache directly.
    fn process_expanded_from(&mut self, expanded_from: &PsiNode<RsMacroCall>) -> bool {
        todo!()
    }

    /// Uses the new resolve if `element` is a top-level item or expanded from a top-level
    /// macro call.
    fn try_process_all_macros_using_new_resolve(
        &mut self,
        element: &PsiNode<RsNode>,
    ) -> Option<MacroResolveResult> {
        todo!()
    }

    fn process_remained_exported_macros(&mut self) -> bool {
        todo!()
    }
}

/// Collects the `macro_rules!` macros visible after an item: the macro itself, the macros of
/// `#[macro_use]` modules and crates; remembers `use` items and `extern crate`s that can
/// import macros.
struct MacroResolvingVisitor {
    reverse: bool,
    ignore_legacy_macros: bool,
    exporting_macros_crates: FxHashMap<SmolStr, AnyRsMod>,
    use_items: Vec<PsiNode<RsUseItem>>,
    visitor_result: bool,
}

impl MacroResolvingVisitor {
    fn new(reverse: bool, ignore_legacy_macros: bool) -> MacroResolvingVisitor {
        MacroResolvingVisitor {
            reverse,
            ignore_legacy_macros,
            exporting_macros_crates: FxHashMap::default(),
            use_items: Vec::new(),
            visitor_result: false,
        }
    }

    fn process_macros(
        &mut self,
        db: &RoverDb,
        item: &PsiNode<RsNode>,
        processor: &mut dyn FnMut(AnyRsNamedElement) -> bool,
    ) -> bool {
        todo!()
    }

    fn visit_macro(
        &mut self,
        db: &RoverDb,
        item: &PsiNode<RsMacro>,
        processor: &mut dyn FnMut(AnyRsNamedElement) -> bool,
    ) {
        todo!()
    }

    fn visit_mod_item(
        &mut self,
        db: &RoverDb,
        item: &PsiNode<RsModItem>,
        processor: &mut dyn FnMut(AnyRsNamedElement) -> bool,
    ) {
        todo!()
    }

    fn visit_mod_decl_item(
        &mut self,
        db: &RoverDb,
        item: &PsiNode<RsModDeclItem>,
        processor: &mut dyn FnMut(AnyRsNamedElement) -> bool,
    ) {
        todo!()
    }

    fn visit_extern_crate_item(
        &mut self,
        db: &RoverDb,
        item: &PsiNode<RsExternCrateItem>,
        processor: &mut dyn FnMut(AnyRsNamedElement) -> bool,
    ) {
        todo!()
    }

    fn visit_use_item(&mut self, item: &PsiNode<RsUseItem>) {
        self.use_items.push(item.clone());
    }

    /// The legacy macros visible at the end of `scope`, cached until the next structure change.
    fn visible_macros(db: &RoverDb, scope: &AnyRsItemsOwner) -> Arc<Vec<AnyRsNamedElement>> {
        todo!()
    }

    fn process_all(
        elements: &[AnyRsNamedElement],
        processor: &mut dyn FnMut(AnyRsNamedElement) -> bool,
    ) -> bool {
        elements.iter().any(|it| processor(it.clone()))
    }
}

fn exported_macros(db: &RoverDb, scope: &RsFile) -> Vec<AnyRsNamedElement> {
    todo!()
}

/// Scope entries are needed because custom derive procedural macros definitions have a name
/// different from the name of the defined macro:
///
/// ```rust,ignore
/// #[proc_macro_derive(ProcMacroName)]
/// pub fn example_proc_macro(item: TokenStream) -> TokenStream { item }
/// ```
///
/// The definition function is named `example_proc_macro`, but the defined macro is named
/// `ProcMacroName`.
fn exported_macros_as_scope_entries(db: &RoverDb, scope: &RsFile) -> Arc<Vec<AnyScopeEntry>> {
    todo!()
}

fn exported_macros_internal(db: &RoverDb, scope: &RsFile) -> Vec<AnyScopeEntry> {
    todo!()
}

fn as_proc_macro_definition(db: &RoverDb, item: &PsiNode<RsFunction>) -> Option<AnyScopeEntry> {
    todo!()
}

fn to_scope_entries(db: &RoverDb, macros: &[PsiNode<RsMacro>]) -> Vec<AnyScopeEntry> {
    todo!()
}

/// The macros re-exported from the extern crate via the `#[macro_reexport]` attribute, or
/// `None` if the item doesn't have the attribute.
fn reexported_macros(
    db: &RoverDb,
    item: &PsiNode<RsExternCrateItem>,
) -> Option<Vec<PsiNode<RsMacro>>> {
    todo!()
}

/// Path resolution isn't performed during macro resolve (it can recursively perform macro
/// resolve and so be slow and incorrect). A macro is assumed to be imported only by a
/// 2-segment path (`foo::bar`), where the first segment is the name of the crate (maybe
/// aliased) and the second segment is the name of the macro.
fn collect_macros_imported_with_use_item(
    db: &RoverDb,
    use_item: &PsiNode<RsUseItem>,
    exporting_macros_crates: &FxHashMap<SmolStr, AnyRsMod>,
) -> Vec<AnyScopeEntry> {
    todo!()
}

/// A path of 2 segments `foo::bar`. For a wildcard `foo::*` path `right_segment` is `None`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct TwoSegmentPath {
    left_segment: PsiNode<RsPath>,
    right_segment: Option<SmolStr>,
}

/// For `use foo::{bar, baz::quux, spam::{eggs}}` returns only `[foo::bar]`.
fn collect_two_segment_paths(
    db: &RoverDb,
    root_speck: &PsiNode<RsUseSpeck>,
) -> Vec<TwoSegmentPath> {
    todo!()
}

fn process_field_declarations(
    db: &RoverDb,
    struct_: &AnyRsFieldsOwner,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    todo!()
}

fn process_method_declarations_with_deref(
    db: &RoverDb,
    lookup: &ImplLookup<'_>,
    receiver: &Ty,
    context: &AnyRsElement,
    processor: &mut RsMethodResolveProcessor<'_>,
) -> bool {
    todo!()
}

fn process_associated_items(
    db: &RoverDb,
    lookup: &ImplLookup<'_>,
    type_: &Ty,
    ns: Namespaces,
    context: &AnyRsElement,
    processor: &mut dyn RsResolveProcessorBase<AssocItemScopeEntry>,
) -> bool {
    todo!()
}

fn assoc_members_ns_filter(ns: Namespaces) -> Option<fn(&AnyRsAbstractable) -> bool> {
    todo!()
}

fn assoc_member_namespaces(member: &AnyRsAbstractable) -> Namespaces {
    todo!()
}

/// The members named one of `names`, or all members if `names` is `None` or empty.
fn entries_with_names<'a>(
    members: &'a MembersByName,
    names: Option<&FxHashSet<SmolStr>>,
) -> Vec<(&'a SmolStr, &'a AnyRsAbstractable)> {
    todo!()
}

fn process_associated_items_with_self_subst(
    db: &RoverDb,
    lookup: &ImplLookup<'_>,
    context: &AnyRsElement,
    type_: &Ty,
    ns: Namespaces,
    self_subst: &Substitution,
    processor: &mut dyn RsResolveProcessorBase<AssocItemScopeEntry>,
) -> bool {
    todo!()
}

/// Processes the declarations of `scope` visible from its child `came_from`.
fn process_lexical_declarations(
    db: &RoverDb,
    scope: &AnyRsElement,
    came_from: &PsiNode<RsNode>,
    ns: Namespaces,
    hygiene_filter: &dyn Fn(&PsiNode<RsPatBinding>) -> bool,
    ipm: ItemProcessingMode,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    todo!()
}

/// Processes the bindings of `pattern`. Several bindings of a single (or-)pattern may have
/// the same name, but they all must bind the same variables, so only the first one is
/// processed.
fn process_pattern(
    db: &RoverDb,
    pattern: &PsiNode<RsPat>,
    came_from: &PsiNode<RsNode>,
    ns: Namespaces,
    hygiene_filter: &dyn Fn(&PsiNode<RsPatBinding>) -> bool,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    todo!()
}

/// Processes the bindings of the `let` expressions of a condition chain.
fn process_let_exprs(
    db: &RoverDb,
    expr: Option<&PsiNode<RsExpr>>,
    came_from: &PsiNode<RsNode>,
    ns: Namespaces,
    hygiene_filter: &dyn Fn(&PsiNode<RsPatBinding>) -> bool,
    processor: &mut RsResolveProcessor<'_>,
    prev_scope: &mut FxHashMap<SmolStr, Namespaces>,
) -> bool {
    todo!()
}

pub fn process_nested_scopes_upwards(
    db: &RoverDb,
    scope_start: &impl RsElement,
    ns: Namespaces,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    process_nested_scopes_upwards_with_ctx(db, scope_start, ns, None, processor)
}

/// Processes the declarations of the scopes enclosing `scope_start` up to the containing
/// module, then the items of the module and of the prelude. `ctx` provides the already
/// computed mod info of the containing module.
pub fn process_nested_scopes_upwards_with_ctx(
    db: &RoverDb,
    scope_start: &impl RsElement,
    ns: Namespaces,
    ctx: Option<&PathResolutionContext<'_>>,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    todo!()
}

/// The main part of the [hygiene](https://rustc-dev-guide.rust-lang.org/macro-expansion.html#hygiene)
/// implementation: a binding is visible from `anchor` only if both come from the same macro
/// expansion (or both don't come from macros).
fn make_hygiene_filter<'a>(
    db: &'a RoverDb,
    anchor: &PsiNode<RsNode>,
) -> Box<dyn Fn(&PsiNode<RsPatBinding>) -> bool + 'a> {
    todo!()
}

fn unwrap_code_fragments(db: &RoverDb, file: &RsFileBase) -> RsFileBase {
    todo!()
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
    processor: impl FnMut(PsiNode<RsUseSpeck>),
) {
    todo!()
}

pub fn find_prelude(db: &RoverDb, element: &impl RsElement) -> Option<AnyRsMod> {
    todo!()
}

fn find_prelude_using_mod_info(db: &RoverDb, info: &RsModInfo) -> Option<RsModInfo> {
    todo!()
}

/// The implicit extern crate from stdlib: `std`, or `core` for `#![no_std]` crates.
fn implicit_stdlib_crate(db: &RoverDb, scope: &RsFile) -> Option<ImplicitStdlibCrate> {
    todo!()
}

/// Calls `processor` on the contexts of `start` (with the child they are reached from), up to
/// and including the first one accepted by `stop_after`. Unless `stop_at_file_boundary`, goes
/// from files to their parent modules.
fn walk_up(
    db: &RoverDb,
    start: &PsiNode<RsNode>,
    stop_after: impl Fn(&AnyRsElement) -> bool,
    stop_at_file_boundary: bool,
    processor: impl FnMut(&PsiNode<RsNode>, &AnyRsElement) -> bool,
) -> bool {
    todo!()
}

/// Whether private imports of `resolved_path` are visible through `path`: for `crate::`
/// paths to the modules containing the path, and for `self::`/`super::` chains.
pub fn with_private_imports(
    db: &RoverDb,
    path: &PsiNode<RsPath>,
    resolved_path: &AnyRsElement,
) -> bool {
    todo!()
}

fn is_super_chain(db: &RoverDb, path: &PsiNode<RsPath>) -> bool {
    todo!()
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
