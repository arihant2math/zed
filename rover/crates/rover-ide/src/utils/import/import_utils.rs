//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/import/importUtils.kt

use rover_base::openapiext::Testmark;
use rover_cargo::project::workspace::PackageOrigin;
use rover_cargo::util::AutoInjectedCrates;
use rover_core::crate_::Crate;
use rover_core::import::{
    COMPARATOR_FOR_SPECKS_IN_USE_GROUP, ImportCandidate, ImportInfo, UseItemWrapper,
};
use rover_core::injected::{RsDoctestLanguageInjectorRsElementExt, is_doctest_injection_tree};
use rover_core::psi::element::{
    AnyRsElement, AnyRsItemElement, AnyRsMod, FromPsiNode, PsiElement, PsiNode, RsElement, RsNode,
    set_tree_context,
};
use rover_core::psi::ext::{
    AnyRsItemsOwner, PsiElementExt, RsDocAndAttributeOwnerExt, RsElementExt, RsFunctionExt,
    RsItemsOwner, RsItemsOwnerExt, RsNameIdentifierOwner, RsOuterAttributeOwner,
    RsQualifiedNamedElementExt, RsUseSpeckExt, RsVisibilityOwner,
};
use rover_core::psi::rs_code_fragment_factory::TMP_MOD_NAME;
use rover_core::psi::rs_file::{Attributes, RsFile, RsFileBase};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve2::find_file_inclusion_points_for;
use rover_core::stubs::stub_implementations::RsStubPayload;
use rover_db::RoverDb;
use rover_syntax::ast_traits::{AstNode, support};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsExternCrateItem, RsFunction, RsModItem, RsUseItem};
use rover_syntax::literal::escape_identifier_if_needed;
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::intentions::util::macros::intention_in_macro_util::IntentionInMacroUtil;
use crate::refactoring::rs_import_optimizer::RsImportOptimizer;

pub use rover_core::import::IGNORE_PRIVATE_IMPORT_IN_PARENT_MOD;

pub static AUTO_INJECTED_STD_CRATE: Testmark = Testmark::new("AutoInjectedStdCrate");
pub static AUTO_INJECTED_CORE_CRATE: Testmark = Testmark::new("AutoInjectedCoreCrate");
pub static DOCTEST_INJECTION_IMPORT: Testmark = Testmark::new("DoctestInjectionImport");

/// The editors an import is performed with: the `use` item is inserted in the mod of the
/// import context, the `extern crate` item in the crate root, which may be another file.
pub trait ImportEditor {
    /// The editor the `use` item is inserted into `node` with.
    fn use_item_editor(&mut self, node: &SyntaxNode) -> &mut SyntaxEditor;

    /// The editor of the tree `node` belongs to, `None` if that tree can't be edited.
    fn editor_for(&mut self, node: &SyntaxNode) -> Option<&mut SyntaxEditor>;
}

/// A single editor edits only its own tree: an `extern crate` item needed in the crate root of
/// another file is not inserted.
impl ImportEditor for SyntaxEditor {
    fn use_item_editor(&mut self, _node: &SyntaxNode) -> &mut SyntaxEditor {
        self
    }

    fn editor_for(&mut self, node: &SyntaxNode) -> Option<&mut SyntaxEditor> {
        self.root().is_in_same_tree(node).then_some(self)
    }
}

/// The editors of several trees, one for each tree, created on demand.
#[derive(Debug, Default)]
pub struct SyntaxEditors {
    editors: Vec<SyntaxEditor>,
}

impl SyntaxEditors {
    pub fn new() -> SyntaxEditors {
        SyntaxEditors::default()
    }

    pub fn editor(&mut self, node: &SyntaxNode) -> &mut SyntaxEditor {
        let index = match self
            .editors
            .iter()
            .position(|editor| editor.root().is_in_same_tree(node))
        {
            Some(index) => index,
            None => {
                self.editors.push(SyntaxEditor::new(node.clone()));
                self.editors.len() - 1
            }
        };
        &mut self.editors[index]
    }
}

impl IntoIterator for SyntaxEditors {
    type Item = SyntaxEditor;
    type IntoIter = std::vec::IntoIter<SyntaxEditor>;

    fn into_iter(self) -> Self::IntoIter {
        self.editors.into_iter()
    }
}

impl ImportEditor for SyntaxEditors {
    fn use_item_editor(&mut self, node: &SyntaxNode) -> &mut SyntaxEditor {
        self.editor(node)
    }

    fn editor_for(&mut self, node: &SyntaxNode) -> Option<&mut SyntaxEditor> {
        Some(self.editor(node))
    }
}

pub trait ImportUtilsImportCandidateExt {
    /// Inserts a use declaration to the mod where `context` located for importing the selected
    /// candidate.
    fn import(&self, db: &RoverDb, editor: &mut impl ImportEditor, context: &impl RsElement);
}

impl ImportUtilsImportCandidateExt for ImportCandidate {
    fn import(&self, db: &RoverDb, editor: &mut impl ImportEditor, context: &impl RsElement) {
        self.info.import(db, editor, context)
    }
}

/// Imports `candidates` into the mod where `context` is located with the edits of one
/// `editor`, as importing them one after another would: the candidates whose use paths share
/// the parent path are imported by a single use item, grouped with an existing one if possible.
pub fn import_candidates(
    db: &RoverDb,
    editor: &mut impl ImportEditor,
    candidates: &[ImportCandidate],
    context: &impl RsElement,
) {
    let mut groups: Vec<(Option<&str>, Vec<&ImportCandidate>)> = Vec::new();
    for (index, candidate) in candidates.iter().enumerate() {
        let use_path = candidate.info.use_path();
        if candidates[..index]
            .iter()
            .any(|it| it.info.use_path() == use_path)
        {
            continue;
        }
        let parent = use_path.rsplit_once("::").map(|(parent, _)| parent);
        match groups
            .iter_mut()
            .find(|(it, _)| parent.is_some() && *it == parent)
        {
            Some((_, group)) => group.push(candidate),
            None => groups.push((parent, vec![candidate])),
        }
    }
    for (parent, group) in groups {
        match (parent, group.as_slice()) {
            (Some(parent), [first, _, ..]) => {
                let mut names: Vec<&str> = Vec::new();
                for candidate in &group {
                    let name = candidate
                        .info
                        .use_path()
                        .rsplit_once("::")
                        .map_or(candidate.info.use_path(), |(_, name)| name);
                    if !names.contains(&name) {
                        names.push(name);
                    }
                }
                let use_path = format!("{parent}::{{{}}}", names.join(", "));
                import_use_path(db, editor, &first.info, context, &use_path, true);
            }
            _ => {
                for candidate in group {
                    candidate.import(db, editor, context);
                }
            }
        }
    }
}

pub trait ImportUtilsImportInfoExt {
    /// Inserts a use declaration to the mod where `context` located for importing the item.
    fn import(&self, db: &RoverDb, editor: &mut impl ImportEditor, context: &impl RsElement);

    /// Inserts an `extern crate` item if the crate of importing element differs from the crate
    /// of `context`.
    fn insert_extern_crate_if_needed(
        &self,
        db: &RoverDb,
        editor: &mut impl ImportEditor,
        context: &impl RsElement,
    );
}

impl ImportUtilsImportInfoExt for ImportInfo {
    fn import(&self, db: &RoverDb, editor: &mut impl ImportEditor, context: &impl RsElement) {
        import_use_path(db, editor, self, context, self.use_path(), false);
    }

    fn insert_extern_crate_if_needed(
        &self,
        db: &RoverDb,
        editor: &mut impl ImportEditor,
        context: &impl RsElement,
    ) {
        let ImportInfo::ExternCrateImportInfo(info) = self else {
            return;
        };
        let crate_root = context.crate_root(db);
        let attributes = crate_root.as_ref().map_or(Attributes::None, |crate_root| {
            crate_root.stdlib_attributes(db)
        });
        // but if crate of imported element is `std` and there aren't `#![no_std]` and `#![no_core]`
        // we don't add corresponding extern crate item manually
        // because it will be done by compiler implicitly
        if attributes == Attributes::None && info.crate_.is_std() {
            AUTO_INJECTED_STD_CRATE.hit();
        // if crate of imported element is `core` and there is `#![no_std]`
        // we don't add corresponding extern crate item manually for the same reason
        } else if attributes == Attributes::NoStd && info.crate_.is_core() {
            AUTO_INJECTED_CORE_CRATE.hit();
        } else if info.need_insert_extern_crate_item
            && let Some(crate_root) = &crate_root
            && let Some(editor) = editor.editor_for(&crate_root.syntax(db))
        {
            insert_extern_crate_item(
                db,
                editor,
                crate_root,
                &RsPsiFactory::new(),
                &info.extern_crate_name,
            );
        }
    }
}

/// Inserts a use declaration of `use_path`, which imports the item of `info`, to the mod where
/// `context` located. `use_path` may import several names of one parent path only if `grouped`.
fn import_use_path(
    db: &RoverDb,
    editor: &mut impl ImportEditor,
    info: &ImportInfo,
    context: &impl RsElement,
    use_path: &str,
    grouped: bool,
) {
    // Imports are not very important for most intention preview,
    // but would be nice to support it for `AddImportIntention`
    if context.is_intention_preview_element(db) {
        return;
    }

    let psi_factory = RsPsiFactory::new();

    info.insert_extern_crate_if_needed(db, editor, context);

    let Some(containing_file) = context.containing_file(db) else {
        return;
    };
    let insertion_scope = insertion_scope(db, context, &containing_file)
        .or_else(|| context.containing_mod(db).map(AnyRsItemsOwner::from));
    let Some(insertion_scope) = insertion_scope else {
        return;
    };

    let is_macro_expansion = insertion_scope.containing_file(db)
        == Some(containing_file.original_file(db))
        && containing_file
            .as_file()
            .is_some_and(IntentionInMacroUtil::is_mutable_expansion_file);
    let insertion_scope_copy = if is_macro_expansion {
        find_same_element_in_copy(db, &insertion_scope, &containing_file).unwrap_or(insertion_scope)
    } else {
        insertion_scope
    };
    let use_item = create_use_item(db, &insertion_scope_copy, &psi_factory, use_path);
    insert_use_item(
        db,
        editor.use_item_editor(&insertion_scope_copy.syntax(db)),
        &insertion_scope_copy,
        &psi_factory,
        &use_item,
        grouped,
    );
}

fn create_use_item(
    db: &RoverDb,
    owner: &(impl RsItemsOwner + ?Sized),
    psi_factory: &RsPsiFactory,
    use_path: &str,
) -> PsiNode<RsUseItem> {
    let use_item = psi_factory.create_use_item(use_path, "", None);
    // needed for correct sorting of added import
    if let Some(containing_mod) = owner.containing_mod(db) {
        set_tree_context(use_item.syntax(), AnyRsElement::from(containing_mod));
    }
    PsiNode::new(use_item)
}

/// Inserts `use_item` in the sorted place among the uses of `owner`, grouping it with the other
/// uses of the same parent path if it imports a single name, or any number of names if
/// `grouped`.
fn insert_use_item(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    owner: &(impl RsItemsOwner + ?Sized),
    psi_factory: &RsPsiFactory,
    use_item: &PsiNode<RsUseItem>,
    grouped: bool,
) {
    if try_group_with_other_use_items(db, editor, owner, psi_factory, use_item, grouped) {
        return;
    }
    // Grouping the names one by one into a new use item keeps them sorted.
    if grouped
        && let Some(use_group) = use_item
            .use_speck(db)
            .and_then(|use_speck| use_speck.use_group(db))
    {
        RsImportOptimizer::sort_use_specks(db, editor, &use_group);
    }
    if try_insert_use_item_at_correct_location(db, editor, owner, use_item) {
        return;
    }

    // else handle case when mod is empty or has no `use`s / `extern crate`s
    insert_before_first_item(
        db,
        editor,
        owner,
        use_item.syntax(db),
        psi_factory.create_newline(),
    );
}

/// Inserts `use_items` into `owner` with the result of inserting them one by one with
/// [`ImportUtilsRsItemsOwnerExt::insert_use_item_rs_use_item`], for imports that can't be
/// inserted one by one since the previous insertions are not visible to the next ones.
pub fn insert_use_items(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    owner: &(impl RsItemsOwner + ?Sized),
    psi_factory: &RsPsiFactory,
    use_items: Vec<PsiNode<RsUseItem>>,
) {
    struct Use {
        item: PsiNode<RsUseItem>,
        /// The `use` item of `owner` the use stands for, `None` for an inserted one.
        existing: Option<PsiNode<RsUseItem>>,
        /// Whether names were grouped into `item`.
        grouped: bool,
    }

    let mut uses: Vec<Use> = owner
        .children_of_type::<PsiNode<RsUseItem>>(db)
        .into_iter()
        .map(|item| Use {
            item: item.clone(),
            existing: Some(item),
            grouped: false,
        })
        .collect();
    for use_item in use_items {
        let new_group = parent_path(db, &use_item)
            .zip(importing_names(db, &use_item).filter(|names| names.len() == 1));
        if let Some((new_parent_path, new_importing_names)) = new_group {
            let grouping = uses.iter().enumerate().find_map(|(index, it)| {
                match group_with(db, &it.item, &new_parent_path, &new_importing_names) {
                    Grouping::NotGroupable => None,
                    grouping => Some((index, grouping)),
                }
            });
            match grouping {
                Some((_, Grouping::AlreadyImported)) => continue,
                Some((index, Grouping::Grouped { use_path, sort })) => {
                    let use_path = if sort {
                        sorted_use_group(db, psi_factory, &use_path)
                    } else {
                        use_path
                    };
                    uses[index].item =
                        PsiNode::new(psi_factory.create_use_item(&use_path, "", None));
                    uses[index].grouped = true;
                    continue;
                }
                Some((_, Grouping::NotGroupable)) | None => {}
            }
        }
        let wrapper = UseItemWrapper::new(db, use_item.clone());
        let index = uses
            .iter()
            .rposition(|it| UseItemWrapper::new(db, it.item.clone()) < wrapper)
            .map_or(0, |it| it + 1);
        uses.insert(
            index,
            Use {
                item: use_item,
                existing: None,
                grouped: false,
            },
        );
    }

    let whitespace = |indent: &str| -> SyntaxElement {
        psi_factory.create_whitespace(&format!("\n{indent}")).into()
    };
    let mut anchor: Option<SyntaxNode> = None;
    let mut pending: Vec<SyntaxElement> = Vec::new();
    for it in &uses {
        let Some(existing) = &it.existing else {
            pending.push(it.item.syntax(db).into());
            continue;
        };
        if it.grouped
            && let (Some(old), Some(new)) = (existing.use_speck(db), it.item.use_speck(db))
        {
            editor.replace(old.syntax(db), new.syntax(db));
        }
        let node = existing.syntax(db);
        match &anchor {
            Some(anchor) => insert_after(editor, anchor, &mut pending, &whitespace),
            None if !pending.is_empty() => {
                let indent = line_indent(&node);
                let mut new = Vec::with_capacity(pending.len() * 2);
                for item in pending.drain(..) {
                    new.push(item);
                    new.push(whitespace(&indent));
                }
                editor.insert_all_before(node.clone(), new);
            }
            None => {}
        }
        anchor = Some(node);
    }
    if pending.is_empty() {
        return;
    }
    if let Some(anchor) = anchor {
        // The formatter separates the uses from the following top level item by a blank line.
        if matches!(owner.kind(), SyntaxKind::FILE | SyntaxKind::MOD_ITEM)
            && let Some(SyntaxElement::Token(space)) = anchor.next_sibling_or_token()
            && space.kind() == SyntaxKind::WHITE_SPACE.raw()
            && space.text().matches('\n').count() == 1
            && space
                .next_sibling_or_token()
                .and_then(SyntaxElement::into_node)
                .is_some_and(|next| {
                    next.kind() != SyntaxKind::USE_ITEM.raw()
                        && AnyRsItemElement::from_psi_node(PsiNode::new(RsNode::from(next)))
                            .is_some()
                })
        {
            let indent = line_indent(&anchor);
            editor.replace(
                space,
                psi_factory.create_whitespace(&format!("\n\n{indent}")),
            );
        }
        insert_after(editor, &anchor, &mut pending, &whitespace);
        return;
    }
    if let Some(anchor) = owner
        .children_of_type::<PsiNode<RsExternCrateItem>>(db)
        .last()
        .map(|it| it.syntax(db))
    {
        insert_after(editor, &anchor, &mut pending, &whitespace);
        return;
    }
    insert_all_before_first_item(db, editor, owner, pending, psi_factory.create_newline());
}

/// Inserts `items` after `anchor`, each on its own line with the indent of `anchor`.
fn insert_after(
    editor: &mut SyntaxEditor,
    anchor: &SyntaxNode,
    items: &mut Vec<SyntaxElement>,
    whitespace: &impl Fn(&str) -> SyntaxElement,
) {
    if items.is_empty() {
        return;
    }
    let indent = line_indent(anchor);
    let mut new = Vec::with_capacity(items.len() * 2);
    for item in items.drain(..) {
        new.push(whitespace(&indent));
        new.push(item);
    }
    editor.insert_all_after(anchor.clone(), new);
}

/// `use_path` of a use group with the specks of the group sorted.
fn sorted_use_group(db: &RoverDb, psi_factory: &RsPsiFactory, use_path: &str) -> String {
    let use_speck = PsiNode::new(psi_factory.create_use_speck(use_path));
    let Some(use_group) = use_speck.use_group(db) else {
        return use_path.to_owned();
    };
    let mut specks = use_group.use_speck_list(db);
    specks.sort_by(|a, b| COMPARATOR_FOR_SPECKS_IN_USE_GROUP(db, a, b));
    let specks: Vec<String> = specks.iter().map(|it| it.text(db)).collect();
    match use_speck.path(db) {
        Some(path) => format!("{}::{{{}}}", path.text(db), specks.join(", ")),
        None => format!("{{{}}}", specks.join(", ")),
    }
}

pub trait ImportUtilsRsItemsOwnerExt: RsItemsOwner {
    /// Inserts the `use` item importing `use_path` in the sorted place among the uses of the
    /// owner, grouping it with the other uses of the same parent path.
    fn insert_use_item_string(
        &self,
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        psi_factory: &RsPsiFactory,
        use_path: &str,
    );

    fn insert_use_item_rs_use_item(
        &self,
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        psi_factory: &RsPsiFactory,
        use_item: &PsiNode<RsUseItem>,
    );
}

impl<T: RsItemsOwner + ?Sized> ImportUtilsRsItemsOwnerExt for T {
    fn insert_use_item_string(
        &self,
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        psi_factory: &RsPsiFactory,
        use_path: &str,
    ) {
        let use_item = create_use_item(db, self, psi_factory, use_path);
        self.insert_use_item_rs_use_item(db, editor, psi_factory, &use_item);
    }

    fn insert_use_item_rs_use_item(
        &self,
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        psi_factory: &RsPsiFactory,
        use_item: &PsiNode<RsUseItem>,
    ) {
        insert_use_item(db, editor, self, psi_factory, use_item, false);
    }
}

pub trait ImportUtilsListExt<T> {
    /// The element with the greatest text offset.
    fn last_element(&self, db: &RoverDb) -> Option<&T>;
}

impl<T: RsElement> ImportUtilsListExt<T> for [T] {
    fn last_element(&self, _db: &RoverDb) -> Option<&T> {
        self.iter()
            .fold(None, |last: Option<&T>, element| match last {
                Some(last) if last.text_range().start() >= element.text_range().start() => {
                    Some(last)
                }
                _ => Some(element),
            })
    }
}

pub trait ImportUtilsRsElementExt: RsElement {
    /// The attributes of the crate root of the crate the element belongs to that control the
    /// injection of the standard library crates.
    fn stdlib_attributes(&self, db: &RoverDb) -> Attributes;

    /// Create a fake mod that can be used for completion in code fragments to avoid importing
    /// types into the real mod of the element.
    ///
    /// Use this mod as the import context of code fragments.
    fn create_virtual_import_context(&self, db: &RoverDb) -> AnyRsMod;
}

impl<T: RsElement + ?Sized> ImportUtilsRsElementExt for T {
    fn stdlib_attributes(&self, db: &RoverDb) -> Attributes {
        self.crate_root(db)
            .and_then(|crate_root| crate_root.containing_file(db))
            .and_then(|file| file.as_file().map(|file| file_stdlib_attributes(db, file)))
            .unwrap_or(Attributes::None)
    }

    fn create_virtual_import_context(&self, db: &RoverDb) -> AnyRsMod {
        let factory = RsPsiFactory::new();
        let source_context = self
            .containing_file(db)
            .and_then(|file| AnyRsElement::from_psi_node(file.psi()))
            .or_else(|| AnyRsElement::from_psi_node(self.psi()))
            .expect("invariant: the element belongs to a tree with a file context");

        let qualified_path = self
            .containing_mod(db)
            .and_then(|containing_mod| containing_mod.qualified_name_in_crate(db, &self.psi()));
        let default_use_item = match qualified_path {
            Some(qualified_path) => format!("use {qualified_path}::*;"),
            None => String::new(),
        };
        let module = factory.create_mod_item(TMP_MOD_NAME, &default_use_item);

        set_tree_context(module.syntax(), source_context);
        AnyRsMod::ModItem(PsiNode::new(module))
    }
}

pub trait ImportUtilsCrateExt {
    fn is_std(&self) -> bool;

    fn is_core(&self) -> bool;
}

impl<T: Crate + ?Sized> ImportUtilsCrateExt for T {
    fn is_std(&self) -> bool {
        self.origin() == PackageOrigin::Stdlib && self.norm_name() == AutoInjectedCrates::STD
    }

    fn is_core(&self) -> bool {
        self.origin() == PackageOrigin::Stdlib && self.norm_name() == AutoInjectedCrates::CORE
    }
}

fn insertion_scope(
    db: &RoverDb,
    context: &impl RsElement,
    containing_file: &RsFileBase,
) -> Option<AnyRsItemsOwner> {
    if context.is_doctest_injection(db) {
        // In doctest injections all our code is located inside one invisible (main) function.
        // If we try to change PSI outside of that function, we'll take a crash.
        // So here we limit the module search with the last function (and never inert to an RsFile)
        DOCTEST_INJECTION_IMPORT.hit();
        let scope = context
            .ancestors_of_type::<PsiNode<RsModItem>>(db)
            .next()
            .map(AnyRsItemsOwner::ModItem)
            .or_else(|| {
                let function = context
                    .ancestors_of_type::<PsiNode<RsFunction>>(db)
                    .last()?;
                function.block(db).map(AnyRsItemsOwner::Block)
            });
        return scope;
    }
    match containing_file {
        RsFileBase::CodeFragment(fragment) => fragment
            .import_target()
            .and_then(|target| target.cast::<AnyRsItemsOwner>()),
        RsFileBase::File(file) if is_included_by_include_macro(db, file) => {
            Some(AnyRsItemsOwner::File(file.psi_node().clone()))
        }
        RsFileBase::File(_) => None,
    }
}

/// `RsFile.isIncludedByIncludeMacro`: the file is included into its crate by an `include!` macro
/// call at the inclusion point the file is analyzed at.
fn is_included_by_include_macro(db: &RoverDb, file: &RsFile) -> bool {
    if file.is_macro_expansion_file(db) {
        return false;
    }
    let RsFileBase::File(original) = file.original_file(db) else {
        return false;
    };
    let points = find_file_inclusion_points_for(db, &original);
    // A file can be included in multiple places, but only one is chosen
    points
        .iter()
        .min_by_key(|point| point.mod_data.crate_)
        .is_some_and(|point| point.include_macro_index.is_some())
}

/// `RsFile.stdlibAttributes`
fn file_stdlib_attributes(db: &RoverDb, file: &RsFile) -> Attributes {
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

/// The element of `copy` at the position of `element`, `PsiTreeUtil.findSameElementInCopy`.
fn find_same_element_in_copy(
    db: &RoverDb,
    element: &AnyRsItemsOwner,
    copy: &RsFileBase,
) -> Option<AnyRsItemsOwner> {
    let (kind, range) = (element.raw_kind(), element.text_range());
    let found = copy
        .syntax(db)
        .descendants()
        .find(|node| node.kind() == kind && node.text_range() == range)?;
    AnyRsItemsOwner::from_psi_node(PsiNode::new(RsNode::from(found)))
}

/// Inserts `item` followed by `newline` before the first item of `owner`, or at the end of its
/// content if it has none.
fn insert_before_first_item(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    owner: &(impl RsItemsOwner + ?Sized),
    item: impl Into<SyntaxElement>,
    newline: SyntaxToken,
) {
    insert_all_before_first_item(db, editor, owner, vec![item.into()], newline);
}

/// Inserts `items`, each on its own line, before the first item of `owner`, or at the end of
/// its content if it has none.
fn insert_all_before_first_item(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    owner: &(impl RsItemsOwner + ?Sized),
    items: Vec<SyntaxElement>,
    newline: SyntaxToken,
) {
    // The whitespace the platform adds between an inserted element and its anchor is missing
    // in injected files.
    let syntax = owner.syntax(db);
    let first_item =
        if owner.kind() == SyntaxKind::MOD_ITEM && owner.items_and_macros(db).is_empty() {
            None
        } else {
            owner.first_item(db).map(|first_item| first_item.syntax(db))
        };
    let indent = first_item.as_ref().map(line_indent).unwrap_or_default();
    let mut new = Vec::with_capacity(items.len() * 2 + 1);
    for (i, item) in items.into_iter().enumerate() {
        if i > 0 {
            new.push(
                RsPsiFactory::new()
                    .create_whitespace(&format!("\n{indent}"))
                    .into(),
            );
        }
        new.push(item);
    }
    new.push(newline.clone().into());
    if !is_doctest_injection_tree(&syntax) {
        // The formatter keeps no blank lines between `{` and the inserted item.
        if let Some(whitespace) = first_item.as_ref().and_then(blank_lines_after_lbrace) {
            let normalized = RsPsiFactory::new().create_whitespace(&format!("\n{indent}"));
            editor.replace(whitespace, normalized);
        }
        // The formatter puts a blank line only between top level items.
        let is_top_level_macro_call = first_item.as_ref().is_some_and(|first_item| {
            first_item.kind() == SyntaxKind::MACRO_CALL.raw()
                && first_item
                    .parent()
                    .is_some_and(|parent| matches!(parent.kind(), k if k == SyntaxKind::FILE.raw() || k == SyntaxKind::MOD_ITEM.raw()))
        });
        if !is_top_level_macro_call {
            new.push(
                RsPsiFactory::new()
                    .create_whitespace(&format!("\n{indent}"))
                    .into(),
            );
        }
    }
    let anchor = if first_item.is_none() {
        support::token(&syntax, SyntaxKind::RBRACE.raw()).map(SyntaxElement::from)
    } else {
        first_item.map(SyntaxElement::from)
    };
    // `RsItemsOwner` without items: a block or a mod with only attributes
    let anchor = anchor
        .or_else(|| support::token(&syntax, SyntaxKind::RBRACE.raw()).map(SyntaxElement::from));
    match anchor {
        Some(anchor) => editor.insert_all_before(anchor, new),
        None => {
            for element in new {
                editor.append_child(&syntax, element);
            }
        }
    }
}

/// The whitespace between `{` and `node` if it contains blank lines.
fn blank_lines_after_lbrace(node: &SyntaxNode) -> Option<SyntaxToken> {
    let whitespace = node.prev_sibling_or_token()?.into_token()?;
    let lbrace = whitespace.prev_sibling_or_token()?.into_token()?;
    (whitespace.kind() == SyntaxKind::WHITE_SPACE.raw()
        && lbrace.kind() == SyntaxKind::LBRACE.raw()
        && whitespace.text().matches('\n').count() > 1)
        .then_some(whitespace)
}

/// The indentation of the line `node` starts on, empty if it isn't the first thing on the line.
fn line_indent(node: &SyntaxNode) -> String {
    match node.prev_sibling_or_token() {
        Some(SyntaxElement::Token(token)) if token.kind() == SyntaxKind::WHITE_SPACE.raw() => token
            .text()
            .rsplit_once('\n')
            .map_or(String::new(), |(_, indent)| indent.to_owned()),
        _ => String::new(),
    }
}

fn insert_extern_crate_item(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    crate_root: &AnyRsMod,
    psi_factory: &RsPsiFactory,
    crate_name: &str,
) {
    let extern_crate_item =
        psi_factory.create_extern_crate_item(&escape_identifier_if_needed(crate_name));
    let extern_crate_items = crate_root.children_of_type::<PsiNode<RsExternCrateItem>>(db);
    match extern_crate_items.last_element(db) {
        Some(last_extern_crate_item) => editor.insert_all_after(
            last_extern_crate_item.syntax(db),
            vec![
                psi_factory.create_newline().into(),
                extern_crate_item.syntax().clone().into(),
            ],
        ),
        None => insert_before_first_item(
            db,
            editor,
            crate_root,
            extern_crate_item.syntax().clone(),
            psi_factory.create_newline(),
        ),
    }
}

fn try_group_with_other_use_items(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    owner: &(impl RsItemsOwner + ?Sized),
    psi_factory: &RsPsiFactory,
    new_use_item: &PsiNode<RsUseItem>,
    grouped: bool,
) -> bool {
    let Some(new_parent_path) = parent_path(db, new_use_item) else {
        return false;
    };
    let Some(new_importing_names) =
        importing_names(db, new_use_item).filter(|names| grouped || names.len() == 1)
    else {
        return false;
    };
    owner
        .children_of_type::<PsiNode<RsUseItem>>(db)
        .iter()
        .any(|use_item| {
            try_group_with(
                db,
                editor,
                use_item,
                psi_factory,
                &new_parent_path,
                &new_importing_names,
            )
        })
}

fn try_group_with(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    use_item: &PsiNode<RsUseItem>,
    psi_factory: &RsPsiFactory,
    new_parent_path: &[String],
    new_importing_names: &[String],
) -> bool {
    let (use_path, sort) = match group_with(db, use_item, new_parent_path, new_importing_names) {
        Grouping::NotGroupable => return false,
        Grouping::AlreadyImported => return true,
        Grouping::Grouped { use_path, sort } => (use_path, sort),
    };
    let Some(use_speck) = use_item.use_speck(db) else {
        return true;
    };
    let new_use_speck = psi_factory.create_use_speck(&use_path);
    editor.replace(use_speck.syntax(db), new_use_speck.syntax().clone());
    if sort && let Some(use_group) = PsiNode::new(new_use_speck).use_group(db) {
        RsImportOptimizer::sort_use_specks(db, editor, &use_group);
    }
    true
}

/// How a new import of `new_importing_names` of `new_parent_path` is grouped with `use_item`.
enum Grouping {
    NotGroupable,
    AlreadyImported,
    /// `use_item` gets the use path `use_path`, its specks are to be sorted if `sort`.
    Grouped {
        use_path: String,
        sort: bool,
    },
}

fn group_with(
    db: &RoverDb,
    use_item: &PsiNode<RsUseItem>,
    new_parent_path: &[String],
    new_importing_names: &[String],
) -> Grouping {
    let use_speck = use_item.use_speck(db);
    if use_item.vis(db).is_some()
        || !use_item.outer_attr_list(db).is_empty()
        || use_speck
            .as_ref()
            .is_some_and(|use_speck| use_speck.is_star_import(db))
    {
        return Grouping::NotGroupable;
    }
    let Some(parent_path) = parent_path(db, use_item) else {
        return Grouping::NotGroupable;
    };
    if parent_path != new_parent_path {
        return Grouping::NotGroupable;
    }
    let Some(mut importing_names) = importing_names(db, use_item) else {
        return Grouping::NotGroupable;
    };
    let missing_names: Vec<String> = new_importing_names
        .iter()
        .filter(|name| !importing_names.contains(name))
        .cloned()
        .collect();
    if missing_names.is_empty() {
        return Grouping::AlreadyImported;
    }
    importing_names.extend(missing_names);
    let use_path = format!(
        "{}::{{{}}}",
        parent_path.join("::"),
        importing_names.join(", ")
    );
    let sort = use_speck
        .and_then(|use_speck| use_speck.use_group(db))
        .map(|use_group| use_group.use_speck_list(db))
        .is_none_or(|specks| {
            specks
                .windows(2)
                .all(|pair| COMPARATOR_FOR_SPECKS_IN_USE_GROUP(db, &pair[0], &pair[1]).is_le())
        });
    Grouping::Grouped { use_path, sort }
}

fn try_insert_use_item_at_correct_location(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    mod_: &(impl RsItemsOwner + ?Sized),
    use_item: &PsiNode<RsUseItem>,
) -> bool {
    let newline = RsPsiFactory::new().create_newline();
    let uses: Vec<UseItemWrapper> = mod_
        .children_of_type::<PsiNode<RsUseItem>>(db)
        .into_iter()
        .map(|use_item| UseItemWrapper::new(db, use_item))
        .collect();
    if uses.is_empty() {
        let extern_crate_items = mod_.children_of_type::<PsiNode<RsExternCrateItem>>(db);
        let Some(anchor) = extern_crate_items.last() else {
            return false;
        };
        editor.insert_all_after(
            anchor.syntax(db),
            vec![newline.into(), use_item.syntax(db).into()],
        );
        return true;
    }

    let use_wrapper = UseItemWrapper::new(db, use_item.clone());
    let anchor_before = uses.iter().rfind(|it| **it < use_wrapper);
    let anchor_after = uses.iter().find(|it| !(**it < use_wrapper));
    if let Some(anchor_before) = anchor_before {
        editor.insert_all_after(
            anchor_before.use_item.syntax(db),
            vec![newline.into(), use_item.syntax(db).into()],
        );
    } else if let Some(anchor_after) = anchor_after {
        editor.insert_all_before(
            anchor_after.use_item.syntax(db),
            vec![use_item.syntax(db).into(), newline.into()],
        );
    } else {
        unreachable!("the mod has use items");
    }
    true
}

fn parent_path(db: &RoverDb, use_item: &PsiNode<RsUseItem>) -> Option<Vec<String>> {
    let mut path = path_as_list(db, use_item)?;
    let has_use_group = use_item
        .use_speck(db)
        .is_some_and(|use_speck| use_speck.use_group(db).is_some());
    if !has_use_group {
        path.pop();
    }
    Some(path)
}

/// The names `use_item` brings into scope, in order and without duplicates.
fn importing_names(db: &RoverDb, use_item: &PsiNode<RsUseItem>) -> Option<Vec<String>> {
    let use_speck = use_item.use_speck(db);
    if use_speck
        .as_ref()
        .is_some_and(|use_speck| use_speck.is_star_import(db))
    {
        return None;
    }
    let path = path_as_list(db, use_item)?;
    let grouped_names = use_speck
        .as_ref()
        .and_then(|use_speck| use_speck.use_group(db))
        .map(|use_group| {
            let mut names: Vec<String> = Vec::new();
            for name in use_group
                .use_speck_list(db)
                .iter()
                .map(|use_speck| use_speck.text(db))
            {
                if !names.contains(&name) {
                    names.push(name);
                }
            }
            names
        });
    let last_name = path.last();
    let alias = use_speck
        .as_ref()
        .and_then(|use_speck| use_speck.alias(db))
        .and_then(|alias| alias.name_identifier(db))
        .map(|identifier| identifier.text().to_owned());
    match (grouped_names, last_name, alias) {
        (Some(grouped_names), _, _) => Some(grouped_names),
        (None, Some(last_name), Some(alias)) => Some(vec![format!("{last_name} as {alias}")]),
        (None, Some(last_name), None) => Some(vec![last_name.clone()]),
        (None, None, _) => None,
    }
}

fn path_as_list(db: &RoverDb, use_item: &PsiNode<RsUseItem>) -> Option<Vec<String>> {
    let path = use_item.use_speck(db)?.path(db)?;
    Some(path.text(db).split("::").map(str::to_owned).collect())
}
