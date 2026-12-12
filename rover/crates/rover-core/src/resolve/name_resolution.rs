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

const EXPORTED_MACROS: CacheNs = CacheNs::new("EXPORTED_KEY");
const VISIBLE_MACROS: CacheNs = CacheNs::new("VISIBLE_MACROS");

pub fn process_dot_expr_resolve_variants(
    db: &RoverDb,
    lookup: &ImplLookup<'_>,
    receiver_type: &Ty,
    context: &AnyRsElement,
    processor: &mut dyn RsResolveProcessorBase<AnyDotExprResolveVariant>,
) -> bool {
    let mut field_processor =
        processor.wrap_with_mapper(|it: FieldResolveVariant| AnyDotExprResolveVariant::from(it));
    if process_field_expr_resolve_variants(db, lookup, receiver_type, &mut field_processor) {
        return true;
    }
    let mut method_processor =
        processor.wrap_with_mapper(|it: MethodResolveVariant| AnyDotExprResolveVariant::from(it));
    process_method_declarations_with_deref(
        db,
        lookup,
        receiver_type,
        context,
        &mut method_processor,
    )
}

pub fn process_field_expr_resolve_variants(
    db: &RoverDb,
    lookup: &ImplLookup<'_>,
    receiver_type: &Ty,
    original_processor: &mut dyn RsResolveProcessorBase<FieldResolveVariant>,
) -> bool {
    let mut autoderef = lookup.coercion_sequence(receiver_type.clone());
    while let Some(ty) = autoderef.next() {
        let TyKind::Adt(adt) = ty.kind() else {
            continue;
        };
        let AnyRsStructOrEnumItemElement::StructItem(struct_) = &adt.item else {
            continue;
        };
        let autoderef = &autoderef;
        let mut processor =
            original_processor.wrap_with_mapper(|it: AnyScopeEntry| FieldResolveVariant {
                name: SmolStr::new(it.name()),
                element: it.element(),
                self_ty: ty.clone(),
                deref_steps: autoderef.steps(),
                obligations: autoderef.obligations(),
            });
        if process_field_declarations(db, &struct_.clone().into(), &mut processor) {
            return true;
        }
    }
    false
}

pub fn process_struct_literal_field_resolve_variants(
    db: &RoverDb,
    field: &PsiNode<RsStructLiteralField>,
    is_completion: bool,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    let resolved = field
        .parent_struct_literal(db)
        .path(db)
        .and_then(|path| path.reference(db))
        .and_then(|reference| reference.deep_resolve(db))
        .and_then(|it| AnyRsFieldsOwner::from_psi_node(it.psi()));
    if let Some(resolved) = resolved
        && process_field_declarations(db, &resolved, processor)
    {
        return true;
    }
    if !is_completion && field.syntax_node(db).expr().is_none() {
        process_nested_scopes_upwards(db, field, VALUES, processor);
    }
    false
}

pub fn process_struct_pattern_field_resolve_variants(
    db: &RoverDb,
    field: &PsiNode<RsPatFieldFull>,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    let resolved = field
        .parent_struct_pattern(db)
        .syntax_node(db)
        .path()
        .map(PsiNode::new)
        .and_then(|path| path.reference(db))
        .and_then(|reference| reference.deep_resolve(db));
    let Some(resolved_struct) = resolved.and_then(|it| AnyRsFieldsOwner::from_psi_node(it.psi()))
    else {
        return false;
    };
    process_field_declarations(db, &resolved_struct, processor)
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
    let Some(containing_mod) = mod_decl.containing_mod(db) else {
        return false;
    };
    let Some(contextual_file) = mod_decl.contextual_file(db) else {
        return false;
    };
    let owned_directory = containing_mod.get_owned_directory(db, false);
    let original_file = contextual_file
        .original_file(db)
        .as_file()
        .and_then(RsFile::file_id);
    let contextual_rs_file = contextual_file.as_file();
    let in_mod_rs = contextual_rs_file.is_some_and(|file| file.is_mod_rs_file(db));
    let in_crate_root = OnceCell::new();
    let vfs = db.vfs();
    let rust_file = |file_id| RsFile::from_file_id(db, file_id).map(AnyRsElement::from);

    if let Some(explicit_path) = mod_decl.path_attribute(db) {
        // An explicit path is relative to the owned directory when the module is declared
        // in an inline module, and to the directory of the declaring file otherwise.
        let dir = if matches!(containing_mod, AnyRsMod::File(_)) {
            contextual_rs_file
                .and_then(|file| file.path(db))
                .and_then(|path| path.parent())
        } else {
            owned_directory.clone()
        };
        let Some(dir) = dir.and_then(|dir| vfs.find_file(&dir)) else {
            return false;
        };
        let Some(file) = dir.find_file_by_relative_path(&explicit_path.replace('\\', "/")) else {
            return false;
        };
        let Some(mod_) = RsFile::from_file_id(db, file.file_id()) else {
            return false;
        };
        let Some(name) = mod_decl.name(db) else {
            return false;
        };
        return processor.process_simple(&name, TYPES, mod_);
    }
    let Some(owned_directory) = owned_directory.and_then(|dir| vfs.find_file(&dir)) else {
        return false;
    };
    if mod_decl.is_local(db) {
        return false;
    }
    let Some(mod_decl_name) = mod_decl.reference_name(db) else {
        return false;
    };

    let file_name = |raw_name: &str| -> SmolStr {
        let file_name = name_without_extension(raw_name);
        // Handle case-insensitive file systems.
        if mod_decl_name.eq_ignore_ascii_case(file_name) {
            mod_decl_name.clone()
        } else {
            SmolStr::new(file_name)
        }
    };

    let (dirs, files): (Vec<_>, Vec<_>) = owned_directory
        .children()
        .into_iter()
        .partition(|it| it.is_directory());

    for file in &files {
        let raw_file_name = file.name();
        if Some(file.file_id()) == original_file || raw_file_name == MOD_RS_FILE {
            continue;
        }
        if processor.lazy(&file_name(&raw_file_name), TYPES, || {
            rust_file(file.file_id())
        }) {
            return true;
        }
    }

    for dir in &dirs {
        if let Some(mod_) = dir.find_child(MOD_RS_FILE)
            && processor.lazy(&dir.name(), TYPES, || rust_file(mod_.file_id()))
        {
            return true;
        }

        // Possible module files in subdirectories are not searched if the module declaration
        // is located in `mod.rs`.
        if in_mod_rs {
            NameResolutionTestmarks::MOD_RS_FILE.hit();
            continue;
        }

        // A submodule file of the crate root (e.g. `mod foo;` in `src/main.rs`) can be
        // located in the same directory as the parent module (`src/foo.rs`) or in `mod.rs` of
        // a subdirectory of the crate root directory (`src/foo/mod.rs`). Both cases are
        // handled above.
        if *in_crate_root.get_or_init(|| containing_mod.is_crate_root(db)) {
            NameResolutionTestmarks::CRATE_ROOT_MODULE.hit();
            continue;
        }

        if containing_mod.mod_name(db).as_deref() == Some(dir.name().as_str()) {
            for file in dir.children() {
                if file.is_directory() {
                    continue;
                }
                let raw_file_name = file.name();
                if raw_file_name == MOD_RS_FILE {
                    continue;
                }
                if processor.lazy(&file_name(&raw_file_name), TYPES, || {
                    rust_file(file.file_id())
                }) {
                    return true;
                }
            }
        }
    }

    false
}

/// IntelliJ's `FileUtil.getNameWithoutExtension`.
fn name_without_extension(name: &str) -> &str {
    name.rfind('.').map_or(name, |index| &name[..index])
}

/// The variants of [`process_extern_crate_resolve_variants`] plus all renamings
/// `extern crate name as alias;`, see
/// <https://doc.rust-lang.org/reference/names/preludes.html#extern-prelude>
pub fn process_extern_prelude_resolve_variants(
    db: &RoverDb,
    ctx: &PathResolutionContext<'_>,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    let Some(info) = ctx.containing_mod_info() else {
        return false;
    };
    let entries = info
        .def_map
        .extern_prelude
        .read()
        .entries_with_names(processor.names());
    for (name, extern_crate) in entries {
        let Some(extern_crate_root) = info
            .def_map
            .get_def_map(extern_crate)
            .and_then(|def_map| def_map.root_as_rs_mod(db))
        else {
            continue;
        };
        if processor.process_simple(&name, TYPES, extern_crate_root) {
            return true;
        }
    }
    false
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
    let crate_ = element.containing_crate(db);

    if with_self && processor.lazy("self", TYPES, || crate_.root_mod(db).map(Into::into)) {
        return true;
    }

    let mut explicit_deps_first = crate_.dependencies_with_cyclic();
    explicit_deps_first.sort_by_key(|it| match it.crate_.origin() {
        PackageOrigin::Workspace | PackageOrigin::Dependency => 0,
        PackageOrigin::Stdlib | PackageOrigin::StdlibDependency => 1,
    });

    let mut visited_deps = FxHashSet::default();
    for dependency in &explicit_deps_first {
        let dependency_crate = &dependency.crate_;
        let origin = dependency_crate.origin();
        let is_dependency_or_workspace =
            matches!(origin, PackageOrigin::Dependency | PackageOrigin::Workspace);
        if is_completion && !is_dependency_or_workspace {
            continue;
        }
        if origin == PackageOrigin::Stdlib && visited_deps.contains(&dependency.norm_name) {
            continue;
        }
        visited_deps.insert(dependency.norm_name.clone());

        let found = processor.lazy(&dependency.norm_name, TYPES, || {
            dependency_crate
                .root_mod_file()
                .and_then(|file_id| RsFile::from_file_id(db, file_id))
                .map(Into::into)
        });
        if found {
            return true;
        }
    }
    false
}

/// The root of the crate named by the single-segment `path`: a dependency, `crate` or the
/// crate `$crate` refers to.
pub fn find_dependency_crate_by_name_path(
    db: &RoverDb,
    context: &impl RsElement,
    path: &PsiNode<RsPath>,
) -> Option<RsFile> {
    let reference_name = path.reference_name(db)?;
    match reference_name.as_str() {
        MACRO_DOLLAR_CRATE_IDENTIFIER => path.resolve_dollar_crate_identifier(db)?.root_mod(db),
        "crate" => match context.crate_root(db)? {
            AnyRsMod::File(file) => Some(RsFile::new(file)),
            AnyRsMod::ModItem(_) => None,
        },
        name => find_dependency_crate_by_name(db, context, name),
    }
}

pub fn find_dependency_crate_by_name(
    db: &RoverDb,
    context: &impl RsElement,
    name: &str,
) -> Option<RsFile> {
    pick_first_resolve_variant(db, Some(name), |it| {
        process_extern_crate_resolve_variants(db, context, false, it)
    })
    .and_then(|it| RsFile::from_psi_node(it.psi()))
}

pub fn process_path_resolve_variants(
    db: &RoverDb,
    lookup: Option<&ImplLookup<'_>>,
    path: &PsiNode<RsPath>,
    is_completion: bool,
    process_assoc_items: bool,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    let context = AnyRsElement::from(path.clone());
    match lookup {
        Some(lookup) => {
            let ctx = PathResolutionContext::new(
                lookup.db(),
                context,
                is_completion,
                process_assoc_items,
                Some(lookup.clone()),
            );
            let path_kind = ctx.classify_path(path);
            process_path_resolve_variants_path_resolution_context(db, &ctx, &path_kind, processor)
        }
        None => {
            let ctx =
                PathResolutionContext::new(db, context, is_completion, process_assoc_items, None);
            let path_kind = ctx.classify_path(path);
            process_path_resolve_variants_path_resolution_context(db, &ctx, &path_kind, processor)
        }
    }
}

pub fn process_path_resolve_variants_path_resolution_context(
    db: &RoverDb,
    ctx: &PathResolutionContext<'_>,
    path_kind: &RsPathResolveKind,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    match path_kind {
        RsPathResolveKind::UnqualifiedPath { ns } => {
            if process_self_super_crate(db, *ns, ctx, processor) {
                return true;
            }
            process_nested_scopes_upwards_with_ctx(
                db,
                &ctx.context,
                *ns,
                Some(ctx),
                &mut with_ignoring_secondary_c_self(processor),
            )
        }
        RsPathResolveKind::QualifiedPath {
            path,
            ns,
            qualifier,
            parent,
        } => process_qualified_path_resolve_variants(
            db,
            Some(ctx),
            ctx.is_completion,
            *ns,
            qualifier,
            path,
            parent.as_ref(),
            processor,
        ),
        RsPathResolveKind::ExplicitTypeQualifiedPath { ns, type_qual } => {
            process_explicit_type_qualified_path_resolve_variants(
                db, ctx, *ns, type_qual, processor,
            )
        }
        RsPathResolveKind::MacroDollarCrateIdentifier { path } => {
            process_macro_dollar_crate_resolve_variants(db, path, processor)
        }
        RsPathResolveKind::CrateRelativePath {
            ns,
            has_colon_colon,
            ..
        } => {
            if !has_colon_colon && process_self_super_crate(db, *ns, ctx, processor) {
                return true;
            }
            match &ctx.crate_root {
                Some(crate_root) => {
                    process_item_declarations_in_mod(db, crate_root, *ns, processor, true)
                }
                None => false,
            }
        }
        RsPathResolveKind::ExternCratePath => {
            process_extern_prelude_resolve_variants(db, ctx, processor)
        }
        RsPathResolveKind::AssocTypeBindingPath { parent } => {
            process_assoc_type_variants_rs_assoc_type_binding(db, parent, processor)
        }
    }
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

fn is_use_speck(parent: Option<&PsiNode<RsNode>>) -> bool {
    parent.is_some_and(|it| it.kind() == SyntaxKind::USE_SPECK)
}

/// ```text
/// foo::bar
/// |    |
/// |    path
/// qualifier
/// ```
///
/// `ctx` is `None` only for macro call paths.
#[allow(clippy::too_many_arguments)]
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
    let resolved_qualifier = qualifier
        .reference(db)
        .and_then(|reference| reference.advanced_resolve(db));
    let primitive_type = TyPrimitive::from_path(db, qualifier, false, None);

    let mut prev_scope = FxHashMap::default();

    if let Some(resolved_qualifier) = &resolved_qualifier {
        let result = if primitive_type.is_some() {
            let mut seen = Vec::new();
            let result = {
                let mut shadowing_processor =
                    processor.wrap_with_before_processing_handler(|e: &AnyScopeEntry| {
                        seen.push((SmolStr::new(e.name()), e.namespaces()));
                    });
                process_qualified_path_resolve_variants1(
                    db,
                    ctx,
                    is_completion,
                    ns,
                    qualifier,
                    resolved_qualifier,
                    path,
                    parent,
                    &mut shadowing_processor,
                )
            };
            for (name, namespaces) in seen {
                if processor.accepts_name(&name) {
                    prev_scope.insert(name, namespaces);
                }
            }
            result
        } else {
            process_qualified_path_resolve_variants1(
                db,
                ctx,
                is_completion,
                ns,
                qualifier,
                resolved_qualifier,
                path,
                parent,
                processor,
            )
        };
        if result {
            return true;
        }
    }

    // `ctx` is `None` only for macro call paths, so processing associated members makes no
    // sense then.
    if let (Some(primitive_type), Some(ctx)) = (primitive_type, ctx) {
        let base_ty = primitive_type.to_ty();
        let result = process_with_shadowing(&prev_scope, ns, processor, |shadowing_processor| {
            process_type_qualified_path_resolve_variants(db, ctx, shadowing_processor, ns, &base_ty)
        });
        if result {
            return true;
        }
    }
    false
}

#[allow(clippy::too_many_arguments)]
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
    let base = &resolved_qualifier.element;
    let subst = &resolved_qualifier.subst;
    let parent_is_use_speck = is_use_speck(parent);

    if parent_is_use_speck && path.path(db).is_none() {
        NameResolutionTestmarks::SELF_IN_GROUP.hit();
        if processor.process_simple("self", TYPES, base.clone()) {
            return true;
        }
    }

    let base_mod = base.cast::<AnyRsMod>();
    if let Some(base_mod) = &base_mod {
        let result = processor.lazy("super", TYPES, || {
            // `super` is allowed only after `self` and `super`, so it is suggested in
            // completion only when it produces a valid path.
            if !is_completion || is_super_chain(db, qualifier) {
                base_mod.super_(db).map(Into::into)
            } else {
                None
            }
        });
        if result {
            return true;
        }

        if ns.contains(MACROS)
            && process_macros(
                db,
                &AnyRsItemsOwner::from(base_mod.clone()),
                processor,
                path,
            )
        {
            return true;
        }

        // Proc macro crates are not allowed to export anything but procedural macros, and
        // all possible macro exports are collected above. However, all items are allowed
        // when resolving inside the proc macro crate itself.
        let containing_crate = match ctx {
            Some(ctx) => ctx.containing_mod().containing_crate(db),
            None => match path.containing_mod(db) {
                Some(containing_mod) => containing_mod.containing_crate(db),
                None => path.containing_crate(db),
            },
        };
        let base_mod_containing_crate = base_mod.containing_crate(db);
        let resolve_between_different_targets = base_mod_containing_crate != containing_crate;
        if resolve_between_different_targets && base_mod_containing_crate.kind().is_proc_macro() {
            return false;
        }
    }

    // `ctx` is `None` only for macro call paths, so processing anything but macros makes no
    // sense then.
    let Some(ctx) = ctx else {
        return false;
    };

    let mut prev_scope = FxHashMap::default();

    // Procedural macro definitions are functions, so they would be added twice (once as
    // macros, and once as items). To avoid this, `MACROS` is excluded from the namespaces.
    let ns_without_macros = ns.difference(MACROS);
    let result1 = process_with_shadowing_and_update_scope(
        &mut prev_scope,
        ns_without_macros,
        processor,
        |it| {
            if parent_is_use_speck
                && let Some(enum_) = base.cast::<PsiNode<RsEnumItem>>()
                && process_enum_variants(db, it, &enum_, &Substitution::empty())
            {
                return true;
            }
            match &base_mod {
                Some(base_mod) => process_item_declarations_in_mod(
                    db,
                    base_mod,
                    ns_without_macros,
                    it,
                    with_private_imports(db, qualifier, base),
                ),
                None => false,
            }
        },
    );
    if result1 {
        return true;
    }

    let base_trait = base.cast::<PsiNode<RsTraitItem>>();
    if let Some(base_trait) = base_trait
        .clone()
        .filter(|_| !parent_is_use_speck && !qualifier.has_cself(db))
    {
        let bound_trait = BoundElement::with_subst(base_trait, subst.clone());
        if process_trait_relative_path(db, &bound_trait, ns, processor) {
            return true;
        }
    } else if let Some(base_decl) = base
        .cast::<AnyRsTypeDeclarationElement>()
        .filter(|_| !parent_is_use_speck)
    {
        // `Foo::<Bar>::baz`
        let lookup = ctx.impl_lookup();
        let base_impl = base.cast::<PsiNode<nodes::RsImplItem>>();
        let raw_base_ty = if qualifier.has_cself(db) {
            if let Some(impl_) = &base_impl {
                // `impl S { fn foo() { Self::bar() } }`
                impl_
                    .type_reference(db)
                    .map_or_else(Ty::unknown, |it| it.raw_type(db))
            } else if let Some(trait_) = &base_trait {
                Ty::new(TyKind::TypeParameter(TyTypeParameter::self_with_item(
                    AnyRsItemElement::from(trait_.clone()),
                )))
            } else {
                // `struct S([u8; Self::LEN]);`: `Self` of a struct, enum or union definition
                base_decl.declared_type(db)
            }
        } else {
            let generic_decl = base.cast::<AnyRsGenericDeclaration>();
            let real_subst = match generic_decl {
                Some(generic_decl) if qualifier.type_argument_list(db).is_none() => {
                    let type_subst = generic_decl
                        .generics(db)
                        .into_iter()
                        .map(|it| {
                            let origin = Ty::new(TyKind::TypeParameter(it.clone()));
                            let var =
                                Ty::new(TyKind::Infer(TyInfer::TyVar(TyVar::new(Some(origin)))));
                            (it, var)
                        })
                        .collect::<FxIndexMap<_, _>>();
                    let const_subst = generic_decl
                        .const_generics(db)
                        .into_iter()
                        .map(|it| {
                            let origin = Const::new(ConstKind::ConstParameter(it.clone()));
                            let var =
                                Const::new(ConstKind::InferVar(CtInferVar::new(Some(origin))));
                            (it, var)
                        })
                        .collect::<FxIndexMap<_, _>>();
                    subst.substitute_in_values(&Substitution::new(
                        type_subst,
                        FxIndexMap::default(),
                        const_subst,
                    ))
                }
                // If the path contains explicit type arguments `Foo::<_, Bar, _>::baz`, all
                // possible type variables are already substituted (with `_`).
                _ => subst.clone(),
            };
            base_decl.declared_type(db).substitute(&real_subst)
        };
        let base_ty = lookup
            .ctx()
            .normalize_associated_types_in(lookup, &raw_base_ty, 0)
            .value;

        // Self-qualified type paths `Self::Item` inside impl items are restricted to resolve
        // only to members of the current impl or of the implemented trait or its parents.
        let restricted_traits = match &base_impl {
            Some(impl_) if ns.contains(TYPES) && qualifier.has_cself(db) => {
                NameResolutionTestmarks::SELF_RELATED_TYPE_SPECIAL_CASE.hit();
                impl_
                    .implemented_trait(db)
                    .map(|it| it.get_flatten_hierarchy(db, None))
            }
            _ => None,
        };

        if process_enum_variants_with_shadowing(db, &base_ty, &mut prev_scope, ns, processor) {
            return true;
        }

        if !ctx.process_assoc_items {
            return false;
        }

        let result2 =
            process_with_shadowing(&prev_scope, ns, processor, |it| match &restricted_traits {
                Some(restricted_traits) => {
                    process_type_as_trait_ufcs_qualified_path_resolve_variants(
                        db,
                        ns,
                        &base_ty,
                        restricted_traits,
                        it,
                    )
                }
                None => process_type_qualified_path_resolve_variants(db, ctx, it, ns, &base_ty),
            });
        if result2 {
            return true;
        }
    }
    false
}

fn process_enum_variants_with_shadowing(
    db: &RoverDb,
    base_ty: &Ty,
    prev_scope: &mut FxHashMap<SmolStr, Namespaces>,
    ns: Namespaces,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    let TyKind::Adt(adt) = base_ty.kind() else {
        return false;
    };
    let AnyRsStructOrEnumItemElement::EnumItem(item) = &adt.item else {
        return false;
    };
    let subst = adt.type_parameter_values(db);
    process_with_shadowing_and_update_scope(prev_scope, ns, processor, |it| {
        process_enum_variants(db, it, item, &subst)
    })
}

fn process_enum_variants(
    db: &RoverDb,
    processor: &mut RsResolveProcessor<'_>,
    item: &PsiNode<RsEnumItem>,
    subst: &Substitution,
) -> bool {
    let variants = item
        .variants(db)
        .into_iter()
        .map(AnyRsNamedElement::from)
        .collect::<Vec<_>>();
    process_all_with_subst(db, &variants, subst, ENUM_VARIANT_NS, processor)
}

/// `<T as Trait>::Item` or `<T>::Item`.
fn process_explicit_type_qualified_path_resolve_variants(
    db: &RoverDb,
    ctx: &PathResolutionContext<'_>,
    ns: Namespaces,
    type_qual: &PsiNode<RsTypeQual>,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    // Resolving to the original elements fixes completion of associated types in the explicit
    // UFCS form.
    let trait_ = type_qual
        .trait_ref(db)
        .and_then(|it| it.resolve_to_bound_trait(db))
        .map(|it| BoundElement::with_subst(original_or_self(db, &it.element), it.subst));
    let raw_base_ty = type_qual
        .type_reference(db)
        .map_or_else(Ty::unknown, |it| it.raw_type(db));
    match trait_ {
        Some(trait_) => process_type_as_trait_ufcs_qualified_path_resolve_variants(
            db,
            ns,
            &raw_base_ty,
            &[trait_],
            processor,
        ),
        None => {
            let lookup = ctx.impl_lookup();
            let base_ty = lookup
                .ctx()
                .normalize_associated_types_in(lookup, &raw_base_ty, 0)
                .value;
            let mut prev_scope = FxHashMap::default();
            if process_enum_variants_with_shadowing(db, &base_ty, &mut prev_scope, ns, processor) {
                return true;
            }
            process_with_shadowing(&prev_scope, ns, processor, |it| {
                process_type_qualified_path_resolve_variants(db, ctx, it, ns, &base_ty)
            })
        }
    }
}

fn process_self_super_crate(
    db: &RoverDb,
    ns: Namespaces,
    ctx: &PathResolutionContext<'_>,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    if ns.contains(TYPES) {
        if processor.lazy("self", TYPES, || Some(ctx.containing_mod().clone().into())) {
            return true;
        }
        if processor.lazy("super", TYPES, || {
            ctx.containing_mod().super_(db).map(Into::into)
        }) {
            return true;
        }
        if let Some(crate_root) = &ctx.crate_root
            && processor.process_simple("crate", TYPES, crate_root.clone())
        {
            return true;
        }
    }
    false
}

fn process_macro_dollar_crate_resolve_variants(
    db: &RoverDb,
    path: &PsiNode<RsPath>,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    processor.lazy(MACRO_DOLLAR_CRATE_IDENTIFIER, TYPES, || {
        path.resolve_dollar_crate_identifier(db)?
            .root_mod(db)
            .map(Into::into)
    })
}

pub trait NameResolutionRsPathExt {
    /// The crate the `$crate` identifier of the path refers to: the crate of the macro the
    /// path is expanded from.
    fn resolve_dollar_crate_identifier(&self, db: &RoverDb) -> Option<CrateRef>;
}

impl NameResolutionRsPathExt for PsiNode<RsPath> {
    fn resolve_dollar_crate_identifier(&self, db: &RoverDb) -> Option<CrateRef> {
        NameResolutionTestmarks::DOLLAR_CRATE_MAGIC_IDENTIFIER.hit();
        let dollar_crate_source = self
            .find_macro_call_from_which_leaf_is_expanded(db)
            .map_or_else(|| self.upcast(), |call| call.psi());
        dollar_crate_source
            .find_macro_call_expanded_from_non_recursive(db)?
            .psi()
            .cast::<RsMacroCall>()?
            .resolve_to_macro_and_get_containing_crate(db)
    }
}

/// The substitution of `Self` with `ty`.
fn self_subst(ty: &Ty) -> Substitution {
    let mut type_subst = FxIndexMap::default();
    type_subst.insert(TyTypeParameter::self_(), ty.clone());
    type_subst.to_type_subst()
}

fn process_type_qualified_path_resolve_variants(
    db: &RoverDb,
    ctx: &PathResolutionContext<'_>,
    processor: &mut RsResolveProcessor<'_>,
    ns: Namespaces,
    base_ty: &Ty,
) -> bool {
    let lookup = ctx.impl_lookup();
    let base_ty_is_type_parameter = matches!(base_ty.kind(), TyKind::TypeParameter(_));
    let mut shadowing_processor = processor.wrap_with_non_null_mapper(|e: AssocItemScopeEntry| {
        if matches!(e.element, AnyRsAbstractable::TypeAlias(_))
            && base_ty_is_type_parameter
            && matches!(e.source, TraitImplSource::ExplicitImpl(_))
        {
            NameResolutionTestmarks::SKIP_ASSOC_TYPE_FROM_IMPL.hit();
            None
        } else {
            Some(AnyScopeEntry::from(e))
        }
    });
    let self_subst = if matches!(base_ty.kind(), TyKind::TraitObject(_)) {
        Substitution::empty()
    } else {
        self_subst(base_ty)
    };
    process_associated_items_with_self_subst(
        db,
        lookup,
        &ctx.context,
        base_ty,
        ns,
        &self_subst,
        &mut shadowing_processor,
    )
}

/// For `Item` in `<T as Trait>::Item;`, processes the members of `Trait`.
fn process_type_as_trait_ufcs_qualified_path_resolve_variants(
    db: &RoverDb,
    ns: Namespaces,
    base_ty: &Ty,
    restricted_traits: &[BoundElement<PsiNode<RsTraitItem>>],
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    let self_subst = self_subst(base_ty);
    for bound_trait in restricted_traits {
        let source = TraitImplSource::Trait(bound_trait.element.clone());
        let subst = &bound_trait.subst + &self_subst;
        if process_trait_members(
            db,
            &bound_trait.element,
            ns,
            &subst,
            base_ty,
            &source,
            processor,
        ) {
            return true;
        }
    }
    false
}

/// `TraitName::foo`.
fn process_trait_relative_path(
    db: &RoverDb,
    base_bound_trait: &BoundElement<PsiNode<RsTraitItem>>,
    ns: Namespaces,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    for bound_trait in base_bound_trait.get_flatten_hierarchy(db, None) {
        let source = TraitImplSource::Trait(bound_trait.element.clone());
        if process_trait_members(
            db,
            &bound_trait.element,
            ns,
            &bound_trait.subst,
            &Ty::unknown(),
            &source,
            processor,
        ) {
            return true;
        }
    }
    false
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
    let Some(ns_filter) = assoc_members_ns_filter(ns) else {
        return false;
    };
    let members = trait_
        .members(db)
        .map(|it| it.expanded_members(db))
        .unwrap_or_default();
    for item in members {
        if !ns_filter(&item) {
            continue;
        }
        let Some(name) = item.name(db) else {
            continue;
        };
        let namespaces = assoc_member_namespaces(&item);
        let entry = AssocItemScopeEntry::new(
            name,
            item,
            namespaces,
            subst.clone(),
            self_ty.clone(),
            source.clone(),
        );
        if processor.process(entry.into()) {
            return true;
        }
    }
    false
}

pub fn process_pat_binding_resolve_variants(
    db: &RoverDb,
    binding: &PsiNode<RsPatBinding>,
    is_completion: bool,
    original_processor: &mut RsResolveProcessor<'_>,
) -> bool {
    if let Some(parent) = binding.parent(db)
        && parent.kind() == SyntaxKind::PAT_FIELD
    {
        let pat_struct = parent
            .parent(db)
            .and_then(|it| it.cast::<nodes::RsPatStruct>())
            .and_then(|it| it.syntax_node(db).path())
            .map(PsiNode::new)
            .and_then(|path| path.reference(db))
            .and_then(|reference| reference.deep_resolve(db))
            .and_then(|it| AnyRsFieldsOwner::from_psi_node(it.psi()));
        if let Some(pat_struct) = pat_struct {
            if process_field_declarations(db, &pat_struct, original_processor) {
                return true;
            }
            if is_completion {
                return false;
            }
        }
    }

    let mut processor = PatBindingFilter {
        db,
        original: original_processor,
        is_completion,
    };
    let ns = if is_completion {
        TYPES_N_VALUES
    } else {
        VALUES
    };
    process_nested_scopes_upwards(db, binding, ns, &mut processor)
}

/// Passes the entries a pattern binding can refer to: constants, and in completion also the
/// paths that can start a pattern.
struct PatBindingFilter<'a, 'p> {
    db: &'a RoverDb,
    original: &'a mut RsResolveProcessor<'p>,
    is_completion: bool,
}

impl RsResolveProcessorBase<AnyScopeEntry> for PatBindingFilter<'_, '_> {
    fn process(&mut self, entry: AnyScopeEntry) -> bool {
        if !self.original.accepts_name(entry.name()) {
            return false;
        }
        let element = entry.element();
        let is_constant = element.is_constant_like(self.db);
        let is_path_or_destructable = matches!(
            element.kind(),
            SyntaxKind::FILE
                | SyntaxKind::MOD_ITEM
                | SyntaxKind::ENUM_ITEM
                | SyntaxKind::ENUM_VARIANT
                | SyntaxKind::STRUCT_ITEM
        );
        if !(is_constant || (self.is_completion && is_path_or_destructable)) {
            return false;
        }
        self.original.process(entry)
    }

    fn names(&self) -> Option<&FxHashSet<SmolStr>> {
        self.original.names()
    }
}

pub fn process_label_resolve_variants(
    db: &RoverDb,
    label: &PsiNode<RsLabel>,
    processor: &mut RsResolveProcessor<'_>,
    process_beyond_label_barriers: bool,
) -> bool {
    let mut prev_scope = FxHashMap::default();
    for scope in label.contexts(db) {
        if !process_beyond_label_barriers && is_label_barrier(db, &scope) {
            return false;
        }
        let Some(labeled_expression) = AnyRsLabeledExpression::from_psi_node(scope) else {
            continue;
        };
        let Some(label_decl) = labeled_expression.label_decl(db) else {
            continue;
        };
        let stop =
            process_with_shadowing_and_update_scope(&mut prev_scope, LIFETIMES, processor, |it| {
                it.process_named_element(db, &label_decl.into(), LIFETIMES)
            });
        if stop {
            return true;
        }
    }
    false
}

/// Whether labels can't be referenced across `scope`: closures, functions, constants, and
/// async or const blocks.
fn is_label_barrier(db: &RoverDb, scope: &PsiNode<RsNode>) -> bool {
    match scope.kind() {
        SyntaxKind::LAMBDA_EXPR | SyntaxKind::FUNCTION | SyntaxKind::CONSTANT => true,
        SyntaxKind::BLOCK_EXPR => scope
            .cast::<nodes::RsBlockExpr>()
            .is_some_and(|it| it.is_async(db) || it.is_const(db)),
        _ => false,
    }
}

pub fn resolve_label_reference(
    db: &RoverDb,
    element: &PsiNode<RsLabel>,
    process_beyond_label_barriers: bool,
) -> Vec<AnyRsElement> {
    collect_resolve_variants(db, element.reference_name(db).as_deref(), |it| {
        process_label_resolve_variants(db, element, it, process_beyond_label_barriers)
    })
}

pub fn process_lifetime_resolve_variants(
    db: &RoverDb,
    lifetime: &PsiNode<RsLifetime>,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    if lifetime.is_predefined(db) {
        return false;
    }
    for scope in lifetime.contexts(db) {
        let lifetime_parameters =
            if let Some(decl) = AnyRsGenericDeclaration::from_psi_node(scope.clone()) {
                decl.lifetime_parameters(db)
            } else if let Some(where_clause) = scope.cast::<nodes::RsWhereClause>() {
                where_clause
                    .where_pred_list(db)
                    .into_iter()
                    .filter_map(|it| it.for_lifetimes(db))
                    .flat_map(|it| it.lifetime_parameter_list(db))
                    .collect()
            } else if let Some(for_in_type) = scope.cast::<nodes::RsForInType>() {
                for_in_type
                    .for_lifetimes(db)
                    .map(|it| it.lifetime_parameter_list(db))
                    .unwrap_or_default()
            } else if let Some(polybound) = scope.cast::<nodes::RsPolybound>() {
                polybound
                    .for_lifetimes(db)
                    .map(|it| it.lifetime_parameter_list(db))
                    .unwrap_or_default()
            } else {
                continue;
            };
        let lifetime_parameters = lifetime_parameters
            .into_iter()
            .map(AnyRsNamedElement::from)
            .collect::<Vec<_>>();
        if processor.process_all(db, &lifetime_parameters, LIFETIMES) {
            return true;
        }
    }
    false
}

/// Calls `original_processor` on the local variables visible at `place`.
pub fn process_local_variables(
    db: &RoverDb,
    place: &impl RsElement,
    mut original_processor: impl FnMut(PsiNode<RsPatBinding>),
) {
    let mut processor = create_processor(|v| {
        if let Some(binding) = v.element().cast::<PsiNode<RsPatBinding>>() {
            original_processor(binding);
        }
    });
    let start = place.psi();
    let hygiene_filter = make_hygiene_filter(db, &start);
    walk_up(
        db,
        &start,
        |it| AnyRsItemElement::can_cast(it.raw_kind()),
        true,
        |came_from, scope| {
            process_lexical_declarations(
                db,
                scope,
                came_from,
                VALUES,
                &*hygiene_filter,
                ItemProcessingMode::WithPrivateImports,
                false,
                &mut processor,
            )
        },
    );
}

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

pub fn process_macro_reference_variants(
    db: &RoverDb,
    ref_: &PsiNode<RsMacroReference>,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    let Some(definition) = ref_.ancestor_strict::<PsiNode<nodes::RsMacroCase>>(db) else {
        return false;
    };
    let Some(macro_pattern) = definition.syntax_node(db).macro_pattern() else {
        return false;
    };
    let simple =
        PsiNode::new(macro_pattern).descendants_of_type::<PsiNode<nodes::RsMacroBinding>>(db);
    simple
        .into_iter()
        .any(|it| processor.process_named_element(db, &it.into(), TYPES))
}

pub fn process_proc_macro_resolve_variants(
    db: &RoverDb,
    path: &PsiNode<RsPath>,
    original_processor: &mut RsResolveProcessor<'_>,
    is_completion: bool,
) -> bool {
    let qualifier = path.qualifier(db);
    let mut processor = original_processor.wrap_with_filter(|it: &AnyScopeEntry| {
        !AnyRsMacroDefinitionBase::can_cast(it.element().raw_kind())
    });
    if qualifier.is_none() {
        process_macro_call_variants_in_scope(db, path, true, &mut processor)
    } else {
        process_macro_call_path_resolve_variants(db, path, is_completion, &mut processor)
    }
}

pub fn process_derive_trait_resolve_variants(
    db: &RoverDb,
    element: &PsiNode<RsPath>,
    trait_name: &str,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    process_nested_scopes_upwards(db, element, MACROS, processor);
    // FIXME: support custom items with the same name as known derivable traits (i.e.
    //  `foo::bar::Clone`)
    let known_derive = KNOWN_DERIVABLE_TRAITS
        .get(trait_name)
        .and_then(|it| it.find_trait(db, &element.known_items(db)));
    match known_derive {
        Some(known_derive) => processor.process_named_element(db, &known_derive.into(), TYPES),
        None => {
            let traits =
                RsNamedElementIndex::find_elements_by_name(db, trait_name, &GlobalSearchScope::All)
                    .into_iter()
                    .filter(|it| matches!(it, AnyRsNamedElement::TraitItem(_)))
                    .collect::<Vec<_>>();
            processor.process_all(db, &traits, TYPES)
        }
    }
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

pub fn process_macro_call_path_resolve_variants(
    db: &RoverDb,
    path: &PsiNode<RsPath>,
    is_completion: bool,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    let Some(qualifier) = path.qualifier(db) else {
        if path.has_colon_colon(db) && path.is_at_least_edition_2018(db) {
            return false;
        }
        if is_completion {
            return process_macro_call_variants_in_scope(db, path, false, processor);
        }
        if !path.came_from_macro_call(db) {
            // Handles `#[macro_export(local_inner_macros)]`. This "recursive" macro resolve
            // is not a problem: the macro the path is expanded from is resolved, so it can't
            // run into infinite recursion, and macros are expanded step by step, so the
            // result of that resolution should be cached already.
            let expanded_from = path
                .find_macro_call_expanded_from_non_recursive(db)
                .and_then(|it| it.psi().cast::<RsMacroCall>());
            if let Some(result) = expanded_from
                .and_then(|it| it.resolve_to_macro_and_process_local_inner_macros(db, processor))
            {
                return result;
            }
        }
        let reference_name = path.reference_name(db);
        let resolved = pick_first_resolve_entry(db, reference_name.as_deref(), |it| {
            process_macro_call_variants_in_scope(db, path, false, it)
        });
        return resolved.is_some_and(|it| processor.process(it));
    };

    let call = path
        .parent(db)
        .and_then(AnyRsPossibleMacroCall::from_psi_node)
        .filter(|it| it.can_be_macro_call(db));
    match call {
        Some(call) => {
            if is_completion {
                // `MACRO_DOLLAR_CRATE_IDENTIFIER` doesn't need handling here.
                process_qualified_path_resolve_variants(
                    db,
                    None,
                    true,
                    MACROS,
                    &qualifier,
                    path,
                    Some(&call.psi()),
                    processor,
                )
            } else {
                let Some(def) = call.resolve_to_macro_using_new_resolve(db) else {
                    return false;
                };
                let single_name = processor
                    .names()
                    .filter(|names| names.len() == 1)
                    .and_then(|names| names.iter().next().cloned());
                let Some(name) = single_name.or_else(|| def.name(db)) else {
                    return false;
                };
                processor.process_simple(&name, MACROS, def)
            }
        }
        None => {
            // Only 1 or 2-segment paths are allowed: `foo!()` or `foo::bar!()`, but not
            // `foo::bar::baz!();`.
            if qualifier.path(db).is_some() {
                return false;
            }
            process_macros_exported_by_crate_path(db, &path.clone().into(), &qualifier, processor)
        }
    }
}

fn process_macros_exported_by_crate_path(
    db: &RoverDb,
    context: &AnyRsElement,
    crate_name: &PsiNode<RsPath>,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    let Some(crate_root) = find_dependency_crate_by_name_path(db, context, crate_name) else {
        return false;
    };
    process_macros_exported_by_crate(db, &crate_root, processor)
}

fn process_macros_exported_by_crate(
    db: &RoverDb,
    crate_root: &RsFile,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    let exported_macros = exported_macros_as_scope_entries(db, crate_root);
    process_all_scope_entries(&exported_macros, processor)
}

pub fn process_macro_call_variants_in_scope(
    db: &RoverDb,
    path: &PsiNode<RsPath>,
    ignore_legacy_macros: bool,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    let MacroResolveResult {
        result,
        used_new_resolve,
    } = MacroResolver::process_macros_in_lexical_order_upward_from(
        db,
        path,
        ignore_legacy_macros,
        &mut *processor,
    );
    if result || used_new_resolve {
        return result;
    }

    let Some(AnyRsMod::File(crate_root)) = path.crate_root(db) else {
        return false;
    };
    let Some(prelude) = implicit_stdlib_crate(db, &RsFile::new(crate_root)) else {
        return false;
    };
    process_all_scope_entries(
        &exported_macros_as_scope_entries(db, &prelude.crate_root),
        processor,
    )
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
        let result = self.process_scopes_in_lexical_order_upward(start_element.clone());
        if result.result || result.used_new_resolve {
            return result;
        }

        if self.process_remained_exported_macros() {
            return MacroResolveResult::TRUE;
        }

        let crate_root = start_element
            .context_or_self::<AnyRsElement>(self.db)
            .and_then(|it| it.crate_root(self.db));
        let Some(AnyRsMod::File(crate_root)) = crate_root else {
            return MacroResolveResult::FALSE;
        };
        let exported_macros = exported_macros_as_scope_entries(self.db, &RsFile::new(crate_root));
        MacroResolveResult::new(
            process_all_scope_entries(&exported_macros, self.processor),
            false,
        )
    }

    /// Passes the macros visible after `item` to the processor.
    fn visit(&mut self, item: &PsiNode<RsNode>) -> bool {
        let db = self.db;
        let processor = &mut *self.processor;
        self.visitor.process_macros(db, item, &mut |it| {
            processor.process_named_element(db, &it, MACROS)
        })
    }

    /// Processes the left siblings of the element, then the left siblings of the parent
    /// (without the parent itself) and so on until the root (file), then goes up to the module
    /// declaration of the file (`mod foo;`) and processes its siblings, and so on until the
    /// crate root.
    fn process_scopes_in_lexical_order_upward(
        &mut self,
        start_element: PsiNode<RsNode>,
    ) -> MacroResolveResult {
        match start_element.stub(self.db) {
            Some(stub) => self.stub_based_process_scopes_in_lexical_order_upward(stub),
            None => self.psi_based_process_scopes_in_lexical_order_upward(start_element),
        }
    }

    fn psi_based_process_scopes_in_lexical_order_upward(
        &mut self,
        element: PsiNode<RsNode>,
    ) -> MacroResolveResult {
        let db = self.db;
        let mut element = element;
        loop {
            if let Some(result) = self.try_process_all_macros_using_new_resolve(&element) {
                return result;
            }

            for sibling in element.syntax(db).siblings(Direction::Prev).skip(1) {
                if self.visit(&PsiNode::new(RsNode::from(sibling))) {
                    return MacroResolveResult::TRUE;
                }
            }

            // ```
            // //- main.rs
            // macro_rules! foo { ... }
            // bar! { foo!(); } // expands to `foo!();` macro call
            // ```
            // If the `bar!` macro call is expanded to the macro call `foo!` and then the `foo`
            // macro is resolved, both the parent and the context of the `foo!` macro call are
            // "main.rs". But the macro definition before the `bar!` macro call must be
            // processed, so the macro call is used as a "parent".
            let expanded_from = element.expanded_from(db);
            if let Some(AnyRsPossibleMacroCall::MacroCall(call)) = &expanded_from
                && self.process_expanded_from(call)
            {
                return MacroResolveResult::TRUE;
            }
            let context = match expanded_from {
                Some(expanded_from) => expanded_from.psi(),
                None => match element.context(db) {
                    Some(context) => context,
                    None => return MacroResolveResult::FALSE,
                },
            };
            if let Some(file) = context.cast::<RsFileNode>() {
                let Some(declaration) = file_declaration(db, &file) else {
                    return MacroResolveResult::FALSE;
                };
                return self.process_scopes_in_lexical_order_upward(declaration.upcast());
            }
            if element.parent(db).as_ref() != Some(&context) {
                return self.process_scopes_in_lexical_order_upward(context);
            }
            element = context;
        }
    }

    fn stub_based_process_scopes_in_lexical_order_upward(
        &mut self,
        element: StubRef,
    ) -> MacroResolveResult {
        let db = self.db;
        let mut element = element;
        loop {
            let Some(psi) = element.psi::<RsNode>() else {
                return MacroResolveResult::FALSE;
            };
            if let Some(result) = self.try_process_all_macros_using_new_resolve(&psi) {
                return result;
            }

            let Some(parent_stub) = element.parent() else {
                return MacroResolveResult::FALSE;
            };
            for sibling in parent_stub.children() {
                if sibling.id() == element.id() {
                    break;
                }
                if let Some(sibling) = sibling.psi::<RsNode>()
                    && self.visit(&sibling)
                {
                    return MacroResolveResult::TRUE;
                }
            }

            // See the comment in `psi_based_process_scopes_in_lexical_order_upward`.
            let expanded_from = psi.expanded_from(db);
            if let Some(AnyRsPossibleMacroCall::MacroCall(call)) = &expanded_from
                && self.process_expanded_from(call)
            {
                return MacroResolveResult::TRUE;
            }
            let parent_stub_psi = parent_stub.psi::<RsNode>();
            let parent_psi = match expanded_from {
                Some(expanded_from) => expanded_from.psi(),
                None => match &parent_stub_psi {
                    Some(parent_stub_psi) => parent_stub_psi.clone(),
                    None => return MacroResolveResult::FALSE,
                },
            };
            if let Some(file) = parent_psi.cast::<RsFileNode>() {
                let Some(declaration) = file_declaration(db, &file) else {
                    return MacroResolveResult::FALSE;
                };
                return self.process_scopes_in_lexical_order_upward(declaration.upcast());
            }
            if parent_stub_psi.as_ref() != Some(&parent_psi) {
                return self.process_scopes_in_lexical_order_upward(parent_psi);
            }
            element = parent_stub;
        }
    }

    /// Macros often invoke themselves recursively. If the expansion of `foo` contains a `foo`
    /// macro call, it is the same macro as the calling one, whose resolve result is already
    /// cached, so the result is taken from the cache directly.
    fn process_expanded_from(&mut self, expanded_from: &PsiNode<RsMacroCall>) -> bool {
        let db = self.db;
        let Some(path) = expanded_from.path(db) else {
            return false;
        };
        if path.qualifier(db).is_none() {
            let Some(resolved) = RsMacroPathReferenceImpl::new(path).resolve_if_cached(db) else {
                return false;
            };
            if self
                .processor
                .process_simple(&expanded_from.macro_name(db), MACROS, resolved)
            {
                return true;
            }
        }
        false
    }

    /// Uses the new resolve if `element` is a top-level item or expanded from a top-level
    /// macro call.
    fn try_process_all_macros_using_new_resolve(
        &mut self,
        element: &PsiNode<RsNode>,
    ) -> Option<MacroResolveResult> {
        if !AnyRsElement::can_cast(element.raw_kind()) {
            return None;
        }
        // Only top-level elements are interesting.
        let scope = AnyRsItemsOwner::from_psi_node(element.context(self.db)?)?;
        let result = process_macros(self.db, &scope, &mut *self.processor, &self.path);
        if !AnyRsMod::can_cast(scope.raw_kind()) && !result {
            // The parent scopes have to be searched.
            return None;
        }
        Some(MacroResolveResult::new(result, true))
    }

    fn process_remained_exported_macros(&mut self) -> bool {
        let db = self.db;
        for use_item in &self.visitor.use_items {
            let entries = collect_macros_imported_with_use_item(
                db,
                use_item,
                &self.visitor.exporting_macros_crates,
            );
            if process_all_scope_entries(&entries, self.processor) {
                return true;
            }
        }
        false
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
        match item.kind() {
            SyntaxKind::MACRO => {
                if let Some(item) = item.cast::<RsMacro>() {
                    self.visit_macro(db, &item, processor);
                }
            }
            SyntaxKind::MOD_ITEM => {
                if let Some(item) = item.cast::<RsModItem>() {
                    self.visit_mod_item(db, &item, processor);
                }
            }
            SyntaxKind::MOD_DECL_ITEM => {
                if let Some(item) = item.cast::<RsModDeclItem>() {
                    self.visit_mod_decl_item(db, &item, processor);
                }
            }
            SyntaxKind::EXTERN_CRATE_ITEM => {
                if let Some(item) = item.cast::<RsExternCrateItem>() {
                    self.visit_extern_crate_item(db, &item, processor);
                }
            }
            SyntaxKind::USE_ITEM => {
                if let Some(item) = item.cast::<RsUseItem>() {
                    self.visit_use_item(&item);
                }
            }
            _ => {}
        }
        self.visitor_result
    }

    fn visit_macro(
        &mut self,
        _db: &RoverDb,
        item: &PsiNode<RsMacro>,
        processor: &mut dyn FnMut(AnyRsNamedElement) -> bool,
    ) {
        if self.ignore_legacy_macros {
            return;
        }
        self.visitor_result = processor(item.clone().into());
    }

    fn visit_mod_item(
        &mut self,
        db: &RoverDb,
        item: &PsiNode<RsModItem>,
        processor: &mut dyn FnMut(AnyRsNamedElement) -> bool,
    ) {
        if self.ignore_legacy_macros {
            return;
        }
        if item.has_macro_use(db) && item.exists_after_expansion_self(db) {
            let elements = Self::visible_macros(db, &AnyRsItemsOwner::from(item.clone()));
            self.visitor_result = self.process_all_ordered(&elements, processor);
        }
    }

    fn visit_mod_decl_item(
        &mut self,
        db: &RoverDb,
        item: &PsiNode<RsModDeclItem>,
        processor: &mut dyn FnMut(AnyRsNamedElement) -> bool,
    ) {
        if self.ignore_legacy_macros {
            return;
        }
        if item.has_macro_use(db) && item.exists_after_expansion_self(db) {
            let Some(mod_) = item
                .reference(db)
                .and_then(|it| it.resolve(db))
                .and_then(|it| it.cast::<AnyRsMod>())
            else {
                return;
            };
            let elements = Self::visible_macros(db, &AnyRsItemsOwner::from(mod_));
            self.visitor_result = self.process_all_ordered(&elements, processor);
        }
    }

    fn visit_extern_crate_item(
        &mut self,
        db: &RoverDb,
        item: &PsiNode<RsExternCrateItem>,
        processor: &mut dyn FnMut(AnyRsNamedElement) -> bool,
    ) {
        if !item.exists_after_expansion_self(db) {
            return;
        }
        let Some(mod_) = item
            .reference(db)
            .and_then(|it| it.resolve(db))
            .and_then(|it| RsFile::from_psi_node(it.psi()))
        else {
            return;
        };
        if item.has_macro_use(db) {
            // With `#[macro_use]`, all macros exported from the crate can be used.
            self.visitor_result = Self::process_all(&exported_macros(db, &mod_), processor);
        } else if let Some(reexported_macros) = reexported_macros(db, item) {
            // Otherwise only the macros reexported via `#[macro_reexport]` (the old way)...
            let reexported_macros = reexported_macros
                .into_iter()
                .map(AnyRsNamedElement::from)
                .collect::<Vec<_>>();
            self.visitor_result = Self::process_all(&reexported_macros, processor);
        } else {
            // ...or imported by `use` items (the new way) can be used.
            self.exporting_macros_crates
                .insert(item.name_with_alias(db), mod_.into());
        }
    }

    fn visit_use_item(&mut self, item: &PsiNode<RsUseItem>) {
        // Cfg attributes are evaluated later.
        self.use_items.push(item.clone());
    }

    fn process_all_ordered(
        &self,
        elements: &[AnyRsNamedElement],
        processor: &mut dyn FnMut(AnyRsNamedElement) -> bool,
    ) -> bool {
        if self.reverse {
            elements.iter().rev().any(|it| processor(it.clone()))
        } else {
            Self::process_all(elements, processor)
        }
    }

    /// The legacy macros visible at the end of `scope`, cached until the next structure change.
    fn visible_macros(db: &RoverDb, scope: &AnyRsItemsOwner) -> Arc<Vec<AnyRsNamedElement>> {
        let key = CacheKey::new(VISIBLE_MACROS, scope.node_key());
        let deps =
            rust_structure_or_any_psi_modification_tracker(db, scope).with_tree(scope.tree_id());
        db.cached(key, deps, || {
            let mut visible_macros = Vec::new();
            let mut visitor = MacroResolvingVisitor::new(false, false);
            for item in scope.items_and_macros(db) {
                visitor.process_macros(db, &item.psi(), &mut |it| {
                    visible_macros.push(it);
                    false
                });
            }
            Arc::new(visible_macros)
        })
    }

    fn process_all(
        elements: &[AnyRsNamedElement],
        processor: &mut dyn FnMut(AnyRsNamedElement) -> bool,
    ) -> bool {
        elements.iter().any(|it| processor(it.clone()))
    }
}

fn exported_macros(db: &RoverDb, scope: &RsFile) -> Vec<AnyRsNamedElement> {
    exported_macros_as_scope_entries(db, scope)
        .iter()
        .filter_map(|it| AnyRsNamedElement::from_psi_node(it.element().psi()))
        .collect()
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
    if !scope.psi_node().is_crate_root(db) {
        tracing::warn!("`{:?}` should be crate root", scope.path(db));
        return Arc::new(Vec::new());
    }
    let key = CacheKey::new(EXPORTED_MACROS, scope.node_key());
    let deps = rust_structure_or_any_psi_modification_tracker(db, scope).with_tree(scope.tree_id());
    db.cached(key, deps, || Arc::new(exported_macros_internal(db, scope)))
}

fn exported_macros_internal(db: &RoverDb, scope: &RsFile) -> Vec<AnyScopeEntry> {
    // Proc-macro crates are allowed to export only procedural macros.
    if scope.containing_crate(db).kind().is_proc_macro() {
        return scope
            .stub_children_of_type::<PsiNode<RsFunction>>(db)
            .iter()
            .filter_map(|it| as_proc_macro_definition(db, it))
            .collect();
    }

    let all_exported_macros = RsMacroIndex::all_exported_macros(db);
    let mut result = all_exported_macros
        .get(&AnyRsMod::from(scope.clone()))
        .map(|it| to_scope_entries(db, it))
        .unwrap_or_default();

    let mut exporting_macros_crates = FxHashMap::default();

    for item in scope.stub_children_of_type::<PsiNode<RsExternCrateItem>>(db) {
        if !item.exists_after_expansion_self(db) {
            continue;
        }
        match reexported_macros(db, &item) {
            Some(reexported_macros) => result.extend(to_scope_entries(db, &reexported_macros)),
            None => {
                let Some(mod_) = item
                    .reference(db)
                    .and_then(|it| it.resolve(db))
                    .and_then(|it| it.cast::<AnyRsMod>())
                else {
                    continue;
                };
                exporting_macros_crates.insert(item.name_with_alias(db), mod_);
            }
        }
    }

    if let Some(implicit_stdlib_crate) = implicit_stdlib_crate(db, scope) {
        exporting_macros_crates.insert(
            SmolStr::new(implicit_stdlib_crate.name),
            implicit_stdlib_crate.crate_root.into(),
        );
    }

    if !exporting_macros_crates.is_empty() {
        for use_item in scope.stub_children_of_type::<PsiNode<RsUseItem>>(db) {
            // Only public use items can reexport macros.
            if !use_item.is_public(db) {
                continue;
            }
            result.extend(collect_macros_imported_with_use_item(
                db,
                &use_item,
                &exporting_macros_crates,
            ));
        }
    }
    result
}

fn as_proc_macro_definition(db: &RoverDb, item: &PsiNode<RsFunction>) -> Option<AnyScopeEntry> {
    let macro_name = item.proc_macro_name(db)?;
    Some(SimpleScopeEntry::new(macro_name, item.clone().into(), MACROS).into())
}

fn to_scope_entries(db: &RoverDb, macros: &[PsiNode<RsMacro>]) -> Vec<AnyScopeEntry> {
    macros
        .iter()
        .filter_map(|item| {
            let name = item.name(db)?;
            Some(SimpleScopeEntry::new(name, item.clone().into(), MACROS).into())
        })
        .collect()
}

/// The macros re-exported from the extern crate via the `#[macro_reexport]` attribute, or
/// `None` if the item doesn't have the attribute.
fn reexported_macros(
    db: &RoverDb,
    item: &PsiNode<RsExternCrateItem>,
) -> Option<Vec<PsiNode<RsMacro>>> {
    let macro_reexport_attr = item.find_outer_attr(db, "macro_reexport")?;
    let Some(meta_item_args) = macro_reexport_attr
        .meta_item(db)
        .and_then(|it| it.meta_item_args(db))
    else {
        return Some(Vec::new());
    };
    let exporting_macro_names = meta_item_args
        .meta_item_list(db)
        .into_iter()
        .filter_map(|it| it.name(db))
        .collect::<Vec<_>>();
    let Some(mod_) = item
        .reference(db)
        .and_then(|it| it.resolve(db))
        .and_then(|it| RsFile::from_psi_node(it.psi()))
    else {
        return Some(Vec::new());
    };
    let name_to_exported_macro = exported_macros(db, &mod_)
        .into_iter()
        .filter_map(|it| {
            let macro_ = it.cast::<PsiNode<RsMacro>>()?;
            Some((macro_.name(db)?, macro_))
        })
        .collect::<FxHashMap<_, _>>();
    Some(
        exporting_macro_names
            .iter()
            .filter_map(|it| name_to_exported_macro.get(it).cloned())
            .collect(),
    )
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
    let Some(root) = use_item.use_speck(db) else {
        return Vec::new();
    };
    let two_segment_paths = collect_two_segment_paths(db, &root);

    // Cfg is checked only if there are interesting paths.
    if two_segment_paths.is_empty() || !use_item.exists_after_expansion_self(db) {
        return Vec::new();
    }

    let mut result = Vec::new();
    for TwoSegmentPath {
        left_segment: crate_name,
        right_segment: macro_name,
    } in &two_segment_paths
    {
        let Some(crate_name_text) = crate_name.reference_name(db) else {
            continue;
        };
        let crate_root = match exporting_macros_crates.get(&crate_name_text) {
            Some(AnyRsMod::File(file)) => Some(RsFile::new(file.clone())),
            _ => find_dependency_crate_by_name_path(db, use_item, crate_name),
        };
        let Some(crate_root) = crate_root else {
            continue;
        };
        let exported_macros = exported_macros_as_scope_entries(db, &crate_root);
        match macro_name {
            None => result.extend(exported_macros.iter().cloned()),
            Some(macro_name) => result.extend(
                exported_macros
                    .iter()
                    .filter(|it| it.name() == macro_name.as_str())
                    .cloned(),
            ),
        }
    }
    result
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
    fn go(db: &RoverDb, speck: &PsiNode<RsUseSpeck>, result: &mut Vec<TwoSegmentPath>) {
        let star_import = speck.is_star_import(db);
        let path = speck.path(db);
        let qualifier = path
            .as_ref()
            .and_then(|it| it.qualifier(db))
            .or_else(|| RsUseSpeckExt::qualifier(speck, db));
        let group = speck.use_group(db);
        if path.is_some()
            && qualifier
                .as_ref()
                .is_some_and(|it| it.qualifier(db).is_some())
        {
            return;
        }
        let first_segment = qualifier.clone().or_else(|| path.clone());
        let last_segment = path.clone().or_else(|| qualifier.clone());
        if first_segment
            .as_ref()
            .is_some_and(|it| it.path_kind(db) != PathKind::Identifier)
        {
            return;
        }
        match (group, first_segment) {
            (None, Some(first_segment)) if path.is_some() || star_import => {
                if Some(&first_segment) != last_segment.as_ref() && star_import {
                    return;
                }
                let right_segment = if star_import {
                    None
                } else {
                    match path.and_then(|it| it.reference_name(db)) {
                        Some(name) => Some(name),
                        None => return,
                    }
                };
                result.push(TwoSegmentPath {
                    left_segment: first_segment,
                    right_segment,
                });
            }
            (Some(group), first_segment) if first_segment == last_segment => {
                for speck in group.use_speck_list(db) {
                    go(db, &speck, result);
                }
            }
            _ => {}
        }
    }

    let mut result = Vec::new();
    go(db, root_speck, &mut result);
    result
}

fn process_field_declarations(
    db: &RoverDb,
    struct_: &AnyRsFieldsOwner,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    struct_.fields(db).into_iter().any(|field| {
        let name = match &field {
            AnyRsFieldDecl::NamedFieldDecl(field) => field.name(db),
            AnyRsFieldDecl::TupleFieldDecl(field) => RsTupleFieldDeclExt::name(field, db),
        };
        let Some(name) = name else {
            return false;
        };
        processor.process_simple(&name, VALUES, field)
    })
}

fn process_method_declarations_with_deref(
    db: &RoverDb,
    lookup: &ImplLookup<'_>,
    receiver: &Ty,
    context: &AnyRsElement,
    processor: &mut RsMethodResolveProcessor<'_>,
) -> bool {
    let mut prev_ty: Option<Ty> = None;
    for (i, ty) in lookup.coercion_sequence(receiver.clone()).enumerate() {
        let ty_is_suitable_for_method_call =
            !ty.is_unknown() && !matches!(ty.kind(), TyKind::Infer(TyInfer::TyVar(_)));
        let prev_mutability = prev_ty.as_ref().and_then(|it| match it.kind() {
            TyKind::Reference(reference) => Some(reference.mutability),
            _ => None,
        });
        let with_auto_borrow = prev_mutability.is_none_or(|it| it == Mutability::Mutable)
            && ty_is_suitable_for_method_call;
        let with_auto_borrow_mut = prev_mutability.is_none_or(|it| it == Mutability::Immutable)
            && ty_is_suitable_for_method_call;

        let found = {
            let mut method_processor =
                processor.wrap_with_non_null_mapper(|e: AssocItemScopeEntry| {
                    let AnyRsAbstractable::Function(element) = &e.element else {
                        return None;
                    };
                    // `has_self_parameters` is used instead of `is_method` because the item
                    // is known to be an associated item, so a function with a self parameter
                    // is a method. Also, this place is very hot and `has_self_parameters` is
                    // cheaper than `is_method`.
                    if !element.has_self_parameters(db) {
                        return None;
                    }
                    let auto_borrow = matches!(
                        e.self_ty.kind(),
                        TyKind::Reference(reference) if reference.referenced.ptr_eq(&ty)
                    );
                    let self_parameter_is_not_ref =
                        element.self_parameter(db).is_some_and(|it| !it.is_ref(db));
                    if !auto_borrow || self_parameter_is_not_ref {
                        Some(MethodResolveVariant {
                            name: e.name.clone(),
                            element: element.clone(),
                            self_ty: e.self_ty.clone(),
                            deref_count: i,
                            source: e.source.clone(),
                        })
                    } else {
                        None
                    }
                });
            process_associated_items(db, lookup, &ty, VALUES, context, &mut method_processor)
                || with_auto_borrow
                    && process_associated_items(
                        db,
                        lookup,
                        &Ty::new(TyKind::Reference(TyReference::new(
                            ty.clone(),
                            Mutability::Immutable,
                        ))),
                        VALUES,
                        context,
                        &mut method_processor,
                    )
                || with_auto_borrow_mut
                    && process_associated_items(
                        db,
                        lookup,
                        &Ty::new(TyKind::Reference(TyReference::new(
                            ty.clone(),
                            Mutability::Mutable,
                        ))),
                        VALUES,
                        context,
                        &mut method_processor,
                    )
        };
        if found {
            return true;
        }
        prev_ty = Some(ty);
    }
    false
}

fn process_associated_items(
    db: &RoverDb,
    lookup: &ImplLookup<'_>,
    type_: &Ty,
    ns: Namespaces,
    context: &AnyRsElement,
    processor: &mut dyn RsResolveProcessorBase<AssocItemScopeEntry>,
) -> bool {
    let Some(ns_filter) = assoc_members_ns_filter(ns) else {
        return false;
    };

    let trait_bounds = matches!(type_.kind(), TyKind::TypeParameter(_))
        .then(|| lookup.get_env_bound_transitively_for(type_));
    let mut visited_inherent: FxHashMap<SmolStr, AnyRsAbstractable> = FxHashMap::default();
    let context_mod = OnceCell::new();

    for trait_or_impl in lookup.find_impls_and_traits(type_) {
        let is_inherent = trait_or_impl.is_inherent();
        let members = trait_or_impl.impl_and_trait_expanded_members(db);

        for (name, member) in entries_with_names(&members, processor.names()) {
            if !ns_filter(member) {
                continue;
            }

            // Inherent impl members (`impl Foo {}`) win over trait impl members
            // (`impl T for Foo {}`). `find_impls_and_traits` places inherent impls first.
            if is_inherent {
                visited_inherent.insert(name.clone(), member.clone());
            } else if let Some(inherent) = visited_inherent.get(name)
                && context_mod
                    .get_or_init(|| context.containing_mod(db))
                    .as_ref()
                    .is_some_and(|it| inherent.is_visible_from(db, it))
            {
                continue;
            }

            let namespaces = assoc_member_namespaces(member);
            let result = match (&trait_bounds, &trait_or_impl) {
                (Some(trait_bounds), TraitImplSource::TraitBound { value, .. }) => {
                    // Retrieves the trait subst of an associated type like
                    //   trait SliceIndex<T> { type Output; }
                    //   fn get<I: SliceIndex<S>>(index: I) -> I::Output
                    // The resulting subst contains the mapping T => S.
                    trait_bounds
                        .iter()
                        .filter(|it| &it.element == value)
                        .any(|it| {
                            processor.process(AssocItemScopeEntry::new(
                                name.clone(),
                                member.clone(),
                                namespaces,
                                it.subst.clone(),
                                type_.clone(),
                                trait_or_impl.clone(),
                            ))
                        })
                }
                _ => processor.process(AssocItemScopeEntry::new(
                    name.clone(),
                    member.clone(),
                    namespaces,
                    Substitution::empty(),
                    type_.clone(),
                    trait_or_impl.clone(),
                )),
            };
            if result {
                return true;
            }
        }
    }
    false
}

fn any_member(_: &AnyRsAbstractable) -> bool {
    true
}

fn is_type_alias_member(member: &AnyRsAbstractable) -> bool {
    matches!(member, AnyRsAbstractable::TypeAlias(_))
}

fn is_value_member(member: &AnyRsAbstractable) -> bool {
    !is_type_alias_member(member)
}

fn assoc_members_ns_filter(ns: Namespaces) -> Option<fn(&AnyRsAbstractable) -> bool> {
    match (ns.contains(TYPES), ns.contains(VALUES)) {
        (true, true) => Some(any_member),
        (true, false) => Some(is_type_alias_member),
        (false, true) => Some(is_value_member),
        (false, false) => None,
    }
}

fn assoc_member_namespaces(member: &AnyRsAbstractable) -> Namespaces {
    match member {
        AnyRsAbstractable::TypeAlias(_) => TYPES,
        AnyRsAbstractable::Function(_) | AnyRsAbstractable::Constant(_) => VALUES,
    }
}

/// The members named one of `names`, or all members if `names` is `None` or empty.
fn entries_with_names<'a>(
    members: &'a MembersByName,
    names: Option<&FxHashSet<SmolStr>>,
) -> Vec<(&'a SmolStr, &'a AnyRsAbstractable)> {
    let flatten = |(name, list): (&'a SmolStr, &'a Vec<AnyRsAbstractable>)| {
        list.iter().map(move |it| (name, it))
    };
    match names {
        None => members.iter().flat_map(flatten).collect(),
        Some(names) if names.is_empty() => members.iter().flat_map(flatten).collect(),
        Some(names) if names.len() == 1 => names
            .iter()
            .next()
            .and_then(|single| members.get_key_value(single))
            .into_iter()
            .flat_map(flatten)
            .collect(),
        Some(names) => members
            .iter()
            .filter(|(name, _)| names.contains(*name))
            .flat_map(flatten)
            .collect(),
    }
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
    let mut processor = processor.wrap_with_mapper(|it: AssocItemScopeEntry| {
        let subst = &it.subst + self_subst;
        AssocItemScopeEntry { subst, ..it }
    });
    process_associated_items(db, lookup, type_, ns, context, &mut processor)
}

/// Processes the declarations of `scope` visible from its child `came_from`.
fn process_lexical_declarations(
    db: &RoverDb,
    scope: &AnyRsElement,
    came_from: &PsiNode<RsNode>,
    ns: Namespaces,
    hygiene_filter: &dyn Fn(&PsiNode<RsPatBinding>) -> bool,
    ipm: ItemProcessingMode,
    locals_hidden: bool,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    let is_came_from = |node: &PsiNode<RsNode>| node.node_key() == came_from.node_key();
    let process_generic_parameters =
        |decl: &AnyRsGenericDeclaration, processor: &mut RsResolveProcessor<'_>| {
            if ns.contains(TYPES) {
                let type_parameters = decl
                    .type_parameters(db)
                    .into_iter()
                    .map(AnyRsNamedElement::from)
                    .collect::<Vec<_>>();
                if processor.process_all(db, &type_parameters, TYPES) {
                    return true;
                }
            }
            if ns.contains(VALUES) {
                let const_parameters = decl
                    .const_parameters(db)
                    .into_iter()
                    .map(AnyRsNamedElement::from)
                    .collect::<Vec<_>>();
                if processor.process_all(db, &const_parameters, VALUES) {
                    return true;
                }
            }
            false
        };

    match scope.kind() {
        SyntaxKind::FILE | SyntaxKind::MOD_ITEM => {
            if let Some(mod_) = scope.cast::<AnyRsMod>()
                && process_item_declarations(db, &AnyRsItemsOwner::from(mod_), ns, processor, ipm)
            {
                return true;
            }
        }

        SyntaxKind::TYPE_ALIAS => {
            if let Some(decl) = scope.cast::<AnyRsGenericDeclaration>()
                && process_generic_parameters(&decl, processor)
            {
                return true;
            }
        }

        SyntaxKind::STRUCT_ITEM
        | SyntaxKind::ENUM_ITEM
        | SyntaxKind::TRAIT_ITEM
        | SyntaxKind::IMPL_ITEM => {
            let Some(decl) = scope.cast::<AnyRsGenericDeclaration>() else {
                return false;
            };
            if process_generic_parameters(&decl, processor) {
                return true;
            }
            if processor.process_simple("Self", TYPES_N_VALUES, scope.clone()) {
                return true;
            }
            if let Some(impl_) = scope.cast::<PsiNode<nodes::RsImplItem>>()
                && let Some(trait_ref) = impl_.trait_ref(db)
            {
                // Really should be unnamed, but "_" is not a valid name in Rust.
                if processor.lazy("_", TYPES, || {
                    trait_ref.resolve_to_trait(db).map(Into::into)
                }) {
                    return true;
                }
            }
        }

        SyntaxKind::FUNCTION => {
            let Some(function) = scope.cast::<PsiNode<RsFunction>>() else {
                return false;
            };
            if let Some(decl) = scope.cast::<AnyRsGenericDeclaration>()
                && process_generic_parameters(&decl, processor)
            {
                return true;
            }
            // `came_from` being a block prevents switches to AST in cases like
            // `fn foo(a: usize, b: [u8; SIZE])`. Note that rustc really processes them and
            // shows E0435 on `fn foo(a: usize, b: [u8; a])`.
            if ns.contains(VALUES) && !locals_hidden && came_from.kind() == SyntaxKind::BLOCK {
                if let Some(self_param) = function.self_parameter(db)
                    && processor.process_simple("self", VALUES, self_param)
                {
                    return true;
                }
                for parameter in function.value_parameters(db) {
                    let Some(pat) = parameter.syntax_node(db).pat() else {
                        continue;
                    };
                    if process_pattern(
                        db,
                        &PsiNode::new(pat),
                        came_from,
                        ns,
                        hygiene_filter,
                        processor,
                    ) {
                        return true;
                    }
                }
            }
        }

        SyntaxKind::BLOCK | SyntaxKind::REPL_CODE_FRAGMENT_ELEMENT => {
            // All non strictly preceding let declarations are filtered out:
            //
            // ```
            // let x = 92; // visible
            // let x = x;  // not visible
            //         ^ context.place
            // let x = 62; // not visible
            // ```
            let block = scope.cast::<PsiNode<nodes::RsBlock>>();
            let mut prev_scope = FxHashMap::default();
            if ns.contains(VALUES) && !locals_hidden {
                let stmts: Vec<PsiNode<RsNode>> = match &block {
                    Some(block) => block
                        .expanded_stmts_and_tail_expr(db)
                        .0
                        .iter()
                        .map(PsiNode::upcast)
                        .collect(),
                    None => RsCodeFragment::from_root(&scope.syntax(db))
                        .map(|fragment| fragment.stmt_list().iter().map(|it| it.psi()).collect())
                        .unwrap_or_default(),
                };
                let mut let_decls = Vec::new();
                for stmt in stmts {
                    if is_came_from(&stmt) {
                        break;
                    }
                    if let Some(let_decl) = stmt.cast::<nodes::RsLetDecl>() {
                        let_decls.push(let_decl);
                    }
                }

                let mut shadowing_processor = processor
                    .wrap_with_shadowing_processor_and_immediately_update_scope(
                        &mut prev_scope,
                        VALUES,
                    );
                for let_decl in let_decls.iter().rev() {
                    let Some(pat) = let_decl.syntax_node(db).pat() else {
                        continue;
                    };
                    if process_pattern(
                        db,
                        &PsiNode::new(pat),
                        came_from,
                        ns,
                        hygiene_filter,
                        &mut shadowing_processor,
                    ) {
                        return true;
                    }
                }
            }

            let Some(items_owner) = scope.cast::<AnyRsItemsOwner>() else {
                return false;
            };
            return process_with_shadowing(&prev_scope, ns, processor, |it| {
                process_item_declarations(
                    db,
                    &items_owner,
                    ns,
                    it,
                    ItemProcessingMode::WithPrivateImports,
                )
            });
        }

        SyntaxKind::FOR_EXPR => {
            let Some(for_expr) = scope.cast::<PsiNode<nodes::RsForExpr>>() else {
                return false;
            };
            let for_expr = for_expr.syntax_node(db);
            if for_expr
                .expr()
                .is_some_and(|it| is_came_from(&PsiNode::new(it).upcast()))
            {
                return false;
            }
            if !ns.contains(VALUES) {
                return false;
            }
            if let Some(pat) = for_expr.pat()
                && process_pattern(
                    db,
                    &PsiNode::new(pat),
                    came_from,
                    ns,
                    hygiene_filter,
                    processor,
                )
            {
                return true;
            }
        }

        SyntaxKind::IF_EXPR => {
            let Some(if_expr) = scope.cast::<PsiNode<nodes::RsIfExpr>>() else {
                return false;
            };
            let if_expr = if_expr.syntax_node(db);
            if !if_expr
                .block()
                .is_some_and(|it| is_came_from(&PsiNode::new(it).upcast()))
            {
                return false;
            }
            let expr = if_expr
                .condition()
                .and_then(|it| it.expr())
                .map(PsiNode::new);
            return process_let_exprs(
                db,
                expr.as_ref(),
                came_from,
                ns,
                hygiene_filter,
                processor,
                &mut FxHashMap::default(),
            );
        }

        SyntaxKind::WHILE_EXPR => {
            let Some(while_expr) = scope.cast::<PsiNode<nodes::RsWhileExpr>>() else {
                return false;
            };
            let while_expr = while_expr.syntax_node(db);
            if !while_expr
                .block()
                .is_some_and(|it| is_came_from(&PsiNode::new(it).upcast()))
            {
                return false;
            }
            let expr = while_expr
                .condition()
                .and_then(|it| it.expr())
                .map(PsiNode::new);
            return process_let_exprs(
                db,
                expr.as_ref(),
                came_from,
                ns,
                hygiene_filter,
                processor,
                &mut FxHashMap::default(),
            );
        }

        SyntaxKind::BINARY_EXPR => {
            let Some(binary_expr) = scope.cast::<PsiNode<nodes::RsBinaryExpr>>() else {
                return false;
            };
            if !binary_expr
                .right(db)
                .is_some_and(|it| is_came_from(&it.upcast()))
            {
                return false;
            }
            return process_let_exprs(
                db,
                binary_expr.left(db).as_ref(),
                came_from,
                ns,
                hygiene_filter,
                processor,
                &mut FxHashMap::default(),
            );
        }

        SyntaxKind::LAMBDA_EXPR => {
            if !ns.contains(VALUES) {
                return false;
            }
            let Some(lambda) = scope.cast::<PsiNode<nodes::RsLambdaExpr>>() else {
                return false;
            };
            if !lambda
                .syntax_node(db)
                .expr()
                .is_some_and(|it| is_came_from(&PsiNode::new(it).upcast()))
            {
                return false;
            }
            for parameter in lambda.value_parameters(db) {
                if let Some(pat) = parameter.syntax_node(db).pat()
                    && process_pattern(
                        db,
                        &PsiNode::new(pat),
                        came_from,
                        ns,
                        hygiene_filter,
                        processor,
                    )
                {
                    return true;
                }
            }
        }

        SyntaxKind::MATCH_ARM => {
            let Some(match_arm) = scope.cast::<PsiNode<nodes::RsMatchArm>>() else {
                return false;
            };
            let match_arm = match_arm.syntax_node(db);
            let Some(pat) = match_arm.pat().map(PsiNode::new) else {
                return false;
            };
            let guard_expr = match_arm
                .match_arm_guard()
                .and_then(|it| it.expr())
                .map(PsiNode::new);
            let expr_is_came_from = match_arm
                .expr()
                .is_some_and(|it| is_came_from(&PsiNode::new(it).upcast()));
            let Some(guard_expr) = guard_expr.filter(|_| expr_is_came_from) else {
                return process_pattern(db, &pat, came_from, ns, hygiene_filter, processor);
            };
            let mut prev_scope = FxHashMap::default();
            if process_let_exprs(
                db,
                Some(&guard_expr),
                came_from,
                ns,
                hygiene_filter,
                processor,
                &mut prev_scope,
            ) {
                return true;
            }
            return process_with_shadowing(&prev_scope, ns, processor, |it| {
                process_pattern(db, &pat, came_from, ns, hygiene_filter, it)
            });
        }

        _ => {}
    }
    false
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
    if !ns.contains(VALUES) {
        return false;
    }
    if came_from.node_key() == pattern.node_key() {
        return false;
    }

    // See https://github.com/rust-lang/rfcs/blob/master/text/2535-or-patterns.md
    let mut already_processed_names = FxHashSet::default();
    let mut pattern_processor = processor.wrap_with_filter(|e: &AnyScopeEntry| {
        already_processed_names.insert(SmolStr::new(e.name()))
    });

    !process_elements_with_macros(db, pattern, |node: &PsiNode<RsNode>| {
        let Some(binding) = node.cast::<RsPatBinding>() else {
            return TreeStatus::VisitChildren;
        };
        let Some(name) = binding.name(db) else {
            return TreeStatus::SkipChildren;
        };
        let result = pattern_processor.lazy(&name, VALUES, || {
            let in_pat_field = binding
                .parent(db)
                .is_some_and(|it| it.kind() == SyntaxKind::PAT_FIELD);
            let visible =
                (in_pat_field || !binding.is_reference_to_constant(db)) && hygiene_filter(&binding);
            visible.then(|| binding.clone().into())
        });
        if result {
            TreeStatus::Abort
        } else {
            TreeStatus::SkipChildren
        }
    })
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
    fn process(
        db: &RoverDb,
        expr: &PsiNode<RsExpr>,
        came_from: &PsiNode<RsNode>,
        ns: Namespaces,
        hygiene_filter: &dyn Fn(&PsiNode<RsPatBinding>) -> bool,
        processor: &mut RsResolveProcessor<'_>,
    ) -> bool {
        if expr.node_key() == came_from.node_key() {
            return false;
        }
        if let Some(let_expr) = expr.cast::<nodes::RsLetExpr>() {
            let Some(pat) = let_expr.syntax_node(db).pat() else {
                return false;
            };
            return process_pattern(
                db,
                &PsiNode::new(pat),
                came_from,
                ns,
                hygiene_filter,
                processor,
            );
        }
        if let Some(binary_expr) = expr.cast::<nodes::RsBinaryExpr>() {
            if let Some(right) = binary_expr.right(db)
                && process(
                    db,
                    &right,
                    came_from,
                    ns,
                    hygiene_filter,
                    processor,
                )
            {
                return true;
            }
            let Some(left) = binary_expr.left(db) else {
                return false;
            };
            return process(
                db,
                &left,
                came_from,
                ns,
                hygiene_filter,
                processor,
            );
        }
        false
    }

    let Some(expr) = expr else {
        return false;
    };
    if expr.node_key() == came_from.node_key() {
        return false;
    }
    let mut shadowing_processor =
        processor.wrap_with_shadowing_processor_and_immediately_update_scope(prev_scope, VALUES);
    process(
        db,
        expr,
        came_from,
        ns,
        hygiene_filter,
        &mut shadowing_processor,
    )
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
    let start = scope_start.psi();
    let hygiene_filter: HygieneFilter<'_> = if start.kind() == SyntaxKind::PATH && ns == VALUES {
        make_hygiene_filter(db, &start)
    } else {
        Box::new(|_| true)
    };
    let mut prev_scope = FxHashMap::default();
    // Declarations of types cannot refer to local variables and function parameters of the
    // enclosing blocks, so there is no need to switch to the AST to look for them.
    let mut locals_hidden = false;
    walk_up(
        db,
        &start,
        |it| AnyRsMod::can_cast(it.raw_kind()),
        true,
        |came_from, scope| {
            let Some(scope_mod) = scope.cast::<AnyRsMod>() else {
                let stop = process_with_shadowing_and_update_scope(
                    &mut prev_scope,
                    ns,
                    processor,
                    |it| {
                        process_lexical_declarations(
                            db,
                            scope,
                            came_from,
                            ns,
                            &*hygiene_filter,
                            ItemProcessingMode::WithPrivateImports,
                            locals_hidden,
                            it,
                        )
                    },
                );
                locals_hidden |= is_type_declaration_header(scope, came_from);
                return stop;
            };

            // `RsModInfo` already stored in `ctx` is reused.
            let mod_info = match ctx {
                Some(ctx) => ctx.get_containing_mod_info(&scope_mod).cloned(),
                None => get_mod_info(db, &AnyRsItemsOwner::from(scope_mod)),
            };
            let Some(mod_info) = mod_info else {
                return false;
            };

            let stop =
                process_with_shadowing_and_update_scope(&mut prev_scope, ns, processor, |it| {
                    process_item_declarations_using_mod_info(
                        db,
                        true,
                        &mod_info,
                        ns,
                        it,
                        ItemProcessingMode::WithPrivateImportsNExternCrates,
                    )
                });
            if stop {
                return true;
            }

            if let Some(prelude_mod_info) = find_prelude_using_mod_info(db, &mod_info) {
                return process_with_shadowing(&prev_scope, ns, processor, |it| {
                    process_item_declarations_using_mod_info(
                        db,
                        true,
                        &prelude_mod_info,
                        ns,
                        it,
                        ItemProcessingMode::WithoutPrivateImports,
                    )
                });
            }

            false
        },
    )
}

type HygieneFilter<'a> = Box<dyn Fn(&PsiNode<RsPatBinding>) -> bool + 'a>;

/// The main part of the [hygiene](https://rustc-dev-guide.rust-lang.org/macro-expansion.html#hygiene)
/// implementation: a binding is visible from `anchor` only if both come from the same macro
/// expansion (or both don't come from macros).
fn make_hygiene_filter<'a>(db: &'a RoverDb, anchor: &PsiNode<RsNode>) -> HygieneFilter<'a> {
    let anchor_file = if !anchor.is_expanded_from_macro(db) {
        // This branch prevents AST access.
        anchor.containing_file(db)
    } else {
        match anchor.find_macro_call_from_which_leaf_is_expanded(db) {
            Some(call) => call.containing_file(db),
            None => anchor.containing_file(db),
        }
    };
    let anchor_hygienic_scope = anchor_file.map(|it| unwrap_code_fragments(db, &it));

    Box::new(move |binding| {
        let Some(name_identifier) = binding.name_identifier(db) else {
            return false;
        };
        let binding_file = match name_identifier.find_macro_call_from_which_leaf_is_expanded(db) {
            Some(call) => call.containing_file(db),
            None => binding.containing_file(db),
        };
        let binding_hygienic_scope = binding_file.map(|it| unwrap_code_fragments(db, &it));
        anchor_hygienic_scope == binding_hygienic_scope
    })
}

fn unwrap_code_fragments(db: &RoverDb, file: &RsFileBase) -> RsFileBase {
    let mut file = file.clone();
    while let RsFileBase::CodeFragment(fragment) = &file {
        match fragment.context().containing_file(db) {
            Some(context_file) => file = context_file,
            None => break,
        }
    }
    file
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
