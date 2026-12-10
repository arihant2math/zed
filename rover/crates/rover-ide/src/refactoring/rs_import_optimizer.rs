//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/RsImportOptimizer.kt

use std::iter;
use std::sync::Arc;

use rover_base::ids::FileId;
use rover_base::text::TextSize;
use rover_core::import::{COMPARATOR_FOR_SPECKS_IN_USE_GROUP, UseItemWrapper};
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsItemsOwner, RsItemsOwnerExt, RsReferenceElement, RsReferenceElementBase, RsUseGroupExt,
    RsUseSpeckExt,
};
use rover_core::psi::rs_file::{RsFile, RsFileBase};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsExternCrateItem, RsUseGroup, RsUseItem, RsUseSpeck};
use rover_syntax::ptr::NodeKey;
use rover_syntax::red::{SyntaxElement, SyntaxNode, TreeOrigin};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::token_type::RS_COMMENTS;
use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use crate::framework::action::ActionContext;
use crate::inspections::lints::{
    PathUsageMap, RsPathUsageAnalysisExt, RsUnusedImportInspection,
    RsUnusedImportInspectionRsUseSpeckExt,
};

/// "Optimize imports": removes unused imports, sorts `use` items and the specks of use groups,
/// removes braces around single specks, and sorts `extern crate` items.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsImportOptimizer;

/// The result of optimizing a use speck.
enum Optimized {
    Unchanged,
    /// The speck after the optimization, a node of another tree.
    Changed(SyntaxNode),
    /// The speck is empty and should be removed.
    Removed,
}

impl RsImportOptimizer {
    pub fn supports(&self, file: &RsFileBase) -> bool {
        matches!(file, RsFileBase::File(_))
    }

    /// Optimizes the imports of `file`, after committing the pending modifications of `ctx`.
    pub fn process_file(&self, ctx: &mut ActionContext<'_>, file: &RsFile) {
        let db = ctx.db;
        let Some(file_id) = file.file_id() else {
            return;
        };
        if let Err(error) = ctx.commit() {
            tracing::error!("failed to commit the pending modifications: {error}");
            return;
        }
        let Some(file) = RsFile::from_file_id(db, file_id) else {
            return;
        };
        let mut editor = SyntaxEditor::new(file.syntax(db));
        self.optimize_and_reorder_use_items(db, &mut editor, &file);
        if add_file_edit(ctx, file_id, editor) {
            if let Err(error) = ctx.commit() {
                tracing::error!("failed to commit the optimized imports: {error}");
                return;
            }
        }

        let Some(file) = RsFile::from_file_id(db, file_id) else {
            return;
        };
        let mut editor = SyntaxEditor::new(file.syntax(db));
        self.reorder_extern_crates(db, &mut editor, &file);
        add_file_edit(ctx, file_id, editor);
    }

    fn reorder_extern_crates(&self, db: &RoverDb, editor: &mut SyntaxEditor, file: &RsFile) {
        let Some(first) = file.psi_node().first_item(db) else {
            return;
        };
        let first = first.syntax(db);
        let mut extern_crates: Vec<(Option<SmolStr>, SyntaxNode)> = file
            .children_of_type::<PsiNode<RsExternCrateItem>>(db)
            .iter()
            .map(|item| {
                (
                    RsReferenceElementBase::reference_name(item, db),
                    item.syntax(db),
                )
            })
            .collect();
        if extern_crates.is_empty() {
            return;
        }
        let runs = Run::group(
            &extern_crates
                .iter()
                .map(|(_, node)| node.clone())
                .collect::<Vec<_>>(),
        );
        extern_crates.sort_by(|(a, _), (b, _)| a.cmp(b));

        let factory = RsPsiFactory::new();
        let mut inserted: Vec<SyntaxElement> = Vec::with_capacity(extern_crates.len() * 2);
        for (_, node) in extern_crates {
            inserted.push(node.into());
            inserted.push(factory.create_newline().into());
        }
        // The whitespace after the run of `first` is kept and separates the items from what follows
        if runs
            .iter()
            .any(|run| run.contains(&first) && run.after.is_some())
        {
            inserted.pop();
        }
        editor.insert_all_before(first.clone(), inserted);
        delete_leading_whitespace_of_file(editor, &first);
        delete_runs(editor, &runs, Some(&first), true);
    }

    fn optimize_and_reorder_use_items(
        &self,
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        file: &RsFile,
    ) {
        for_each_scope(db, file, |scope, uses, path_usage| {
            let path_usage = path_usage.as_deref();
            match &scope {
                AnyRsItemsOwner::File(_) | AnyRsItemsOwner::ModItem(_) => {
                    Self::replace_order_of_use_items(db, editor, &scope, &uses, path_usage);
                }
                AnyRsItemsOwner::Block(_) => {
                    Self::optimize_use_items_of_scope(db, editor, &uses, path_usage);
                }
                AnyRsItemsOwner::ReplCodeFragment(_) => {}
            }
        });
    }

    /// Removes the unused imports of the modules of `file` and simplifies their use groups,
    /// without reordering `use` items.
    pub fn optimize_use_items(db: &RoverDb, editor: &mut SyntaxEditor, file: &RsFile) {
        for_each_scope(db, file, |scope, uses, path_usage| {
            if matches!(
                scope,
                AnyRsItemsOwner::File(_) | AnyRsItemsOwner::ModItem(_)
            ) {
                Self::optimize_use_items_of_scope(db, editor, &uses, path_usage.as_deref());
            }
        });
    }

    fn optimize_use_items_of_scope(
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        uses: &[PsiNode<RsUseItem>],
        path_usage: Option<&PathUsageMap>,
    ) {
        let removed: Vec<SyntaxNode> = uses
            .iter()
            .filter(|use_item| Self::optimize_use_item(db, editor, use_item, path_usage))
            .map(|use_item| use_item.syntax(db))
            .collect();
        delete_runs(editor, &Run::group(&removed), None, false);
    }

    /// Returns `true` if `use_item` is empty and should be removed by the caller.
    fn optimize_use_item(
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        use_item: &PsiNode<RsUseItem>,
        path_usage: Option<&PathUsageMap>,
    ) -> bool {
        let Some(use_speck) = use_item.use_speck(db) else {
            return false;
        };
        !Self::optimize_use_speck(db, editor, &use_speck, path_usage)
    }

    /// Returns `false` if `use_speck` is empty and should be removed. `path_usage` is computed
    /// before any modification.
    fn optimize_use_speck(
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        use_speck: &PsiNode<RsUseSpeck>,
        path_usage: Option<&PathUsageMap>,
    ) -> bool {
        match Self::optimized_use_speck(db, use_speck, path_usage) {
            Optimized::Removed => false,
            Optimized::Unchanged => true,
            Optimized::Changed(optimized) => {
                editor.replace(use_speck.syntax(db), optimized);
                true
            }
        }
    }

    /// Optimizes the specks of the group of `use_speck` first, then the group itself, each on
    /// the result of the previous step as the tree of a syntax editor is immutable.
    fn optimized_use_speck(
        db: &RoverDb,
        use_speck: &PsiNode<RsUseSpeck>,
        path_usage: Option<&PathUsageMap>,
    ) -> Optimized {
        let Some(use_group) = use_speck.use_group(db) else {
            return match path_usage {
                Some(path_usage) if !use_speck.is_used(db, path_usage) => Optimized::Removed,
                _ => Optimized::Unchanged,
            };
        };

        let mut removed = Vec::new();
        let mut replaced = Vec::new();
        for speck in use_group.use_speck_list(db) {
            match Self::optimized_use_speck(db, &speck, path_usage) {
                Optimized::Unchanged => {}
                Optimized::Changed(optimized) => replaced.push((speck.syntax(db), optimized)),
                Optimized::Removed => removed.push(speck.syntax(db)),
            }
        }

        let original = use_speck.syntax(db);
        let mut current = original.clone();
        let mut current_speck = use_speck.clone();
        if !removed.is_empty() || !replaced.is_empty() {
            let mut editor = SyntaxEditor::new(original.clone());
            remove_specks_from_group(&mut editor, &use_group.syntax(db), &removed);
            for (speck, optimized) in replaced {
                editor.replace(speck, optimized);
            }
            let Some(updated) = finish_node(editor, &original) else {
                return Optimized::Unchanged;
            };
            let Some(updated_speck) = RsUseSpeck::cast(updated.clone()) else {
                return Optimized::Unchanged;
            };
            current = updated;
            current_speck = PsiNode::new(updated_speck);
        }

        if Self::remove_use_speck_if_empty(db, &current_speck) {
            return Optimized::Removed;
        }
        let mut editor = SyntaxEditor::new(current.clone());
        if !Self::remove_curly_braces_if_possible(db, &mut editor, &current_speck)
            && let Some(use_group) = current_speck.use_group(db)
        {
            Self::sort_use_specks(db, &mut editor, &use_group);
        }
        let optimized = finish_node(editor, &current).unwrap_or(current);
        if optimized.text() == original.text() {
            Optimized::Unchanged
        } else {
            Optimized::Changed(optimized)
        }
    }

    /// Sorts the specks of `use_group` with `COMPARATOR_FOR_SPECKS_IN_USE_GROUP`.
    pub fn sort_use_specks(
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        use_group: &PsiNode<RsUseGroup>,
    ) {
        let specks = use_group.use_speck_list(db);
        let mut sorted = specks.clone();
        sorted.sort_by(|a, b| COMPARATOR_FOR_SPECKS_IN_USE_GROUP(db, a, b));
        for (speck, sorted_speck) in specks.iter().zip(&sorted) {
            if speck != sorted_speck {
                // A copy, so that swapping specks of a tree inserted by the editor isn't cyclic
                let copy = SyntaxNode::new_root(
                    sorted_speck.syntax(db).green().clone(),
                    TreeOrigin::synthetic(),
                );
                editor.replace(speck.syntax(db), copy);
            }
        }
    }

    /// Returns `true` if the braces of a trivial group were removed, e.g.
    /// `use aaa::{bbb};` -> `use aaa::bbb;`.
    fn remove_curly_braces_if_possible(
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        use_speck: &PsiNode<RsUseSpeck>,
    ) -> bool {
        let Some(name) = use_speck
            .use_group(db)
            .and_then(|use_group| use_group.as_trivial(db))
            .map(|trivial| trivial.text(db))
        else {
            return false;
        };
        let temp_path = match use_speck.path(db) {
            Some(path) => format!("{}::{name}", path.text(db)),
            None => name,
        };
        let new_use_speck = RsPsiFactory::new().create_use_speck(&temp_path);
        editor.replace(use_speck.syntax(db), new_use_speck.syntax().clone());
        true
    }

    /// Returns `true` if `use_speck` has an empty group, e.g. `aaa::{}` or `{}`. The caller
    /// removes the speck, or the whole `use` item if the speck is its root.
    fn remove_use_speck_if_empty(db: &RoverDb, use_speck: &PsiNode<RsUseSpeck>) -> bool {
        use_speck
            .use_group(db)
            .is_some_and(|use_group| use_group.use_speck_list(db).is_empty())
    }

    fn replace_order_of_use_items(
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        scope: &AnyRsItemsOwner,
        uses: &[PsiNode<RsUseItem>],
        path_usage: Option<&PathUsageMap>,
    ) {
        // We should ignore all items before `{` in inline modules
        let offset = match scope {
            AnyRsItemsOwner::ModItem(mod_item) => mod_item
                .syntax_node(db)
                .lbrace()
                .map_or(TextSize::ZERO, |lbrace| lbrace.text_range().end()),
            _ => TextSize::ZERO,
        };
        let Some(first) = scope.syntax(db).children().find(|child| {
            child.text_range().start() >= offset
                && child.error_message().is_none()
                && !matches!(
                    child.kind(),
                    kind if kind == SyntaxKind::EXTERN_CRATE_ITEM.raw()
                        || kind == SyntaxKind::INNER_ATTR.raw()
                        || kind == SyntaxKind::OUTER_ATTR.raw()
                )
        }) else {
            return;
        };

        let mut sorted_uses: Vec<(UseItemWrapper, SyntaxNode)> = Vec::new();
        for use_item in uses {
            let wrapper = UseItemWrapper::new(db, use_item.clone());
            let Some(use_speck) = use_item.use_speck(db) else {
                continue;
            };
            let item = use_item.syntax(db);
            let optimized_item = match Self::optimized_use_speck(db, &use_speck, path_usage) {
                Optimized::Removed => continue,
                Optimized::Unchanged => item,
                Optimized::Changed(optimized) => {
                    let mut item_editor = SyntaxEditor::new(item.clone());
                    item_editor.replace(use_speck.syntax(db), optimized);
                    finish_node(item_editor, &item).unwrap_or(item)
                }
            };
            sorted_uses.push((wrapper, optimized_item));
        }
        sorted_uses.sort_by(|(a, _), (b, _)| a.cmp(b));

        let removed: Vec<SyntaxNode> = uses.iter().map(|use_item| use_item.syntax(db)).collect();
        let runs = Run::group(&removed);
        let ends_before_rbrace = runs
            .iter()
            .any(|run| run.contains(&first) && run.ends_before_rbrace());

        let factory = RsPsiFactory::new();
        let indent = indent_before(&first);
        let mut inserted: Vec<SyntaxElement> = Vec::with_capacity(sorted_uses.len() * 2);
        for (index, (wrapper, item)) in sorted_uses.iter().enumerate() {
            inserted.push(item.clone().into());
            let next = sorted_uses.get(index + 1);
            if next.is_none() && ends_before_rbrace {
                break;
            }
            let add_new_line = Some(wrapper.package_group_level)
                != next.map(|(next_wrapper, _)| next_wrapper.package_group_level)
                && (next.is_some()
                    || matches!(
                        scope,
                        AnyRsItemsOwner::File(_) | AnyRsItemsOwner::ModItem(_)
                    ));
            let new_lines = if add_new_line { "\n\n" } else { "\n" };
            inserted.push(
                factory
                    .create_whitespace(&format!("{new_lines}{indent}"))
                    .into(),
            );
        }
        if inserted.is_empty() {
            delete_runs(editor, &runs, None, false);
        } else {
            editor.insert_all_before(first.clone(), inserted);
            delete_leading_whitespace_of_file(editor, &first);
            delete_runs(editor, &runs, Some(&first), false);
        }
    }
}

/// Calls `callback` for every module and block of `file` with its `use` items (except
/// re-exports of legacy macros) and their usages.
fn for_each_scope(
    db: &RoverDb,
    file: &RsFile,
    mut callback: impl FnMut(AnyRsItemsOwner, Vec<PsiNode<RsUseItem>>, Option<Arc<PathUsageMap>>),
) {
    let mut uses_by_scope: Vec<(PsiNode<RsNode>, Vec<PsiNode<RsUseItem>>)> = Vec::new();
    let mut scope_indices: FxHashMap<NodeKey, usize> = FxHashMap::default();
    for use_item in file.descendants_of_type::<PsiNode<RsUseItem>>(db) {
        if is_reexport_of_legacy_macro_rs_use_item(db, &use_item) {
            continue;
        }
        let Some(scope) = use_item.parent(db) else {
            continue;
        };
        let index = *scope_indices.entry(scope.node_key()).or_insert_with(|| {
            uses_by_scope.push((scope, Vec::new()));
            uses_by_scope.len() - 1
        });
        uses_by_scope[index].1.push(use_item);
    }
    for (scope, uses) in uses_by_scope {
        let Some(scope) = AnyRsItemsOwner::from_psi_node(scope) else {
            continue;
        };
        let path_usage = get_path_usage(db, &scope);
        callback(scope, uses, path_usage);
    }
}

/// The usages of paths in `scope`, `None` if the unused import inspection is disabled.
fn get_path_usage(db: &RoverDb, scope: &AnyRsItemsOwner) -> Option<Arc<PathUsageMap>> {
    if !RsUnusedImportInspection::is_enabled(db) {
        return None;
    }
    Some(scope.path_usage(db))
}

/// Whether the item re-exports a `macro_rules!` macro, e.g. `pub(crate) use foo;` or
/// `pub(crate) use foo_ as foo;`.
fn is_reexport_of_legacy_macro_rs_use_item(db: &RoverDb, use_item: &PsiNode<RsUseItem>) -> bool {
    let Some(use_speck) = use_item.use_speck(db) else {
        return false;
    };
    match use_speck.use_group(db) {
        None => is_reexport_of_legacy_macro_rs_use_speck(db, &use_speck),
        Some(use_group) => {
            !use_speck.has_colon_colon(db)
                && use_group
                    .use_speck_list(db)
                    .iter()
                    .any(|speck| is_reexport_of_legacy_macro_rs_use_speck(db, speck))
        }
    }
}

fn is_reexport_of_legacy_macro_rs_use_speck(db: &RoverDb, use_speck: &PsiNode<RsUseSpeck>) -> bool {
    let Some(path) = use_speck.path(db) else {
        return false;
    };
    if path.syntax_node(db).coloncolon().is_some() {
        return false;
    }
    let resolved = path
        .reference(db)
        .and_then(|reference| reference.resolve(db));
    // TODO: Check not null when we will support resolving legacy macro in `use foo as bar;`
    let is_macro = match resolved {
        Some(element) => matches!(element, AnyRsElement::Macro(_)),
        None => use_speck.alias(db).is_some(),
    };
    is_macro && !use_speck.is_star_import(db) && use_speck.use_group(db).is_none()
}

/// Adds the edit of `editor` to the transaction of `ctx`. Returns `false` if it changes nothing.
fn add_file_edit(ctx: &mut ActionContext<'_>, file_id: FileId, editor: SyntaxEditor) -> bool {
    let edit = editor.finish_text_edit();
    if edit.is_empty() {
        return false;
    }
    if let Some(text) = ctx.db.file_text(file_id)
        && edit.apply(&text) == *text
    {
        return false;
    }
    match ctx.transaction.add_file_edit(file_id, edit) {
        Ok(()) => true,
        Err(error) => {
            tracing::error!("failed to add the optimized imports: {error}");
            false
        }
    }
}

/// Applies the edits of `editor`, made inside `original`, and returns the node that replaced
/// `original` in the edited tree.
fn finish_node(editor: SyntaxEditor, original: &SyntaxNode) -> Option<SyntaxNode> {
    let edit = match editor.finish() {
        Ok(edit) => edit,
        Err(error) => {
            tracing::error!("invalid syntax edit: {error}");
            return None;
        }
    };
    let start = original.text_range().start();
    let token = edit.new_root.token_at_offset(start).right_biased()?;
    token
        .parent()?
        .ancestors()
        .find(|node| node.kind() == original.kind() && node.text_range().start() == start)
}

/// Removes `removed` specks of `group`, each with the comma that separates it from the
/// specks that stay: the following one, or the preceding one for the last speck.
fn remove_specks_from_group(editor: &mut SyntaxEditor, group: &SyntaxNode, removed: &[SyntaxNode]) {
    let mut elements: Vec<SyntaxElement> = group.children_with_tokens().collect();
    for speck in removed {
        let speck = SyntaxElement::from(speck.clone());
        let Some(position) = elements.iter().position(|element| *element == speck) else {
            continue;
        };
        let is_separator = |element: &SyntaxElement| {
            !is_whitespace_or_comment(element) && element.kind() == SyntaxKind::COMMA.raw()
        };
        let following = elements[position + 1..]
            .iter()
            .position(|element| !is_whitespace_or_comment(element))
            .map(|index| position + 1 + index)
            .filter(|&index| is_separator(&elements[index]));
        let preceding = elements[..position]
            .iter()
            .rposition(|element| !is_whitespace_or_comment(element))
            .filter(|&index| is_separator(&elements[index]));
        let before = position
            .checked_sub(1)
            .filter(|&index| is_whitespace(&elements[index]));

        let mut to_remove = vec![position];
        match (following, preceding) {
            (Some(comma), _) => {
                let after = (comma + 1 < elements.len() && is_whitespace(&elements[comma + 1]))
                    .then_some(comma + 1);
                to_remove.push(comma);
                to_remove.extend(before.or(after));
            }
            (None, Some(comma)) => {
                to_remove.push(comma);
                to_remove.extend(before);
            }
            (None, None) => {}
        }
        to_remove.sort_unstable_by(|a, b| b.cmp(a));
        for index in to_remove {
            editor.delete(elements.remove(index));
        }
    }
}

/// Consecutive removed items, separated only by whitespace.
struct Run {
    items: Vec<SyntaxNode>,
    inner_whitespace: Vec<SyntaxElement>,
    /// The whitespace before the first item and after the last one.
    before: Option<SyntaxElement>,
    after: Option<SyntaxElement>,
    /// The elements around the run, skipping whitespace.
    previous: Option<SyntaxElement>,
    next: Option<SyntaxElement>,
}

impl Run {
    /// Groups `items`, in document order, in runs.
    fn group(items: &[SyntaxNode]) -> Vec<Run> {
        let mut runs: Vec<Run> = Vec::new();
        for item in items {
            let whitespace = runs
                .last()
                .and_then(|run| run.items.last())
                .and_then(|last| whitespace_between(last, item));
            match (runs.last_mut(), whitespace) {
                (Some(run), Some(whitespace)) => {
                    run.inner_whitespace.extend(whitespace);
                    run.items.push(item.clone());
                }
                _ => runs.push(Run::new(item)),
            }
        }
        for run in &mut runs {
            let first = SyntaxElement::from(run.items[0].clone());
            let last = SyntaxElement::from(run.items[run.items.len() - 1].clone());
            run.before = first.prev_sibling_or_token().filter(is_whitespace);
            run.after = last.next_sibling_or_token().filter(is_whitespace);
            run.previous = iter::successors(first.prev_sibling_or_token(), |element| {
                element.prev_sibling_or_token()
            })
            .find(|element| !is_whitespace(element));
            run.next = iter::successors(last.next_sibling_or_token(), |element| {
                element.next_sibling_or_token()
            })
            .find(|element| !is_whitespace(element));
        }
        runs
    }

    fn new(item: &SyntaxNode) -> Run {
        Run {
            items: vec![item.clone()],
            inner_whitespace: Vec::new(),
            before: None,
            after: None,
            previous: None,
            next: None,
        }
    }

    fn contains(&self, item: &SyntaxNode) -> bool {
        self.items.contains(item)
    }

    fn ends_before_rbrace(&self) -> bool {
        self.next
            .as_ref()
            .is_some_and(|next| next.kind() == SyntaxKind::RBRACE.raw())
    }

    fn starts_after_lbrace(&self) -> bool {
        self.previous
            .as_ref()
            .is_some_and(|previous| previous.kind() == SyntaxKind::LBRACE.raw())
    }
}

/// Deletes the items of `runs` and the whitespace after each run, so that the items that follow
/// move up. Before a closing brace the whitespace before the run is deleted instead, to keep
/// the brace on its own line, and the braces of a block left empty are joined. The whitespace
/// around the run that contains `anchor`, where new items are inserted, is kept.
fn delete_runs(
    editor: &mut SyntaxEditor,
    runs: &[Run],
    anchor: Option<&SyntaxNode>,
    keep_whitespace_after_anchor: bool,
) {
    for run in runs {
        let has_anchor = anchor.is_some_and(|anchor| run.contains(anchor));
        for item in &run.items {
            editor.delete(item.clone());
        }
        for whitespace in &run.inner_whitespace {
            editor.delete(whitespace.clone());
        }
        if run.ends_before_rbrace() {
            if !has_anchor {
                if let Some(before) = &run.before {
                    editor.delete(before.clone());
                }
                if run.starts_after_lbrace()
                    && let Some(after) = &run.after
                {
                    editor.delete(after.clone());
                }
            }
        } else if !(has_anchor && keep_whitespace_after_anchor)
            && let Some(after) = &run.after
        {
            editor.delete(after.clone());
        }
    }
}

/// Deletes the whitespace before `element` if it starts the file: the formatter run on the
/// inserted items leaves no whitespace at the start of a file.
fn delete_leading_whitespace_of_file(editor: &mut SyntaxEditor, element: &SyntaxNode) {
    if element.parent().is_some_and(|parent| parent.parent().is_none())
        && let Some(whitespace) = element.prev_sibling_or_token().filter(is_whitespace)
        && whitespace.prev_sibling_or_token().is_none()
    {
        editor.delete(whitespace);
    }
}

fn whitespace_between(first: &SyntaxNode, second: &SyntaxNode) -> Option<Vec<SyntaxElement>> {
    let mut whitespace = Vec::new();
    let mut element = first.next_sibling_or_token();
    while let Some(current) = element {
        if !is_whitespace(&current) {
            return (current.as_node() == Some(second)).then_some(whitespace);
        }
        element = current.next_sibling_or_token();
        whitespace.push(current);
    }
    None
}

/// The indentation of the line `element` starts on, if it is the first element of the line.
fn indent_before(element: &SyntaxNode) -> String {
    let Some(SyntaxElement::Token(whitespace)) =
        element.prev_sibling_or_token().filter(is_whitespace)
    else {
        return String::new();
    };
    match whitespace.text().rsplit_once('\n') {
        Some((_, indent)) => indent.to_owned(),
        None => String::new(),
    }
}

fn is_whitespace(element: &SyntaxElement) -> bool {
    element.kind() == SyntaxKind::WHITE_SPACE.raw()
}

fn is_whitespace_or_comment(element: &SyntaxElement) -> bool {
    is_whitespace(element) || RS_COMMENTS.contains(element.kind())
}

#[cfg(test)]
mod tests {
    use rover_syntax::parser::parse_file;

    use super::*;

    fn edited_text(text: &str, edit: impl FnOnce(&SyntaxNode, &mut SyntaxEditor)) -> String {
        let root = parse_file(text, FileId(1)).syntax_node();
        let mut editor = SyntaxEditor::new(root.clone());
        edit(&root, &mut editor);
        editor.finish_text_edit().apply(text)
    }

    fn nodes_of_kind(root: &SyntaxNode, kind: SyntaxKind, texts: &[&str]) -> Vec<SyntaxNode> {
        root.descendants()
            .filter(|node| node.kind() == kind.raw() && texts.contains(&node.text().as_str()))
            .collect()
    }

    fn remove_use_items(text: &str, removed: &[&str]) -> String {
        edited_text(text, |root, editor| {
            let items = nodes_of_kind(root, SyntaxKind::USE_ITEM, removed);
            delete_runs(editor, &Run::group(&items), None, false);
        })
    }

    fn remove_specks(text: &str, removed: &[&str]) -> String {
        edited_text(text, |root, editor| {
            let group = root
                .descendants()
                .find(|node| node.kind() == SyntaxKind::USE_GROUP.raw())
                .unwrap();
            let specks = nodes_of_kind(&group, SyntaxKind::USE_SPECK, removed);
            remove_specks_from_group(editor, &group, &specks);
        })
    }

    #[test]
    fn removed_only_item_of_block_joins_braces() {
        assert_eq!(
            remove_use_items("mod foo {\n    use a::S;\n}", &["use a::S;"]),
            "mod foo {}"
        );
        assert_eq!(
            remove_use_items(
                "mod foo {\n    use a::S;\n    use b::S;\n}",
                &["use a::S;", "use b::S;"]
            ),
            "mod foo {}"
        );
    }

    #[test]
    fn removed_item_takes_the_following_whitespace() {
        let text = "fn f() {\n    use a;\n    use b;\n    g();\n}";
        assert_eq!(
            remove_use_items(text, &["use b;"]),
            "fn f() {\n    use a;\n    g();\n}"
        );
        assert_eq!(
            remove_use_items(text, &["use a;", "use b;"]),
            "fn f() {\n    g();\n}"
        );
    }

    #[test]
    fn removed_last_item_keeps_the_closing_brace_line() {
        assert_eq!(
            remove_use_items("fn f() {\n    g();\n    use a;\n}", &["use a;"]),
            "fn f() {\n    g();\n}"
        );
        assert_eq!(
            remove_use_items("fn f() {}\nuse a;", &["use a;"]),
            "fn f() {}\n"
        );
    }

    #[test]
    fn removed_specks_take_one_comma_and_whitespace() {
        assert_eq!(remove_specks("use a::{R, S, T};", &["S"]), "use a::{R, T};");
        assert_eq!(remove_specks("use a::{S, T};", &["S"]), "use a::{T};");
        assert_eq!(remove_specks("use a::{T, S};", &["S"]), "use a::{T};");
        assert_eq!(
            remove_specks("use a::{R, S1, S2, T};", &["S1", "S2"]),
            "use a::{R, T};"
        );
        assert_eq!(
            remove_specks("use a::{A, B, X, Y};", &["X", "Y"]),
            "use a::{A, B};"
        );
        assert_eq!(
            remove_specks("use a::{\n    A,\n    X,\n    B,\n};", &["X"]),
            "use a::{\n    A,\n    B,\n};"
        );
        assert_eq!(
            remove_specks("use a::{\n    A,\n    X\n};", &["X"]),
            "use a::{\n    A\n};"
        );
    }
}
