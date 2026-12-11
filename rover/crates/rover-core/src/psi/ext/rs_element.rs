//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsElement.kt

use std::borrow::Cow;
use std::iter;
use std::ops::Range;
use std::slice;
use std::sync::Arc;

use indexmap::IndexMap;

use rover_base::ids::{FileId, TreeId};
use rover_base::text::{TextRange, TextSize};
use rover_cargo::project::model::CargoProject;
use rover_cargo::project::workspace::{CargoWorkspace, Edition, Package, PackageOrigin, Target};
use rover_db::files::FileKind;
use rover_db::index::SourceRootKind;
use rover_db::{CacheKey, CacheNs, Deps, GlobalSearchScope, RoverDb};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::doc_syntax::RsDocCommentElementType;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{self, RsBlockExpr, RsPatBinding, RsPath};
use rover_syntax::ptr::NodeKey;
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken, TreeOrigin};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::token_type::RS_COMMENTS;
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;

use crate::crate_::impl_::{DoctestCrate, FakeDetachedCrate, FakeInvalidCrate};
use crate::crate_::{CrateExt, CrateGraphServiceExt, CratePersistentId, CrateRef, Dependency};
use crate::macros::{is_memory_expansion_file, macro_expansion_manager};
pub use crate::psi::element::{AnyRsElement, RsElement};
use crate::psi::element::{
    AnyRsMod, AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode, PsiNodeRepr, RsNode,
};
use crate::psi::ext::{
    AnyRsFieldsOwner, AnyRsFunctionOrLambda, AnyRsMacroDefinitionBase, PsiElementExt,
    PsiElementSyntaxElementExt, RsBlockExprExt, RsFieldsOwnerExt, RsFunctionOrLambdaExt,
    RsNamedElement, RsReferenceElement,
};
use crate::psi::rs_file::{RsFile, RsFileBase};
use crate::psi::rs_psi_impl_util::{LocalSearchScope, RsPsiImplUtil, SearchScope};
use crate::resolve::name_resolution::{process_local_variables, process_nested_scopes_upwards};
use crate::resolve::processors::{collect_names, pick_first_resolve_variant};
use crate::resolve::ref_::{
    RsFormatCaptureReference, RsMacroBodyReferenceDelegateImpl, RsReference,
    RsReferencesSearchExtensionImpl,
};
use crate::resolve::scope_entry::Namespaces;
use crate::resolve2::{DefMapService, FileInclusionPoint, find_file_inclusion_points_for};

pub trait RsElementExt: RsElement {
    /// The crate root module of the crate of the element's file.
    fn crate_root(&self, db: &RoverDb) -> Option<AnyRsMod>;

    fn cargo_project(&self, db: &RoverDb) -> Option<Arc<CargoProject>>;

    fn cargo_workspace(&self, db: &RoverDb) -> Option<CargoWorkspace>;

    fn containing_cargo_target(&self, db: &RoverDb) -> Option<Target> {
        self.containing_crate(db).cargo_target()
    }

    /// The crate of the element's file, a fake invalid crate if the file belongs to no crate.
    fn containing_crate(&self, db: &RoverDb) -> CrateRef;

    fn containing_cargo_package(&self, db: &RoverDb) -> Option<Package>;

    /// The element itself if it is a module, its containing module otherwise.
    fn containing_mod_or_self(&self, db: &RoverDb) -> Option<AnyRsMod>;

    /// Whether the element can be matched by a pattern like a constant: a constant, a static or
    /// a fieldless struct or enum variant.
    fn is_constant_like(&self, db: &RoverDb) -> bool;

    /// Whether the element is inside an `async` block or function.
    fn is_in_async_context(&self, db: &RoverDb) -> bool;

    fn find_dependency_crate_root(&self, db: &RoverDb, dependency_name: &str) -> Option<RsFile>;

    fn find_in_scope(&self, db: &RoverDb, name: &str, ns: Namespaces) -> Option<AnyRsElement>;

    fn get_local_variable_visible_bindings(
        &self,
        db: &RoverDb,
    ) -> FxHashMap<String, PsiNode<RsPatBinding>>;

    fn get_all_visible_bindings(&self, db: &RoverDb) -> FxHashSet<String>;

    /// Deletes the element and a following comma, or a preceding comma if there is no
    /// following one.
    fn delete_with_surrounding_comma(&self, db: &RoverDb, editor: &mut SyntaxEditor);

    /// Deletes the element, the whitespace and comments around it and a surrounding comma.
    fn delete_with_surrounding_comma_and_whitespace(&self, db: &RoverDb, editor: &mut SyntaxEditor);

    /// Like [`RsElementExt::delete_with_surrounding_comma`], but for `+` separators of bounds.
    fn delete_with_surrounding_plus(&self, db: &RoverDb, editor: &mut SyntaxEditor);

    fn delete_with_previous_whitespace(&self, db: &RoverDb, editor: &mut SyntaxEditor);

    fn search_references(
        &self,
        db: &RoverDb,
        scope: Option<GlobalSearchScope>,
    ) -> Vec<Box<dyn RsReference>>;

    /// The references to the element, the references from macro bodies replaced by the
    /// references in the macro expansions.
    fn search_references_after_expansion(&self, db: &RoverDb) -> Vec<Box<dyn RsReference>>;

    /// The references to the element and the `Self` references of the impls of the element.
    fn search_references_with_self(&self, db: &RoverDb) -> Vec<Box<dyn RsReference>>;
}

impl<T: RsElement + ?Sized> RsElementExt for T {
    fn crate_root(&self, db: &RoverDb) -> Option<AnyRsMod> {
        let file = containing_rs_file_skipping_code_fragments(db, self)?;
        file_cached_data(db, &file).crate_root.map(AnyRsMod::from)
    }

    fn cargo_project(&self, db: &RoverDb) -> Option<Arc<CargoProject>> {
        let file = containing_rs_file_skipping_code_fragments(db, self)?;
        file_cached_data(db, &file).cargo_project
    }

    fn cargo_workspace(&self, db: &RoverDb) -> Option<CargoWorkspace> {
        let file = containing_rs_file_skipping_code_fragments(db, self)?;
        file_cached_data(db, &file).cargo_workspace
    }

    fn containing_crate(&self, db: &RoverDb) -> CrateRef {
        match containing_rs_file_skipping_code_fragments(db, self) {
            Some(file) => file_cached_data(db, &file).crate_,
            None => FileCachedData::invalid().crate_,
        }
    }

    fn containing_cargo_package(&self, db: &RoverDb) -> Option<Package> {
        self.containing_cargo_target(db).map(|it| it.pkg().clone())
    }

    fn containing_mod_or_self(&self, db: &RoverDb) -> Option<AnyRsMod> {
        AnyRsMod::from_psi_node(self.psi()).or_else(|| self.containing_mod(db))
    }

    fn is_constant_like(&self, db: &RoverDb) -> bool {
        let psi = self.psi();
        psi.kind() == SyntaxKind::CONSTANT
            || AnyRsFieldsOwner::from_psi_node(psi)
                .is_some_and(|owner| RsFieldsOwnerExt::is_fieldless(&owner, db))
    }

    fn is_in_async_context(&self, db: &RoverDb) -> bool {
        for context in self.contexts(db) {
            match context.kind() {
                SyntaxKind::BLOCK_EXPR => {
                    if context
                        .cast::<RsBlockExpr>()
                        .is_some_and(|block| RsBlockExprExt::is_async(&block, db))
                    {
                        return true;
                    }
                }
                SyntaxKind::FUNCTION | SyntaxKind::LAMBDA_EXPR => {
                    return AnyRsFunctionOrLambda::from_psi_node(context)
                        .is_some_and(|it| RsFunctionOrLambdaExt::is_async(&it, db));
                }
                _ => {}
            }
        }
        false
    }

    fn find_dependency_crate_root(&self, db: &RoverDb, dependency_name: &str) -> Option<RsFile> {
        self.containing_crate(db)
            .find_dependency(dependency_name)?
            .root_mod(db)
    }

    fn find_in_scope(&self, db: &RoverDb, name: &str, ns: Namespaces) -> Option<AnyRsElement> {
        let scope = AnyRsElement::from_psi_node(self.psi())?;
        pick_first_resolve_variant(db, Some(name), |processor| {
            process_nested_scopes_upwards(db, &scope, ns, processor)
        })
    }

    fn get_local_variable_visible_bindings(
        &self,
        db: &RoverDb,
    ) -> FxHashMap<String, PsiNode<RsPatBinding>> {
        let mut bindings = FxHashMap::default();
        if let Some(place) = AnyRsElement::from_psi_node(self.psi()) {
            process_local_variables(db, &place, |variable| {
                if let Some(name) = variable.name(db) {
                    bindings.insert(name.to_string(), variable);
                }
            });
        }
        bindings
    }

    fn get_all_visible_bindings(&self, db: &RoverDb) -> FxHashSet<String> {
        let Some(scope) = AnyRsElement::from_psi_node(self.psi()) else {
            return FxHashSet::default();
        };
        collect_names(|processor| {
            process_nested_scopes_upwards(db, &scope, Namespaces::VALUES, processor)
        })
        .into_iter()
        .map(|name| name.to_string())
        .collect()
    }

    fn delete_with_surrounding_comma(&self, db: &RoverDb, editor: &mut SyntaxEditor) {
        let element = SyntaxElement::from(self.syntax(db));
        delete_neighbour_separator(&element, SyntaxKind::COMMA, editor);
        editor.delete(element);
    }

    fn delete_with_surrounding_comma_and_whitespace(
        &self,
        db: &RoverDb,
        editor: &mut SyntaxEditor,
    ) {
        let to_delete: Vec<SyntaxElement> = self
            .right_siblings(db)
            .take_while(is_whitespace_or_comment)
            .chain(self.left_siblings(db).take_while(is_whitespace_or_comment))
            .collect();
        for element in to_delete {
            editor.delete(element);
        }
        self.delete_with_surrounding_comma(db, editor);

        let element = SyntaxElement::from(self.syntax(db));
        let at_list_start = element.prev_sibling_or_token().is_none_or(|prev| {
            !is_whitespace_or_comment(&prev) && prev.kind() != SyntaxKind::COMMA.raw()
        });
        if at_list_start
            && let Some(comma) = element.get_next_non_comment_sibling()
            && comma.kind() == SyntaxKind::COMMA.raw()
            && let Some(space) = comma.next_sibling_or_token()
            && space.kind() == SyntaxKind::WHITE_SPACE.raw()
        {
            editor.delete(space);
        }
    }

    fn delete_with_surrounding_plus(&self, db: &RoverDb, editor: &mut SyntaxEditor) {
        let element = SyntaxElement::from(self.syntax(db));
        delete_neighbour_separator(&element, SyntaxKind::PLUS, editor);
        editor.delete(element);
    }

    fn delete_with_previous_whitespace(&self, db: &RoverDb, editor: &mut SyntaxEditor) {
        let element = SyntaxElement::from(self.syntax(db));
        match element.prev_sibling_or_token() {
            Some(whitespace) if whitespace.kind() == SyntaxKind::WHITE_SPACE.raw() => {
                editor.delete_all(whitespace..=element);
            }
            _ => editor.delete(element),
        }
    }

    fn search_references(
        &self,
        db: &RoverDb,
        scope: Option<GlobalSearchScope>,
    ) -> Vec<Box<dyn RsReference>> {
        let Some(target) = AnyRsElement::from_psi_node(self.psi()) else {
            return Vec::new();
        };
        let scope = scope.map(SearchScope::Global);
        references_search(db, &target, scope.as_ref(), false)
    }

    fn search_references_after_expansion(&self, db: &RoverDb) -> Vec<Box<dyn RsReference>> {
        let psi = self.psi();
        let references = if psi.kind() == SyntaxKind::PAT_BINDING {
            let Some(target) = AnyRsElement::from_psi_node(psi.clone()) else {
                return Vec::new();
            };
            let owner = iter::successors(psi.context(db), |node| node.context(db)).find(|node| {
                matches!(
                    node.kind(),
                    SyntaxKind::BLOCK | SyntaxKind::FUNCTION | SyntaxKind::LAMBDA_EXPR
                )
            });
            let scope = match owner {
                Some(owner) => SearchScope::Local(LocalSearchScope::new(owner)),
                None => match self.containing_file(db) {
                    Some(file) => file_search_scope(&file),
                    None => return Vec::new(),
                },
            };
            references_search(db, &target, Some(&scope), true)
        } else {
            self.search_references(db, None)
        };
        let mut result = Vec::with_capacity(references.len());
        for reference in references {
            let delegates = reference
                .downcast_ref::<RsMacroBodyReferenceDelegateImpl>()
                .map(|delegate| delegate.delegates(db));
            match delegates {
                Some(delegates) => result.extend(delegates),
                None => result.push(reference),
            }
        }
        result
    }

    fn search_references_with_self(&self, db: &RoverDb) -> Vec<Box<dyn RsReference>> {
        let mut references = self.search_references(db, None);
        let self_references: Vec<_> = references
            .iter()
            .flat_map(|reference| find_self_references(db, reference.as_ref()))
            .collect();
        references.extend(self_references);
        references
    }
}

fn is_whitespace_or_comment(element: &SyntaxElement) -> bool {
    element.kind() == SyntaxKind::WHITE_SPACE.raw() || RS_COMMENTS.contains(element.kind())
}

/// Deletes the separator `kind` following `element`, or preceding it if none follows.
fn delete_neighbour_separator(
    element: &SyntaxElement,
    kind: SyntaxKind,
    editor: &mut SyntaxEditor,
) {
    if let Some(following) = element.get_next_non_comment_sibling()
        && following.kind() == kind.raw()
    {
        editor.delete(following);
    } else if let Some(preceding) = element.get_prev_non_comment_sibling()
        && preceding.kind() == kind.raw()
    {
        editor.delete(preceding);
    }
}

fn containing_rs_file_skipping_code_fragments(
    db: &RoverDb,
    element: &(impl PsiElement + ?Sized),
) -> Option<RsFile> {
    element
        .containing_file(db)?
        .rs_file_skipping_code_fragments(db)
}

/// The data about the crate of a Rust file, IntelliJ-Rust's private `CachedData` of `RsFile`.
#[derive(Clone)]
struct FileCachedData {
    cargo_project: Option<Arc<CargoProject>>,
    cargo_workspace: Option<CargoWorkspace>,
    crate_root: Option<RsFile>,
    crate_: CrateRef,
}

impl FileCachedData {
    fn of_crate(db: &RoverDb, crate_: CrateRef) -> FileCachedData {
        FileCachedData {
            cargo_project: crate_.cargo_project(),
            cargo_workspace: crate_.cargo_workspace(),
            crate_root: crate_.root_mod(db),
            crate_,
        }
    }

    fn of_fake_crate(crate_: CrateRef) -> FileCachedData {
        FileCachedData {
            cargo_project: None,
            cargo_workspace: None,
            crate_root: None,
            crate_,
        }
    }

    fn invalid() -> FileCachedData {
        FileCachedData::of_fake_crate(Arc::new(FakeInvalidCrate::new()))
    }
}

const FILE_CACHED_DATA: CacheNs = CacheNs::new("RsFile.cachedData");

fn file_cached_data(db: &RoverDb, file: &RsFile) -> FileCachedData {
    match file.original_file(db) {
        RsFileBase::File(original) if original != *file => return file_cached_data(db, &original),
        RsFileBase::CodeFragment(_) => return FileCachedData::invalid(),
        RsFileBase::File(_) => {}
    }
    let tree_id = file.tree_id();
    db.cached(
        CacheKey::new(FILE_CACHED_DATA, tree_id),
        Deps::RUST_STRUCTURE | Deps::DEPS_STRUCTURE | Deps::CARGO,
        || compute_file_cached_data(db, file),
    )
}

fn compute_file_cached_data(db: &RoverDb, file: &RsFile) -> FileCachedData {
    let origin = match file.psi_node().repr() {
        PsiNodeRepr::Stub { file_id, .. } => TreeOrigin::Physical(*file_id),
        PsiNodeRepr::Ast(node) => node.syntax().origin().clone(),
    };
    match origin {
        TreeOrigin::Doctest { host_file, .. } => doctest_cached_data(db, file, host_file),
        origin => match origin.file_id() {
            Some(file_id) if !is_memory_expansion_file(db, file_id) => {
                physical_file_cached_data(db, file, file_id)
            }
            _ => in_memory_file_cached_data(db, file),
        },
    }
}

fn detached_cached_data(db: &RoverDb, file: &RsFile) -> FileCachedData {
    let dependencies = stdlib_dependencies(db);
    let crate_: CrateRef = Arc::new(FakeDetachedCrate::new(
        db,
        file.clone(),
        DefMapService::get_next_non_cargo_crate_id(),
        dependencies,
    ));
    let project = file
        .path(db)
        .and_then(|path| db.cargo_projects()?.find_project_for_file(&path));
    let workspace = project.as_ref().and_then(|it| it.workspace().cloned());
    FileCachedData {
        cargo_project: project,
        cargo_workspace: workspace,
        crate_root: None,
        crate_,
    }
}

fn stdlib_dependencies(db: &RoverDb) -> Vec<Dependency> {
    db.crate_graph()
        .top_sorted_crates(db)
        .iter()
        .filter(|it| it.origin() == PackageOrigin::Stdlib)
        .map(|it| Dependency::new(it.norm_name(), it.clone()))
        .collect()
}

/// A file that is not part of the file system, e.g. an in-memory macro expansion, takes the
/// data of the file of its context.
fn in_memory_file_cached_data(db: &RoverDb, file: &RsFile) -> FileCachedData {
    let context_file = file
        .psi()
        .context(db)
        .and_then(|context| containing_rs_file_skipping_code_fragments(db, &context))
        .filter(|context_file| context_file != file);
    match context_file {
        Some(context_file) => file_cached_data(db, &context_file),
        None => {
            let crate_ =
                FakeDetachedCrate::new(db, file.clone(), CratePersistentId(u32::MAX), Vec::new());
            FileCachedData::of_fake_crate(Arc::new(crate_))
        }
    }
}

fn physical_file_cached_data(db: &RoverDb, file: &RsFile, file_id: FileId) -> FileCachedData {
    if db.source_root(file_id) == SourceRootKind::MacroExpansion {
        let crate_ = macro_expansion_manager(db)
            .get_crate_for_expansion_file(db, file_id)
            .and_then(|id| db.crate_graph().find_crate_by_id(db, id));
        return match crate_ {
            Some(crate_) => FileCachedData::of_crate(db, crate_),
            None => FileCachedData::invalid(),
        };
    }

    // The file can be not a module: it can be included with the `include!()` macro.
    let inclusion_points = find_file_inclusion_points_for(db, file);
    if let Some(inclusion_point) = pick_single_inclusion_point(&inclusion_points) {
        return match db
            .crate_graph()
            .find_crate_by_id(db, inclusion_point.mod_data.crate_)
        {
            Some(crate_) => FileCachedData::of_crate(db, crate_),
            None => FileCachedData::invalid(),
        };
    }

    // The file is not included in the module structure of the project, i.e. its most parent
    // module is not a crate root of any target. Still, it is useful to know its Cargo project.
    detached_cached_data(db, file)
}

/// A Rust file can be included in multiple places, but only one inclusion point is supported.
fn pick_single_inclusion_point(points: &[FileInclusionPoint]) -> Option<&FileInclusionPoint> {
    points.iter().min_by_key(|point| point.mod_data.crate_)
}

fn doctest_cached_data(db: &RoverDb, file: &RsFile, host_file: FileId) -> FileCachedData {
    let Some(host) = RsFile::from_file_id(db, host_file) else {
        return detached_cached_data(db, file);
    };
    let cached = file_cached_data(db, &host);
    // A doctest file is a crate root, so that absolute paths inside it resolve to the
    // `extern crate` declaration of the doctest.
    let crate_ = DoctestCrate::in_crate(db, cached.crate_, file.clone());
    FileCachedData {
        cargo_project: cached.cargo_project,
        cargo_workspace: cached.cargo_workspace,
        crate_root: Some(file.clone()),
        crate_: Arc::new(crate_),
    }
}

/// The search scope of `file`.
fn file_search_scope(file: &RsFileBase) -> SearchScope {
    match file.psi().file_id() {
        Some(file_id) => SearchScope::Global(GlobalSearchScope::files([file_id])),
        None => SearchScope::Local(LocalSearchScope::new(file.psi())),
    }
}

/// The scope `element` can be referenced from, IntelliJ's `getUseScope`.
fn use_scope(db: &RoverDb, element: &AnyRsElement) -> SearchScope {
    let scope = match element.kind() {
        SyntaxKind::TYPE_PARAMETER
        | SyntaxKind::LIFETIME_PARAMETER
        | SyntaxKind::CONST_PARAMETER
        | SyntaxKind::LIFETIME => RsPsiImplUtil::get_parameter_use_scope(db, element),
        SyntaxKind::TRAIT_ITEM
        | SyntaxKind::CONSTANT
        | SyntaxKind::EXTERN_CRATE_ITEM
        | SyntaxKind::NAMED_FIELD_DECL
        | SyntaxKind::FUNCTION
        | SyntaxKind::TUPLE_FIELD_DECL
        | SyntaxKind::MOD_DECL_ITEM
        | SyntaxKind::TYPE_ALIAS
        | SyntaxKind::STRUCT_ITEM
        | SyntaxKind::ENUM_ITEM
        | SyntaxKind::ENUM_VARIANT
        | SyntaxKind::MOD_ITEM
        | SyntaxKind::MACRO_2 => RsPsiImplUtil::get_declaration_use_scope(db, element),
        SyntaxKind::MACRO => RsPsiImplUtil::get_macro_rules_use_scope(db, element),
        SyntaxKind::MACRO_BINDING => {
            element
                .context_strict::<AnyRsMacroDefinitionBase>(db)
                .map(|owner| {
                    SearchScope::Local(RsPsiImplUtil::local_or_macro_search_scope(db, &owner))
                })
        }
        SyntaxKind::PAT_BINDING => {
            let owner =
                iter::successors(element.context(db), |node| node.context(db)).find(|node| {
                    matches!(
                        node.kind(),
                        SyntaxKind::BLOCK | SyntaxKind::FUNCTION | SyntaxKind::LAMBDA_EXPR
                    )
                });
            owner.map(|owner| {
                SearchScope::Local(RsPsiImplUtil::local_or_macro_search_scope(db, &owner))
            })
        }
        // `self` can only be referred to from the body of its method
        SyntaxKind::SELF_PARAMETER => {
            iter::successors(element.context(db), |node| node.context(db))
                .find(|node| node.kind() == SyntaxKind::FUNCTION)
                .map(|function| {
                    SearchScope::Local(RsPsiImplUtil::local_or_macro_search_scope(db, &function))
                })
        }
        _ => None,
    };
    scope.unwrap_or(SearchScope::Global(GlobalSearchScope::All))
}

/// The roots of the trees whose tokens `scope` contains, among the files accepted by
/// `file_filter`. The files of a global scope must also contain `word`. Files are parsed only
/// if they pass the filters.
fn scope_roots(
    db: &RoverDb,
    scope: &SearchScope,
    file_filter: &dyn Fn(FileId) -> bool,
    word: &str,
) -> Vec<SyntaxNode> {
    match scope {
        SearchScope::Local(local) => local
            .scope
            .iter()
            .filter(|element| element.file_id().is_none_or(file_filter))
            .filter_map(|element| element.try_syntax(db))
            .collect(),
        SearchScope::Union(scopes) => scopes
            .iter()
            .flat_map(|it| scope_roots(db, it, file_filter, word))
            .collect(),
        SearchScope::Global(GlobalSearchScope::Files(files)) => files
            .iter()
            .copied()
            .filter(|&file_id| {
                file_filter(file_id)
                    && file_in_scope(db, scope, file_id)
                    && may_contain_word(db, file_id, word)
            })
            .filter_map(|file_id| db.rust_syntax(file_id))
            .collect(),
        SearchScope::Global(_) | SearchScope::Directory { .. } => db
            .files()
            .file_ids()
            .into_iter()
            .filter(|&file_id| {
                file_in_scope(db, scope, file_id)
                    && file_filter(file_id)
                    && may_contain_word(db, file_id, word)
            })
            .filter_map(|file_id| db.rust_syntax(file_id))
            .collect(),
    }
}

/// Whether the text of `file_id` contains `word`, checked before parsing the file.
fn may_contain_word(db: &RoverDb, file_id: FileId, word: &str) -> bool {
    db.file_text(file_id)
        .is_some_and(|text| text.contains(word))
}

/// The roots of the trees whose tokens both `scope` and `restriction` may contain, among the
/// files containing `word`. The roots come from the narrower of the two scopes, so that a
/// local `restriction` (like the body of a function) is searched without parsing any other
/// file, and a crate-restricted one without parsing the files of unrelated crates.
fn search_roots(
    db: &RoverDb,
    scope: &SearchScope,
    restriction: Option<&SearchScope>,
    word: &str,
) -> Vec<SyntaxNode> {
    match restriction {
        None => scope_roots(db, scope, &|_| true, word),
        Some(restriction) if breadth(restriction) < breadth(scope) => scope_roots(
            db,
            restriction,
            &|file_id| may_contain_file(db, scope, file_id),
            word,
        ),
        Some(restriction) => scope_roots(
            db,
            scope,
            &|file_id| may_contain_file(db, restriction, file_id),
            word,
        ),
    }
}

/// How many roots enumerating `scope` takes: subtrees only, an explicit set of files, or a
/// walk over all files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum ScopeBreadth {
    Local,
    Files,
    AllFiles,
}

fn breadth(scope: &SearchScope) -> ScopeBreadth {
    match scope {
        SearchScope::Local(_) => ScopeBreadth::Local,
        SearchScope::Global(GlobalSearchScope::Files(_)) => ScopeBreadth::Files,
        SearchScope::Global(_) | SearchScope::Directory { .. } => ScopeBreadth::AllFiles,
        SearchScope::Union(scopes) => scopes
            .iter()
            .map(breadth)
            .max()
            .unwrap_or(ScopeBreadth::Local),
    }
}

/// Whether some tokens of `file_id` can be in `scope`.
fn may_contain_file(db: &RoverDb, scope: &SearchScope, file_id: FileId) -> bool {
    match scope {
        SearchScope::Local(local) => local
            .scope
            .iter()
            .any(|element| element.file_id().is_none_or(|it| it == file_id)),
        SearchScope::Union(scopes) => scopes.iter().any(|it| may_contain_file(db, it, file_id)),
        SearchScope::Global(_) | SearchScope::Directory { .. } => file_in_scope(db, scope, file_id),
    }
}

fn file_in_scope(db: &RoverDb, scope: &SearchScope, file_id: FileId) -> bool {
    let Some(data) = db.file_data(file_id) else {
        return false;
    };
    if data.kind() != FileKind::Rust {
        return false;
    }
    match scope {
        SearchScope::Global(global) => global.contains(file_id, data.source_root()),
        SearchScope::Directory {
            path,
            with_subdirectories,
        } => {
            let file_path = data.path();
            if *with_subdirectories {
                file_path.starts_with(path)
            } else {
                file_path.parent().as_ref() == Some(path)
            }
        }
        SearchScope::Local(_) => false,
        SearchScope::Union(scopes) => scopes.iter().any(|it| file_in_scope(db, it, file_id)),
    }
}

fn scope_contains_token(db: &RoverDb, scope: &SearchScope, token: &SyntaxToken) -> bool {
    match scope {
        SearchScope::Local(local) => local.scope.iter().any(|element| {
            element.tree_id() == token.tree_id()
                && element.text_range().contains_range(token.text_range())
        }),
        SearchScope::Union(scopes) => scopes.iter().any(|it| scope_contains_token(db, it, token)),
        SearchScope::Global(_) | SearchScope::Directory { .. } => token
            .file_id()
            .is_some_and(|file_id| file_in_scope(db, scope, file_id)),
    }
}

/// The names the references to `element` can be found by.
fn search_words(db: &RoverDb, element: &AnyRsElement) -> Vec<SmolStr> {
    if let Some(file) = RsFile::from_psi_node(element.psi()) {
        // The references to a `mod.rs` file are found by the name of its directory.
        if file.is_mod_rs_file(db) {
            return Vec::new();
        }
        return file
            .path(db)
            .map(|path| SmolStr::new(path.name_without_extension()))
            .into_iter()
            .collect();
    }
    AnyRsNamedElement::from_psi_node(element.psi())
        .and_then(|it| it.name(db))
        .into_iter()
        .collect()
}

/// The references to any of `targets` in `scope`, each target limited to its own use scope.
///
/// Targets found by the same word, like a trait member and the members of its impls, are
/// searched in a single pass: every occurrence of the word is resolved once, and only if the
/// use scope of some target contains it. As the use scope of an impl member only covers the
/// crates depending on the crate of the impl, the call sites in other crates are skipped
/// without being resolved.
pub fn search_references_to_any(
    db: &RoverDb,
    targets: &[AnyRsElement],
    scope: Option<GlobalSearchScope>,
) -> Vec<Box<dyn RsReference>> {
    let scope = scope.map(SearchScope::Global);
    references_search_all(db, targets, scope.as_ref(), false)
}

/// The references to `target` in `scope`, or in its use scope if `scope` is `None`, IntelliJ's
/// `ReferencesSearch`. Unless `ignore_access_scope`, the search is also limited to the use
/// scope of `target`.
fn references_search(
    db: &RoverDb,
    target: &AnyRsElement,
    scope: Option<&SearchScope>,
    ignore_access_scope: bool,
) -> Vec<Box<dyn RsReference>> {
    references_search_all(db, slice::from_ref(target), scope, ignore_access_scope)
}

fn references_search_all(
    db: &RoverDb,
    targets: &[AnyRsElement],
    scope: Option<&SearchScope>,
    ignore_access_scope: bool,
) -> Vec<Box<dyn RsReference>> {
    let targets: Vec<SearchTarget> = targets
        .iter()
        .filter_map(|target| SearchTarget::new(db, target, scope, ignore_access_scope))
        .collect();
    let mut by_word: IndexMap<SmolStr, Vec<&SearchTarget>> = IndexMap::default();
    for target in &targets {
        for word in search_words(db, &target.element) {
            let group = by_word.entry(word).or_default();
            if !group.iter().any(|it| it.element == target.element) {
                group.push(target);
            }
        }
    }

    let mut search = ReferencesSearch {
        db,
        seen: FxHashSet::default(),
        searched_format_strings: FxHashSet::default(),
        references: Vec::new(),
    };
    for (word, group) in &by_word {
        let roots = outermost_roots(group.iter().flat_map(|target| target.roots(db, word)));
        search.search_word(word, group, &roots);
    }
    for target in &targets {
        let global_scope = match &target.primary {
            SearchScope::Global(global) => global.clone(),
            _ => GlobalSearchScope::All,
        };
        for request in
            RsReferencesSearchExtensionImpl::process_query(db, &target.element, &global_scope)
        {
            let request_scope = SearchScope::Global(request.scope.clone());
            let roots: Vec<SyntaxNode> =
                search_roots(db, &request_scope, target.secondary.as_ref(), &request.word)
                    .into_iter()
                    .filter(|root| {
                        root.file_id()
                            .is_none_or(|file_id| may_contain_file(db, &target.primary, file_id))
                    })
                    .collect();
            let request_target = SearchTarget {
                element: request.search_target,
                primary: target.primary.clone(),
                secondary: target.secondary.clone(),
            };
            search.search_word(&request.word, &[&request_target], &roots);
        }
    }
    search.references
}

/// An element whose references are searched, with the scopes its references can be in.
struct SearchTarget {
    element: AnyRsElement,
    primary: SearchScope,
    /// The use scope of the element when the search has an explicit scope.
    secondary: Option<SearchScope>,
}

impl SearchTarget {
    fn new(
        db: &RoverDb,
        element: &AnyRsElement,
        scope: Option<&SearchScope>,
        ignore_access_scope: bool,
    ) -> Option<SearchTarget> {
        let access_scope =
            (scope.is_none() || !ignore_access_scope).then(|| use_scope(db, element));
        let (primary, secondary) = match (scope, access_scope) {
            (Some(scope), access_scope) => (scope.clone(), access_scope),
            (None, Some(access_scope)) => (access_scope, None),
            (None, None) => return None,
        };
        Some(SearchTarget {
            element: element.clone(),
            primary,
            secondary,
        })
    }

    fn contains(&self, db: &RoverDb, token: &SyntaxToken) -> bool {
        scope_contains_token(db, &self.primary, token)
            && self
                .secondary
                .as_ref()
                .is_none_or(|it| scope_contains_token(db, it, token))
    }

    fn roots(&self, db: &RoverDb, word: &str) -> Vec<SyntaxNode> {
        search_roots(db, &self.primary, self.secondary.as_ref(), word)
    }
}

/// `roots` without duplicates and without the roots inside other roots, so that no
/// occurrence is visited twice.
fn outermost_roots(roots: impl IntoIterator<Item = SyntaxNode>) -> Vec<SyntaxNode> {
    let mut by_tree: IndexMap<TreeId, Vec<SyntaxNode>> = IndexMap::default();
    for root in roots {
        let tree_roots = by_tree.entry(root.tree_id()).or_default();
        let range = root.text_range();
        if tree_roots
            .iter()
            .any(|it| it.text_range().contains_range(range))
        {
            continue;
        }
        tree_roots.retain(|it| !range.contains_range(it.text_range()));
        tree_roots.push(root);
    }
    by_tree.into_values().flatten().collect()
}

struct ReferencesSearch<'a> {
    db: &'a RoverDb,
    seen: FxHashSet<(NodeKey, TextRange)>,
    /// The string literals whose captured identifiers named like the searched word were
    /// collected.
    searched_format_strings: FxHashSet<(NodeKey, SmolStr)>,
    references: Vec<Box<dyn RsReference>>,
}

impl ReferencesSearch<'_> {
    /// Collects the references to `targets` among the occurrences of `word` in `roots`: the
    /// references of the elements around an occurrence whose range contains the occurrence.
    /// An occurrence is resolved only if it is in the scope of some target.
    fn search_word(&mut self, word: &str, targets: &[&SearchTarget], roots: &[SyntaxNode]) {
        if word.is_empty() {
            return;
        }
        let db = self.db;
        let mut candidates: Vec<&SearchTarget> = Vec::with_capacity(targets.len());
        for root in roots {
            let file_text = loaded_file_text(db, root);
            let text = file_text
                .as_deref()
                .and_then(|it| it.get(Range::from(root.text_range())))
                .map_or_else(|| Cow::Owned(root.text()), Cow::Borrowed);
            let root_start = root.text_range().start();
            for (index, _) in text.match_indices(word) {
                let offset = root_start + TextSize::new(index as u32);
                let Some(mut token) = root.token_at_offset(offset).right_biased() else {
                    continue;
                };
                if let Some(doc) = RsDocCommentElementType::contents(&token)
                    && let Some(doc_token) = doc.token_at_offset(offset).right_biased()
                {
                    token = doc_token;
                }
                if is_string_literal(&token) {
                    candidates.clear();
                    candidates.extend(targets.iter().filter(|it| it.contains(db, &token)));
                    if !candidates.is_empty() {
                        self.search_format_string(&token, word, &candidates);
                    }
                    continue;
                }
                let token_text = token.text();
                let (prefix_len, bare_text) = match token_text.strip_prefix("r#") {
                    Some(bare) => (2, bare),
                    None => (0, token_text),
                };
                if bare_text != word
                    || token.text_range().start() + TextSize::new(prefix_len) != offset
                {
                    continue;
                }
                candidates.clear();
                candidates.extend(targets.iter().filter(|it| it.contains(db, &token)));
                if candidates.is_empty() {
                    continue;
                }
                for ancestor in token.parent_ancestors() {
                    let is_root = ancestor == *root;
                    let element = PsiNode::new(RsNode::from(ancestor));
                    let offset_in_element = offset - element.text_range().start();
                    if let Some(reference) = references_of(db, &element) {
                        let range = reference.range_in_element(db);
                        if range.contains_inclusive(offset_in_element)
                            && candidates
                                .iter()
                                .any(|it| reference.is_reference_to(db, &it.element))
                            && self.seen.insert((element.node_key(), range))
                        {
                            self.references.push(reference);
                        }
                    }
                    if is_root {
                        break;
                    }
                }
            }
        }
    }
}

impl ReferencesSearch<'_> {
    /// Collects the references to `targets` from the identifiers named `word` captured by the
    /// string literal `token` if it is a format string.
    fn search_format_string(&mut self, token: &SyntaxToken, word: &str, targets: &[&SearchTarget]) {
        let Some(literal) = token.parent().and_then(nodes::RsLitExpr::cast) else {
            return;
        };
        let literal = PsiNode::new(literal);
        if !self
            .searched_format_strings
            .insert((literal.node_key(), SmolStr::new(word)))
        {
            return;
        }
        for reference in RsFormatCaptureReference::of_literal(self.db, &literal) {
            if reference.name() != word {
                continue;
            }
            let range = reference.range_in_element(self.db);
            if targets
                .iter()
                .any(|it| reference.is_reference_to(self.db, &it.element))
                && self.seen.insert((literal.node_key(), range))
            {
                self.references.push(Box::new(reference));
            }
        }
    }
}

/// The text of the file `node` is in if `node` belongs to the loaded syntax tree of that file,
/// so that the ranges of the tree are the ranges of the text. `None` for the nodes of macro
/// expansions, code fragments and trees of other versions of the file.
fn loaded_file_text(db: &RoverDb, node: &SyntaxNode) -> Option<Arc<str>> {
    let TreeOrigin::Physical(file_id) = *node.origin() else {
        return None;
    };
    let text = db.file_text(file_id)?;
    let loaded = db.loaded_rust_syntax(file_id)?;
    loaded
        .green()
        .ptr_eq(node.tree_root().green())
        .then_some(text)
}

fn is_string_literal(token: &SyntaxToken) -> bool {
    matches!(
        SyntaxKind::from_raw(token.kind()),
        Some(SyntaxKind::STRING_LITERAL | SyntaxKind::RAW_STRING_LITERAL)
    )
}

/// The reference of `element`, if it is an element that has one.
fn references_of(db: &RoverDb, element: &PsiNode<RsNode>) -> Option<Box<dyn RsReference>> {
    macro_rules! reference_of {
        ($($kind:ident => $node:ident,)+) => {
            match SyntaxKind::from_raw(element.raw_kind())? {
                $(SyntaxKind::$kind => {
                    RsReferenceElement::reference(&element.cast::<nodes::$node>()?, db)
                })+
                SyntaxKind::PATH => {
                    RsReferenceElement::reference(&element.cast::<nodes::RsPath>()?, db)
                        .map(|it| it as Box<dyn RsReference>)
                }
                _ => None,
            }
        };
    }
    reference_of! {
        PAT_BINDING => RsPatBinding,
        METHOD_CALL => RsMethodCall,
        FIELD_LOOKUP => RsFieldLookup,
        STRUCT_LITERAL_FIELD => RsStructLiteralField,
        LABEL => RsLabel,
        LIFETIME => RsLifetime,
        MACRO_REFERENCE => RsMacroReference,
        EXTERN_CRATE_ITEM => RsExternCrateItem,
        MOD_DECL_ITEM => RsModDeclItem,
        BINARY_OP => RsBinaryOp,
        INDEX_EXPR => RsIndexExpr,
        MACRO_BODY_IDENT => RsMacroBodyIdent,
        MACRO_BODY_QUOTE_IDENT => RsMacroBodyQuoteIdent,
        PAT_FIELD_FULL => RsPatFieldFull,
    }
}

/// ```ignore
/// impl Foo {
///      ~~~~ `reference`
///     fn new() -> Self { ... }
///                 ~~~~ result
/// }
/// ```
fn find_self_references(db: &RoverDb, reference: &dyn RsReference) -> Vec<Box<dyn RsReference>> {
    let Some(impl_path) = AnyRsElement::cast::<PsiNode<RsPath>>(&reference.element()) else {
        return Vec::new();
    };
    let Some(impl_type) = impl_path
        .parent(db)
        .and_then(|it| it.cast::<nodes::RsPathType>())
    else {
        return Vec::new();
    };
    let Some(impl_) = impl_type
        .parent(db)
        .and_then(|it| it.cast::<nodes::RsImplItem>())
    else {
        return Vec::new();
    };
    if impl_.type_reference(db).map(|it| it.node_key()) != Some(impl_type.node_key()) {
        return Vec::new();
    }

    let impl_element = AnyRsElement::from(impl_.clone());
    impl_
        .syntax(db)
        .descendants_with_tokens()
        .filter_map(SyntaxElement::into_token)
        .filter(|token| token.kind() == SyntaxKind::CSELF.raw())
        .filter_map(|token| {
            let path = PsiNode::new(RsNode::from(token.parent()?)).cast::<RsPath>()?;
            RsReferenceElement::reference(&path, db)
        })
        .filter(|reference| reference.resolve(db).as_ref() == Some(&impl_element))
        .map(|reference| reference as Box<dyn RsReference>)
        .collect()
}

/// Extensions of elements that need not be Rust elements, like tokens' parents.
pub trait RsElementPsiElementExt: PsiElement {
    /// The edition of the crate of the nearest Rust element among the contexts.
    fn edition(&self, db: &RoverDb) -> Option<Edition>;

    fn is_at_least_edition_2018(&self, db: &RoverDb) -> bool {
        self.is_at_least_edition(db, Edition::Edition2018)
    }

    fn is_at_least_edition_2021(&self, db: &RoverDb) -> bool {
        self.is_at_least_edition(db, Edition::Edition2021)
    }

    fn is_at_least_edition_2024(&self, db: &RoverDb) -> bool {
        self.is_at_least_edition(db, Edition::Edition2024)
    }

    fn is_at_least_edition(&self, db: &RoverDb, ed: Edition) -> bool {
        self.edition(db).unwrap_or(Edition::default()) >= ed
    }
}

impl<T: PsiElement + ?Sized> RsElementPsiElementExt for T {
    fn edition(&self, db: &RoverDb) -> Option<Edition> {
        let element = self.context_or_self::<AnyRsElement>(db)?;
        Some(element.containing_crate(db).edition())
    }
}

/// Extensions of files and directories, IntelliJ's `PsiFileSystemItem`.
pub trait RsElementFileIdExt {
    fn find_cargo_project(&self, db: &RoverDb) -> Option<Arc<CargoProject>>;

    fn find_cargo_package(&self, db: &RoverDb) -> Option<Package>;
}

impl RsElementFileIdExt for FileId {
    fn find_cargo_project(&self, db: &RoverDb) -> Option<Arc<CargoProject>> {
        if let Some(file) = RsFile::from_file_id(db, *self) {
            return file_cached_data(db, &file).cargo_project;
        }
        let path = db.file_path(*self)?;
        db.cargo_projects()?.find_project_for_file(&path)
    }

    fn find_cargo_package(&self, db: &RoverDb) -> Option<Package> {
        if let Some(file) = RsFile::from_file_id(db, *self) {
            return file_cached_data(db, &file)
                .crate_
                .cargo_target()
                .map(|target| target.pkg().clone());
        }
        let path = db.file_path(*self)?;
        db.cargo_projects()?.find_package_for_file(&path)
    }
}

#[cfg(test)]
mod tests {
    use rover_syntax::generated::nodes::{RsEnumVariant, RsNamedFieldDecl, RsStructItem};

    use super::*;
    use crate::psi::element::test_utils::*;

    fn edited_text(
        db: &RoverDb,
        text: &str,
        nth_field: usize,
        edit: impl FnOnce(&PsiNode<RsNamedFieldDecl>, &mut SyntaxEditor),
    ) -> String {
        let file_id = add_file(db, "/lib.rs", text);
        let root = db.rust_syntax(file_id).unwrap();
        let field = root
            .descendants()
            .filter_map(<RsNamedFieldDecl as AstNode>::cast)
            .nth(nth_field)
            .map(PsiNode::new)
            .unwrap();
        let mut editor = SyntaxEditor::new(root);
        edit(&field, &mut editor);
        editor
            .finish_text_edit()
            .try_apply(text)
            .expect("invariant: the edit applies to the edited text")
    }

    #[test]
    fn delete_with_surrounding_comma_prefers_following_comma() {
        let db = db_with_stubs();
        let text = "struct S { a: i32, b: u8, c: u8 }";
        let result = edited_text(&db, text, 1, |it, editor| {
            it.delete_with_surrounding_comma(&db, editor)
        });
        assert_eq!(result, "struct S { a: i32,  c: u8 }");
    }

    #[test]
    fn delete_with_surrounding_comma_falls_back_to_preceding_comma() {
        let db = db_with_stubs();
        let text = "struct S { a: i32, b: u8 }";
        let result = edited_text(&db, text, 1, |it, editor| {
            it.delete_with_surrounding_comma(&db, editor)
        });
        assert_eq!(result, "struct S { a: i32  }");
    }

    #[test]
    fn delete_with_surrounding_comma_skips_comments() {
        let db = db_with_stubs();
        let text = "struct S { a: i32 /* c */, b: u8 }";
        let result = edited_text(&db, text, 0, |it, editor| {
            it.delete_with_surrounding_comma(&db, editor)
        });
        assert_eq!(result, "struct S {  /* c */ b: u8 }");
    }

    #[test]
    fn delete_with_surrounding_comma_and_whitespace_removes_whitespace_and_comments() {
        let db = db_with_stubs();
        let text = "struct S { a: i32, /* c */ b: u8, c: u8 }";
        let result = edited_text(&db, text, 1, |it, editor| {
            it.delete_with_surrounding_comma_and_whitespace(&db, editor)
        });
        assert_eq!(result, "struct S { a: i32, c: u8 }");
    }

    #[test]
    fn delete_with_previous_whitespace() {
        let db = db_with_stubs();
        let text = "struct S { a: i32, b: u8 }";
        let result = edited_text(&db, text, 1, |it, editor| {
            it.delete_with_previous_whitespace(&db, editor)
        });
        assert_eq!(result, "struct S { a: i32, }");
    }

    #[test]
    fn delete_with_surrounding_plus() {
        let db = db_with_stubs();
        let file_id = add_file(&db, "/lib.rs", "fn f<T: A + B + C>() {}");
        let root = db.rust_syntax(file_id).unwrap();
        let bound = root
            .descendants()
            .filter(|it| it.kind() == SyntaxKind::POLYBOUND.raw())
            .nth(2)
            .unwrap();
        let mut editor = SyntaxEditor::new(root);
        PsiNode::new(RsNode::from(bound)).delete_with_surrounding_plus(&db, &mut editor);
        let result = editor
            .finish_text_edit()
            .try_apply("fn f<T: A + B + C>() {}")
            .unwrap();
        assert_eq!(result, "fn f<T: A + B  >() {}");
    }

    #[test]
    fn constant_like_elements() {
        let db = db_with_stubs();
        let file_id = add_file(
            &db,
            "/lib.rs",
            "const C: i32 = 0;\nstruct Unit;\nstruct Tuple(i32);\nenum E { A, B(i32) }\n",
        );
        let root = db.rust_syntax(file_id).unwrap();
        let constant = root
            .descendants()
            .find(|it| it.kind() == SyntaxKind::CONSTANT.raw())
            .unwrap();
        assert!(PsiNode::new(RsNode::from(constant)).is_constant_like(&db));

        let structs: Vec<_> = root
            .descendants()
            .filter_map(<RsStructItem as AstNode>::cast)
            .map(PsiNode::new)
            .collect();
        assert!(structs[0].is_constant_like(&db));
        assert!(!structs[1].is_constant_like(&db));

        let variants: Vec<_> = root
            .descendants()
            .filter_map(<RsEnumVariant as AstNode>::cast)
            .map(PsiNode::new)
            .collect();
        assert!(variants[0].is_constant_like(&db));
        assert!(!variants[1].is_constant_like(&db));
    }
}
