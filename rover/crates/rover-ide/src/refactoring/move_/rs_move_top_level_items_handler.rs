//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/move/RsMoveTopLevelItemsHandler.kt

use indexmap::{IndexMap, IndexSet};
use rover_base::bundle::RsBundle;
use rover_base::constants::{MOD_RS_FILE, RsLanguage};
use rover_base::icons::{IconKind, RsIcons};
use rover_base::ids::FileId;
use rover_base::openapiext::is_unit_test_mode;
use rover_base::text::{TextRange, TextSize};
use rover_base::user_data::Key;
use rover_base::vfs::VfsPath;
use rover_cargo::project::workspace::{CargoWorkspace, PackageOrigin};
use rover_core::psi::element::{
    AnyRsElement, AnyRsItemElement, AnyRsMod, FromPsiNode, PsiElement, PsiNode, RsElement, RsNode,
};
use rover_core::psi::ext::{
    RsElementExt, RsEnumItemExt, RsImplItemExt, RsItemElementExt, RsMod, RsModItemExt,
    RsModRsItemsOwnerExt, RsNamedElement, RsReferenceElement, RsStructItemExt, RsTraitAliasExt,
    RsTraitItemExt,
};
use rover_core::psi::rs_file::{RsFile, RsFileBase};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::ExtensionsRsTypeReferenceExt;
use rover_core::types::ty::TyKind;
use rover_db::RoverDb;
use rover_db::edit::{FileSystemEdit, compose_text_edits};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsImplItem, RsModDeclItem, RsTraitItem};
use rover_syntax::ptr::SyntaxNodePtr;
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::TextEdit;
use rustc_hash::FxHashSet;

use crate::docs::rs_documentation_provider::RsDocumentationProviderExt;
use crate::fixes::add_remaining_arms_fix::{add_reformat_edit, changed_ranges};
use crate::framework::action::find_element_at;
use crate::framework::editor::Editor;
use crate::framework::refactoring::{
    MoveItemNode, MoveItemsData, MoveUi, RefactoringConflict, RefactoringContext,
    RefactoringHandler,
};
use crate::refactoring::move_::rs_move_files_or_directories_handler::get_owning_mod_at_default_location;
use crate::refactoring::move_::rs_move_files_or_directories_processor::RsMoveFilesOrDirectoriesProcessorExt;
use crate::refactoring::move_::rs_move_top_level_items_processor::RsMoveTopLevelItemsProcessor;
use crate::utils::search_by_offset::{
    SearchByOffsetPsiElementExt, SearchByOffsetPsiFileExt, collect_elements,
};

/// The module the items are moved to in unit tests; set on the file the items are moved from.
pub const MOVE_TARGET_MOD_KEY: Key<AnyRsMod> = Key::new("RS_MOVE_TARGET_MOD_KEY");

/// The path of the file the items are moved to in unit tests, the file is created if it does not
/// exist; set on the file the items are moved from.
pub const MOVE_TARGET_FILE_PATH_KEY: Key<VfsPath> = Key::new("RS_MOVE_TARGET_FILE_PATH_KEY");

#[derive(Debug, Clone, Copy, Default)]
pub struct RsMoveTopLevelItemsHandler;

impl RsMoveTopLevelItemsHandler {
    pub fn supports_language(&self, language: &str) -> bool {
        language == RsLanguage::ID
    }

    pub fn can_move(&self, db: &RoverDb, elements: &[PsiNode<RsNode>]) -> bool {
        let Some(containing_mod) = elements.first().and_then(|it| it.containing_mod(db)) else {
            return false;
        };
        elements.iter().all(|element| {
            RsMoveTopLevelItemsHandler::can_move_element(db, element)
                && element
                    .parent(db)
                    .is_some_and(|parent| parent.node_key() == containing_mod.node_key())
        })
    }

    /// Invoked in non-editor context (e.g. file structure view).
    pub fn do_move_elements(&self, ctx: &mut RefactoringContext<'_>, elements: &[PsiNode<RsNode>]) {
        self.do_move(ctx, elements, false);
    }

    /// Invoked in editor context.
    pub fn try_to_move(&self, ctx: &mut RefactoringContext<'_>, element: &PsiNode<RsNode>) -> bool {
        let has_selection = ctx.editor.has_selection();
        if has_selection || element.kind() != SyntaxKind::FILE {
            return self.do_move(ctx, std::slice::from_ref(element), true);
        }
        false
    }

    /// `tryToMove` invoked in editor context on `leaf`, the leaf at the caret, which is never a
    /// file.
    pub fn try_to_move_leaf(&self, ctx: &mut RefactoringContext<'_>, leaf: &SyntaxToken) -> bool {
        let db = ctx.db;
        let initial = self
            .collect_initial_items(db, ctx.editor, &ctx.file)
            .or_else(|| {
                let containing_mod = leaf_ancestor_or_self::<AnyRsMod>(db, leaf)?;
                Some((IndexSet::new(), containing_mod))
            });
        let Some((items_to_move, containing_mod)) = initial else {
            return false;
        };
        self.move_items(ctx, items_to_move, &containing_mod);
        true
    }

    fn do_move(
        &self,
        ctx: &mut RefactoringContext<'_>,
        elements: &[PsiNode<RsNode>],
        in_editor: bool,
    ) -> bool {
        let db = ctx.db;
        let initial = if in_editor {
            self.collect_initial_items(db, ctx.editor, &ctx.file)
        } else {
            None
        };
        let (items_to_move, containing_mod) = match initial {
            Some(initial) => initial,
            None => {
                let Some(containing_mod) =
                    find_common_ancestor_strict_of_type::<AnyRsMod>(db, elements)
                else {
                    return false;
                };
                let items = elements
                    .iter()
                    .filter_map(|it| AnyRsItemElement::from_psi_node(it.clone()))
                    .collect();
                (items, containing_mod)
            }
        };
        self.move_items(ctx, items_to_move, &containing_mod);
        true
    }

    fn move_items(
        &self,
        ctx: &mut RefactoringContext<'_>,
        items_to_move: IndexSet<AnyRsItemElement>,
        containing_mod: &AnyRsMod,
    ) {
        let db = ctx.db;
        let related_impl_items = collect_related_impl_items(db, containing_mod, &items_to_move);
        let mut items_to_move_all = items_to_move;
        items_to_move_all.extend(
            related_impl_items
                .into_iter()
                .map(AnyRsItemElement::ImplItem),
        );
        if is_unit_test_mode() {
            self.do_move_in_unit_test_mode(ctx, &items_to_move_all, containing_mod);
        } else {
            self.show_move_dialog(ctx, &items_to_move_all, containing_mod);
        }
    }

    fn do_move_in_unit_test_mode(
        &self,
        ctx: &mut RefactoringContext<'_>,
        items_to_move: &IndexSet<AnyRsItemElement>,
        source_mod: &AnyRsMod,
    ) {
        let db = ctx.db;
        let Some(source_file) = source_mod.containing_file(db) else {
            return;
        };
        let source_root = source_file.psi().syntax(db);
        let user_data = source_root.tree_root().user_data();
        if let Some(target_mod) = user_data.get(&MOVE_TARGET_MOD_KEY) {
            run_processor(ctx, items_to_move.clone(), (*target_mod).clone(), true);
            return;
        }
        let Some(target_file_path) = user_data.get(&MOVE_TARGET_FILE_PATH_KEY) else {
            tracing::error!("neither the target module nor the target file is set");
            return;
        };
        move_to_file(ctx, items_to_move, source_mod, &target_file_path, true);
    }

    /// Asks the user for the items to move and the target file, replacing the move dialog.
    fn show_move_dialog(
        &self,
        ctx: &mut RefactoringContext<'_>,
        items_to_move: &IndexSet<AnyRsItemElement>,
        source_mod: &AnyRsMod,
    ) {
        let db = ctx.db;
        let source_path = source_mod
            .containing_file(db)
            .and_then(|file| file.as_file().and_then(|file| file.path(db)));
        let Some(source_path) = source_path else {
            return;
        };

        let top_level_items: IndexSet<AnyRsItemElement> = source_mod
            .children_of_type::<AnyRsItemElement>(db)
            .into_iter()
            .filter(|it| RsMoveTopLevelItemsHandler::can_move_element(db, &it.psi()))
            .collect();
        let mut tree = MoveItemTree::default();
        let mut grouped_items = FxHashSet::default();
        for (item, impls) in group_impls_by_struct_or_trait(db, source_mod, &top_level_items) {
            let members: Vec<AnyRsItemElement> = std::iter::once(item.clone())
                .chain(impls.into_iter().map(AnyRsItemElement::ImplItem))
                .collect();
            grouped_items.extend(members.iter().cloned());
            let children = members
                .into_iter()
                .map(|member| tree.member_node(db, member, items_to_move))
                .collect();
            let node = MoveItemNode {
                id: tree.next_id(),
                label: item_and_impls_label(db, &item),
                kind: item.item_kind_name(db).to_owned(),
                icon_kind: None,
                is_helper_group: true,
                selected: false,
                children,
            };
            tree.nodes.push(node);
        }
        for item in top_level_items
            .iter()
            .filter(|it| !grouped_items.contains(*it))
        {
            let node = tree.member_node(db, item.clone(), items_to_move);
            tree.nodes.push(node);
        }

        let source_file_path = source_path.as_str().to_owned();
        let data = MoveItemsData {
            source_file_path: source_file_path.clone(),
            suggested_target_path: source_file_path,
            nodes: tree.nodes,
        };
        let Some(input) = ctx.ui.move_items(data) else {
            return;
        };

        let selected: IndexSet<AnyRsItemElement> = tree
            .members
            .into_iter()
            .filter(|(id, _)| input.selected.contains(id))
            .map(|(_, item)| item)
            .collect();
        let target_path = VfsPath::parse(&input.target_path);
        if selected.is_empty() || target_path == source_path {
            return;
        }
        move_to_file(
            ctx,
            &selected,
            source_mod,
            &target_path,
            input.search_for_references,
        );
    }

    fn collect_initial_items(
        &self,
        db: &RoverDb,
        editor: &Editor,
        file: &RsFileBase,
    ) -> Option<(IndexSet<AnyRsItemElement>, AnyRsMod)> {
        match editor.selection_range() {
            Some(selection) => self.collect_items_inside_selection(db, file, selection),
            None => self.collected_items_under_caret(db, file, &editor.all_caret_offsets()),
        }
    }

    fn collect_items_inside_selection(
        &self,
        db: &RoverDb,
        file: &RsFileBase,
        selection: TextRange,
    ) -> Option<(IndexSet<AnyRsItemElement>, AnyRsMod)> {
        let (leaf_element1, leaf_element2) =
            file.as_file()?
                .get_element_range(db, selection.start(), selection.end())?;
        let element1 = leaf_ancestor_or_self::<AnyRsElement>(db, &leaf_element1)?.psi();
        let element2 = leaf_ancestor_or_self::<AnyRsElement>(db, &leaf_element2)?.psi();
        let containing_mod = find_common_ancestor_strict_of_type::<AnyRsMod>(
            db,
            &[element1.clone(), element2.clone()],
        )?;
        let mod_syntax = containing_mod.syntax(db);
        let item1 = SyntaxElement::from(element1.syntax(db)).get_topmost_parent_inside(&mod_syntax);
        let item2 = SyntaxElement::from(element2.syntax(db)).get_topmost_parent_inside(&mod_syntax);
        let stop = item2.next_sibling_or_token();
        let items = collect_elements(&item1, stop.as_ref(), |it| as_item(it).is_some())
            .iter()
            .filter_map(as_item)
            .collect();
        Some((items, containing_mod))
    }

    fn collected_items_under_caret(
        &self,
        db: &RoverDb,
        file: &RsFileBase,
        caret_offsets: &[TextSize],
    ) -> Option<(IndexSet<AnyRsItemElement>, AnyRsMod)> {
        let root = file.psi().syntax(db);
        let elements: Vec<PsiNode<RsNode>> = caret_offsets
            .iter()
            .filter_map(|&offset| {
                let element = match find_element_at(&root, offset) {
                    // Workaround for situation when cursor is after item
                    Some(leaf)
                        if offset > TextSize::ZERO
                            && leaf.kind() == SyntaxKind::WHITE_SPACE.raw() =>
                    {
                        find_element_at(&root, offset - TextSize::new(1))
                    }
                    leaf => leaf,
                };
                leaf_ancestor_or_self::<AnyRsItemElement>(db, &element?).map(|it| it.psi())
            })
            .collect();
        let containing_mod = find_common_ancestor_strict_of_type::<AnyRsMod>(db, &elements)?;
        let mod_syntax = containing_mod.syntax(db);
        let items: IndexSet<AnyRsItemElement> = elements
            .iter()
            .filter_map(|it| {
                as_item(&SyntaxElement::from(it.syntax(db)).get_topmost_parent_inside(&mod_syntax))
            })
            .collect();
        if items.is_empty() {
            return None;
        }
        Some((items, containing_mod))
    }

    pub fn can_move_element(db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
        let Some(item) = AnyRsItemElement::from_psi_node(element.clone()) else {
            return false;
        };
        match item {
            AnyRsItemElement::ModItem(mod_item) => mod_item
                .descendant_of_type_strict::<PsiNode<RsModDeclItem>>(db)
                .is_none(),
            AnyRsItemElement::ModDeclItem(_)
            | AnyRsItemElement::UseItem(_)
            | AnyRsItemElement::ExternCrateItem(_)
            | AnyRsItemElement::ForeignModItem(_) => false,
            _ => true,
        }
    }
}

impl RefactoringHandler for RsMoveTopLevelItemsHandler {
    fn is_available_on_element_in_editor_and_file(
        &self,
        db: &RoverDb,
        _element: &SyntaxToken,
        editor: &Editor,
        file: &RsFileBase,
    ) -> bool {
        self.collect_initial_items(db, editor, file).is_some()
    }

    /// `MoveHandler.invoke`: the move is tried on the leaf at the caret.
    fn invoke(&self, ctx: &mut RefactoringContext<'_>) {
        let root = ctx.file.psi().syntax(ctx.db);
        match find_element_at(&root, ctx.editor.caret_offset()) {
            Some(leaf) => {
                self.try_to_move_leaf(ctx, &leaf);
            }
            None => {
                let element = ctx.file.psi();
                self.try_to_move(ctx, &element);
            }
        }
    }
}

/// Mostly needed for case when `elements` contains only one `RsMod`.
fn find_common_ancestor_strict_of_type<T: FromPsiNode>(
    db: &RoverDb,
    elements: &[PsiNode<RsNode>],
) -> Option<T> {
    let parent = find_common_parent(db, elements)?;
    if elements.iter().any(|it| it.node_key() == parent.node_key()) {
        parent.ancestor_strict(db)
    } else {
        parent.ancestor_or_self(db)
    }
}

/// IntelliJ's `PsiTreeUtil.findCommonParent`: the innermost element that is an ancestor of, or
/// equal to, all of `elements`.
fn find_common_parent(db: &RoverDb, elements: &[PsiNode<RsNode>]) -> Option<PsiNode<RsNode>> {
    let (first, rest) = elements.split_first()?;
    rest.iter().try_fold(first.clone(), |common, element| {
        let ancestors: FxHashSet<_> = element.ancestors(db).map(|it| it.node_key()).collect();
        common
            .ancestors(db)
            .find(|it| ancestors.contains(&it.node_key()))
    })
}

fn as_item(element: &SyntaxElement) -> Option<AnyRsItemElement> {
    let node = element.as_node()?.clone();
    AnyRsItemElement::from_psi_node(PsiNode::new(RsNode::from(node)))
}

/// The nearest ancestor of the leaf `token` of type `T`.
fn leaf_ancestor_or_self<T: FromPsiNode>(db: &RoverDb, token: &SyntaxToken) -> Option<T> {
    let parent = token.parent()?;
    PsiNode::new(RsNode::from(parent)).ancestor_or_self(db)
}

fn collect_related_impl_items(
    db: &RoverDb,
    containing_mod: &AnyRsMod,
    items: &IndexSet<AnyRsItemElement>,
) -> Vec<PsiNode<RsImplItem>> {
    if is_unit_test_mode() {
        return Vec::new();
    }
    // For struct `Foo` we should collect:
    // * impl Foo { ... }
    // * impl ... for Foo { ... }
    // * Maybe also `impl From<Foo> for Bar { ... }`?
    //   if `Bar` belongs to same crate (but to different module from `Foo`)
    //
    // For trait `Foo` we should collect:
    // * impl Foo for ... { ... }
    group_impls_by_struct_or_trait(db, containing_mod, items)
        .into_values()
        .flatten()
        .collect()
}

pub fn group_impls_by_struct_or_trait(
    db: &RoverDb,
    containing_mod: &AnyRsMod,
    items: &IndexSet<AnyRsItemElement>,
) -> IndexMap<AnyRsItemElement, Vec<PsiNode<RsImplItem>>> {
    let mut groups: IndexMap<AnyRsItemElement, Vec<PsiNode<RsImplItem>>> = IndexMap::new();
    for impl_ in containing_mod.children_of_type::<PsiNode<RsImplItem>>(db) {
        let struct_ = impl_.type_reference(db).and_then(|type_reference| {
            match type_reference.raw_type(db).kind() {
                TyKind::Adt(adt) => AnyRsItemElement::from_psi_node(adt.item.psi()),
                _ => None,
            }
        });
        let trait_ = impl_
            .trait_ref(db)
            .and_then(|trait_ref| trait_ref.path(db)?.reference(db)?.resolve(db))
            .and_then(|resolved| resolved.cast::<PsiNode<RsTraitItem>>())
            .map(AnyRsItemElement::TraitItem);
        let related_struct = struct_.filter(|it| items.contains(it));
        let related_trait = trait_.filter(|it| items.contains(it));
        if let Some(related_item) = related_struct.or(related_trait) {
            groups.entry(related_item).or_default().push(impl_);
        }
    }
    groups
}

/// The nodes of the tree of items to move shown to the user.
#[derive(Default)]
struct MoveItemTree {
    nodes: Vec<MoveItemNode>,
    /// The nodes of the items by their ids.
    members: Vec<(u32, AnyRsItemElement)>,
    next_id: u32,
}

impl MoveItemTree {
    fn next_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn member_node(
        &mut self,
        db: &RoverDb,
        member: AnyRsItemElement,
        items_to_move: &IndexSet<AnyRsItemElement>,
    ) -> MoveItemNode {
        let id = self.next_id();
        let node = MoveItemNode {
            id,
            label: member_label(db, &member),
            kind: member.item_kind_name(db).to_owned(),
            icon_kind: item_icon_kind(db, &member),
            is_helper_group: false,
            selected: items_to_move.contains(&member),
            children: Vec::new(),
        };
        self.members.push((id, member));
        node
    }
}

fn member_label(db: &RoverDb, member: &AnyRsItemElement) -> String {
    if let AnyRsItemElement::ModItem(mod_item) = member {
        let name = AnyRsMod::ModItem(mod_item.clone()).mod_name(db);
        return RsBundle::message("mod.0", &[&name.as_deref().unwrap_or("")]);
    }
    let mut signature = String::new();
    member.signature(db, &mut signature);
    collapse_whitespace(&unescape_html(&remove_html_tags(&signature)))
}

fn item_and_impls_label(db: &RoverDb, item: &AnyRsItemElement) -> String {
    let name = item
        .cast::<rover_core::psi::element::AnyRsNamedElement>()
        .and_then(|it| it.name(db));
    let keyword = match item {
        AnyRsItemElement::StructItem(_) => Some(RsBundle::message("struct", &[])),
        AnyRsItemElement::EnumItem(_) => Some(RsBundle::message("enum", &[])),
        AnyRsItemElement::TypeAlias(_) => Some(RsBundle::message("type2", &[])),
        AnyRsItemElement::TraitItem(_) => Some(RsBundle::message("trait", &[])),
        _ => None,
    };
    match (name, keyword) {
        (Some(name), Some(keyword)) => {
            format!("{keyword} {name}{}", RsBundle::message("and.impls", &[]))
        }
        _ => RsBundle::message("item.and.impls", &[]),
    }
}

fn item_icon_kind(db: &RoverDb, item: &AnyRsItemElement) -> Option<IconKind> {
    use rover_core::psi::ext::RsAbstractable;

    let icon = match item {
        AnyRsItemElement::Constant(it) => RsAbstractable::icon(it, db, 0, true),
        AnyRsItemElement::EnumItem(it) => RsEnumItemExt::icon(it, db, 0),
        AnyRsItemElement::Function(it) => RsAbstractable::icon(it, db, 0, true),
        AnyRsItemElement::ImplItem(it) => RsImplItemExt::icon(it, db, 0),
        AnyRsItemElement::Macro2(_) => RsIcons::MACRO2,
        AnyRsItemElement::ModItem(it) => RsModItemExt::icon(it, db, 0),
        AnyRsItemElement::StructItem(it) => RsStructItemExt::icon(it, db, 0),
        AnyRsItemElement::TraitAlias(it) => RsTraitAliasExt::icon(it, db, 0),
        AnyRsItemElement::TraitItem(it) => RsTraitItemExt::icon(it, db, 0),
        AnyRsItemElement::TypeAlias(it) => RsAbstractable::icon(it, db, 0, true),
        AnyRsItemElement::ExternCrateItem(_)
        | AnyRsItemElement::ForeignModItem(_)
        | AnyRsItemElement::ModDeclItem(_)
        | AnyRsItemElement::UseItem(_) => return None,
    };
    Some(icon.kind)
}

fn remove_html_tags(html: &str) -> String {
    let mut result = String::with_capacity(html.len());
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => result.push(c),
            _ => {}
        }
    }
    result
}

fn unescape_html(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        result.push_str(&rest[..start]);
        rest = &rest[start..];
        let entity = rest.find(';').filter(|&end| end <= 8).and_then(|end| {
            let replacement = match &rest[1..end] {
                "lt" => '<',
                "gt" => '>',
                "amp" => '&',
                "quot" => '"',
                "apos" | "#39" => '\'',
                "nbsp" => '\u{a0}',
                _ => return None,
            };
            Some((replacement, end + 1))
        });
        match entity {
            Some((replacement, len)) => {
                result.push(replacement);
                rest = &rest[len..];
            }
            None => {
                result.push('&');
                rest = &rest[1..];
            }
        }
    }
    result.push_str(rest);
    result
}

/// Replaces every run of whitespace with a single space.
fn collapse_whitespace(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut in_whitespace = false;
    for c in text.chars() {
        if c.is_whitespace() {
            if !in_whitespace {
                result.push(' ');
            }
            in_whitespace = true;
        } else {
            result.push(c);
            in_whitespace = false;
        }
    }
    result
}

/// The module of the file the items are moved to and the edit of an already existing file that
/// creating the module made.
struct TargetMod {
    module: AnyRsMod,
    edit: Option<(FileId, TextEdit)>,
}

impl TargetMod {
    /// The items as they are after the edit made while creating the target module.
    fn remap_items(
        &self,
        db: &RoverDb,
        items: &IndexSet<AnyRsItemElement>,
    ) -> IndexSet<AnyRsItemElement> {
        let Some((file_id, edit)) = &self.edit else {
            return items.clone();
        };
        items
            .iter()
            .map(|item| remap_item(db, item, *file_id, edit).unwrap_or_else(|| item.clone()))
            .collect()
    }
}

fn remap_item(
    db: &RoverDb,
    item: &AnyRsItemElement,
    file_id: FileId,
    edit: &TextEdit,
) -> Option<AnyRsItemElement> {
    let ptr = item.node_key().ptr;
    if item.psi().file_id() != Some(file_id) {
        return Some(item.clone());
    }
    let start = map_offset(edit, ptr.range.start(), true)?;
    let end = map_offset(edit, ptr.range.end(), false)?;
    let ptr = SyntaxNodePtr {
        raw_kind: ptr.raw_kind,
        range: TextRange::try_new(start, end)?,
    };
    AnyRsItemElement::from_psi_node(PsiNode::<RsNode>::from_file_ptr(db, file_id, ptr)?)
}

/// Maps an offset of the text before `edit` to the text after it. Text inserted exactly at the
/// offset comes before the offset if it is the start of a range and after it if it is the end.
fn map_offset(edit: &TextEdit, offset: TextSize, is_start: bool) -> Option<TextSize> {
    let mut result = i64::from(u32::from(offset));
    for indel in edit.iter() {
        let delete = indel.delete;
        if delete.is_empty() {
            if delete.start() > offset || (delete.start() == offset && !is_start) {
                break;
            }
        } else if delete.start() >= offset {
            break;
        } else if offset < delete.end() {
            return None;
        }
        result +=
            i64::from(u32::from(TextSize::of(&indel.insert))) - i64::from(u32::from(delete.len()));
    }
    u32::try_from(result).ok().map(TextSize::new)
}

fn run_processor(
    ctx: &mut RefactoringContext<'_>,
    items_to_move: IndexSet<AnyRsItemElement>,
    target_mod: AnyRsMod,
    search_for_references: bool,
) {
    match RsMoveTopLevelItemsProcessor::new(
        ctx.db,
        items_to_move,
        target_mod,
        search_for_references,
    ) {
        Ok(mut processor) => processor.run(ctx),
        Err(error) => show_error_message(ctx, error.to_string()),
    }
}

fn move_to_file(
    ctx: &mut RefactoringContext<'_>,
    items_to_move: &IndexSet<AnyRsItemElement>,
    source_mod: &AnyRsMod,
    target_file_path: &VfsPath,
    search_for_references: bool,
) {
    let crate_root = source_mod.crate_root(ctx.db);
    match get_or_create_target_mod(ctx, target_file_path, crate_root.as_ref()) {
        Ok(target) => {
            let items_to_move = target.remap_items(ctx.db, items_to_move);
            run_processor(ctx, items_to_move, target.module, search_for_references);
        }
        Err(message) => show_error_message(ctx, message),
    }
}

fn show_error_message(ctx: &mut RefactoringContext<'_>, message: String) {
    tracing::warn!("{message}");
    ctx.check_conflicts(vec![RefactoringConflict::new(message)]);
}

fn get_or_create_target_mod(
    ctx: &mut RefactoringContext<'_>,
    target_file_path: &VfsPath,
    crate_root: Option<&AnyRsMod>,
) -> Result<TargetMod, String> {
    let db = ctx.db;
    if let Some(target_file) = db.vfs().find_file(target_file_path) {
        let file_id = target_file.file_id();
        return match RsFile::from_file_id(db, file_id) {
            Some(file) => Ok(TargetMod {
                module: file.into(),
                edit: None,
            }),
            None => Err(RsBundle::message(
                "dialog.message.target.file.must.be.rust.file",
                &[],
            )),
        };
    }
    create_new_rust_file(ctx, target_file_path, crate_root).map_err(|error| match error {
        Some(error) => RsBundle::message(
            "dialog.message.error.during.creating.new.rust.file",
            &[&error],
        ),
        None => RsBundle::message(
            "dialog.message.can.t.create.new.rust.file.or.attach.it.to.module.tree",
            &[],
        ),
    })
}

/// Creates a new Rust file (along with its parent directories) and attaches it to the parent
/// module. The created file and directories are deleted again if it can't be attached.
fn create_new_rust_file(
    ctx: &mut RefactoringContext<'_>,
    file_path: &VfsPath,
    crate_root: Option<&AnyRsMod>,
) -> Result<TargetMod, Option<String>> {
    let db = ctx.db;
    let created_directories: Vec<VfsPath> =
        std::iter::successors(file_path.parent(), VfsPath::parent)
            .take_while(|directory| db.vfs().find_file(directory).is_none())
            .collect();
    ctx.transaction
        .add_file_system_edit(FileSystemEdit::Create {
            path: file_path.clone(),
            text: String::new(),
        });
    ctx.commit().map_err(|it| Some(it.to_string()))?;
    let parent_mod_and_name = parent_mod_and_name(db, file_path, crate_root);
    if let Some(None) = parent_mod_and_name {
        for path in std::iter::once(file_path.clone()).chain(created_directories) {
            ctx.transaction
                .add_file_system_edit(FileSystemEdit::Delete { path });
        }
        ctx.commit().map_err(|it| Some(it.to_string()))?;
        return Err(None);
    }
    let mut edit = None;
    if let Some(Some((parent_mod, mod_name))) = parent_mod_and_name {
        let factory = RsPsiFactory::new();
        let mod_decl = factory.create_mod_decl_item(&mod_name);
        let mut editor = SyntaxEditor::new(parent_mod.syntax(db).root());
        parent_mod.insert_mod_decl(db, &mut editor, &factory, mod_decl.syntax());
        let file_id = editor.root().file_id();
        let text_edit = editor
            .finish()
            .map_err(|it| Some(it.to_string()))?
            .text_edit;
        if let Some(file_id) = file_id {
            ctx.transaction
                .add_file_edit(file_id, text_edit.clone())
                .map_err(|it| Some(it.to_string()))?;
            let original_len = db
                .file_text(file_id)
                .map_or(TextSize::ZERO, |text| TextSize::of(&text));
            edit = Some((file_id, original_len, text_edit));
        }
    }
    ctx.commit().map_err(|it| Some(it.to_string()))?;
    let edit = match edit {
        Some((file_id, original_len, text_edit)) => {
            add_reformat_edit(
                db,
                &mut ctx.transaction,
                file_id,
                &changed_ranges(&text_edit),
            )
            .map_err(|it| Some(it.to_string()))?;
            let text_edit = match ctx.transaction.pending_text_edit(file_id) {
                Some(reformat) => compose_text_edits(original_len, &text_edit, reformat),
                None => text_edit,
            };
            ctx.commit().map_err(|it| Some(it.to_string()))?;
            Some((file_id, text_edit))
        }
        None => None,
    };
    let file = db
        .vfs()
        .find_file(file_path)
        .and_then(|file| RsFile::from_file_id(db, file.file_id()))
        .ok_or(None)?;
    Ok(TargetMod {
        module: file.into(),
        edit,
    })
}

/// Finds the parent module of the file `file_path` and the name of the module declaration for the
/// file. `Some(None)` if the file is not a crate root and can't be attached to the module tree,
/// `None` if the file is a crate root.
fn parent_mod_and_name(
    db: &RoverDb,
    file_path: &VfsPath,
    crate_root: Option<&AnyRsMod>,
) -> Option<Option<(AnyRsMod, String)>> {
    let is_crate_root = crate_root
        .and_then(|it| it.cargo_workspace(db))
        .is_some_and(|workspace| workspace.is_crate_root(file_path));
    if is_crate_root {
        return None;
    }
    let attach = || {
        let (parent_mod_owning_directory, mod_name) = if file_path.name() == MOD_RS_FILE {
            let directory = file_path.parent()?;
            (directory.parent()?, directory.name().to_owned())
        } else {
            (
                file_path.parent()?,
                file_path.name_without_extension().to_owned(),
            )
        };
        let parent_mod = get_owning_mod(db, &parent_mod_owning_directory, crate_root)?;
        Some((parent_mod, mod_name))
    };
    Some(attach())
}

/// The module that owns `directory`.
fn get_owning_mod(
    db: &RoverDb,
    directory: &VfsPath,
    crate_root: Option<&AnyRsMod>,
) -> Option<AnyRsMod> {
    // TODO: if crateRoot is binary crate (main.rs) and directory is root (src/)
    //  Should we return binary crate or library crate (lib.rs)?
    if let Some(crate_root) = crate_root
        && crate_root.get_owned_directory(db, false).as_ref() == Some(directory)
    {
        return Some(crate_root.clone());
    }

    let module = get_owning_mod_at_default_location(db, directory)
        .map(AnyRsMod::from)
        .or_else(|| {
            crate_root.and_then(|crate_root| {
                get_owning_mod_walking_from_crate_root(db, directory, crate_root)
            })
        })
        .or_else(|| {
            let workspace = crate_root?.cargo_workspace(db)?;
            get_owning_mod_walking_from_all_crate_roots(db, directory, &workspace)
        })?;

    // Otherwise it is e.g. because of `#[path]` attributes on mod declarations
    (module.get_owned_directory(db, false).as_ref() == Some(directory)).then_some(module)
}

fn get_owning_mod_walking_from_crate_root(
    db: &RoverDb,
    directory: &VfsPath,
    crate_root: &AnyRsMod,
) -> Option<AnyRsMod> {
    let crate_root_directory = crate_root.get_owned_directory(db, false)?;
    if !directory.starts_with(&crate_root_directory) {
        return None;
    }
    if *directory == crate_root_directory {
        return Some(crate_root.clone());
    }
    let relative_path = directory.relative_to(&crate_root_directory)?;
    let mut module = crate_root.clone();
    for segment in relative_path.split('/') {
        module = module.get_child_module(db, segment)?;
    }
    Some(module)
}

fn get_owning_mod_walking_from_all_crate_roots(
    db: &RoverDb,
    directory: &VfsPath,
    cargo_workspace: &CargoWorkspace,
) -> Option<AnyRsMod> {
    cargo_workspace
        .packages()
        .filter(|package| package.origin() == PackageOrigin::Workspace)
        .flat_map(|package| package.targets().collect::<Vec<_>>())
        .find_map(|target| {
            let crate_root = db
                .vfs()
                .find_file(&target.crate_root())
                .and_then(|file| RsFile::from_file_id(db, file.file_id()))?;
            get_owning_mod_walking_from_crate_root(db, directory, &crate_root.into())
        })
}

#[cfg(test)]
mod tests {
    use rover_syntax::text_edit::Indel;

    use super::*;

    #[test]
    fn signature_text_is_plain() {
        let html = "pub fn <b>foo</b>(x: &amp;i32)\n   -&gt; <i>u8</i>";
        assert_eq!(
            collapse_whitespace(&unescape_html(&remove_html_tags(html))),
            "pub fn foo(x: &i32) -> u8"
        );
        assert_eq!(unescape_html("a & b &unknown; c"), "a & b &unknown; c");
    }

    #[test]
    fn insertion_at_item_start_moves_the_item() {
        let edit =
            TextEdit::from_indels(vec![Indel::insert(TextSize::new(10), "mod foo;\n\n")]).unwrap();
        assert_eq!(
            map_offset(&edit, TextSize::new(10), true),
            Some(TextSize::new(20))
        );
        assert_eq!(
            map_offset(&edit, TextSize::new(10), false),
            Some(TextSize::new(10))
        );
        assert_eq!(
            map_offset(&edit, TextSize::new(5), true),
            Some(TextSize::new(5))
        );
        assert_eq!(
            map_offset(&edit, TextSize::new(30), false),
            Some(TextSize::new(40))
        );
    }
}
