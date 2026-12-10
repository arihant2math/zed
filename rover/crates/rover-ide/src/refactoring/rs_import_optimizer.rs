//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/RsImportOptimizer.kt

use std::cmp::Ordering;
use std::iter;
use std::sync::Arc;

use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::import::{COMPARATOR_FOR_SPECKS_IN_USE_GROUP, UseItemWrapper};
use rover_core::macros::{
    MacroExpansionKind, RsExpandedElementRsPossibleMacroCallExt, RsExpandedElementSyntaxTokenExt,
    RsMacroData,
};
use rover_core::psi::ProcMacroAttribute;
use rover_core::psi::attr_cache::AttrCache;
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsAttrProcMacroOwner, AnyRsItemsOwner, AnyRsPossibleMacroCall, RsAttrProcMacroOwner,
    RsNamedElement, RsPossibleMacroCallExt, RsReferenceElement, RsTraitOrImplExt, RsUseGroupExt,
    RsUseSpeckExt,
};
use rover_core::psi::rs_file::{RsFile, RsFileBase};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_db::edit::text_diff;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsExternCrateItem, RsMacroCall, RsTraitItem, RsUseGroup, RsUseItem, RsUseSpeck,
};
use rover_syntax::literal::unescape_identifier;
use rover_syntax::parser::parse_file_with_origin;
use rover_syntax::ptr::NodeKey;
use rover_syntax::red::{SyntaxElement, SyntaxNode, TreeOrigin};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::TextEdit;
use rover_syntax::token_type::RS_COMMENTS;
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;

use crate::framework::action::ActionContext;
use crate::inspections::lints::{
    PathUsageMap, RsPathUsageAnalysisExt, RsUnusedImportInspection,
    RsUnusedImportInspectionRsUseSpeckExt,
};
use crate::refactoring::rustfmt_import_style::{
    GroupImports, ImportGroup, RustfmtImportStyle, UseTreeKey,
};

/// "Optimize imports": removes unused imports, sorts `use` items and the specks of use groups,
/// removes braces around single specks, and sorts `extern crate` items.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsImportOptimizer;

/// The number of lines above which [`ImportOptimizerOptions::large_file_threshold`] defaults to
/// the conservative optimization in the language server.
pub const DEFAULT_LARGE_FILE_THRESHOLD: usize = 5000;

/// How imports are optimized beyond the IntelliJ-Rust behaviour, which the default options keep.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportOptimizerOptions {
    /// The imports the external linter (`cargo check` or Clippy) reported as unused. They are
    /// removed even when the analysis of the engine sees a usage.
    pub external_unused: Vec<ExternalUnusedImport>,
    /// Files with more lines are optimized conservatively: only `external_unused` imports are
    /// removed, without analyzing usages nor reordering anything.
    pub large_file_threshold: Option<usize>,
    /// Lays the imports out like rustfmt does with these options instead of moving all of them
    /// to the top of their module, grouped by origin.
    pub rustfmt: Option<RustfmtImportStyle>,
}

/// An `unused_imports` warning of the external linter: the range of a use speck or use item
/// and the text the range had when the linter ran, which makes stale warnings ignored.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ExternalUnusedImport {
    pub range: TextRange,
    pub text: String,
}

/// The result of optimizing a use speck.
enum Optimized {
    Unchanged,
    /// The speck after the optimization, a node of another tree.
    Changed(SyntaxNode),
    /// The speck is empty and should be removed.
    Removed,
}

/// How the specks of use groups are ordered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SpeckOrder {
    IntelliJ,
    Rustfmt,
    /// Groups are only simplified once specks are removed from them.
    Unchanged,
}

/// The options of the optimization of a file.
struct Strategy<'a> {
    external: ExternalUnused<'a>,
    /// Only the imports reported by the external linter are removed.
    conservative: bool,
    rustfmt: Option<RustfmtImportStyle>,
}

impl Strategy<'_> {
    fn speck_order(&self) -> SpeckOrder {
        match (self.conservative, self.rustfmt) {
            (true, _) => SpeckOrder::Unchanged,
            (false, Some(_)) => SpeckOrder::Rustfmt,
            (false, None) => SpeckOrder::IntelliJ,
        }
    }
}

/// The unused imports reported by the external linter that still match the text of the file.
#[derive(Clone, Copy)]
struct ExternalUnused<'a> {
    imports: &'a [ExternalUnusedImport],
    text: &'a str,
}

impl ExternalUnused<'_> {
    const NONE: ExternalUnused<'static> = ExternalUnused {
        imports: &[],
        text: "",
    };

    fn contains(&self, range: TextRange) -> bool {
        self.imports.iter().any(|import| {
            import.range == range
                && self.text.get(std::ops::Range::<usize>::from(range))
                    == Some(import.text.as_str())
        })
    }

    /// Whether `speck`, a node of the file, or its use item if it is the root speck, is
    /// reported unused.
    fn contains_speck(&self, speck: &SyntaxNode) -> bool {
        if self.imports.is_empty() {
            return false;
        }
        self.contains(speck.text_range())
            || speck
                .parent()
                .filter(|parent| parent.kind() == SyntaxKind::USE_ITEM.raw())
                .is_some_and(|item| self.contains(item.text_range()))
    }
}

/// Macro calls of a scope whose expansion is unknown: the usages of imports inside them are not
/// seen by the path usage analysis.
#[derive(Debug, Default)]
struct OpaqueMacroCalls {
    /// The identifiers of the calls, which may be paths using imports.
    names: FxHashSet<SmolStr>,
    /// A procedural macro is not expanded: its expansion may use any import.
    has_proc_macro: bool,
}

impl OpaqueMacroCalls {
    fn collect(db: &RoverDb, scope: &AnyRsItemsOwner) -> OpaqueMacroCalls {
        let mut opaque = OpaqueMacroCalls::default();
        let root = scope.syntax(db);
        opaque.visit(db, &root, &root);
        opaque
    }

    fn visit(&mut self, db: &RoverDb, root: &SyntaxNode, node: &SyntaxNode) {
        if node != root && node.kind() == SyntaxKind::MOD_ITEM.raw() {
            return;
        }
        if let Some(call) = RsMacroCall::cast(node.clone()) {
            let call = PsiNode::new(call);
            if call.expansion(db).is_none() {
                let is_proc_macro = matches!(
                    call.resolve_to_macro_without_psi(db).map(|it| it.data),
                    Some(RsMacroData::Proc(_))
                );
                self.add(node, is_proc_macro);
            }
            return;
        }
        let has_attributes = node
            .children()
            .any(|child| child.kind() == SyntaxKind::OUTER_ATTR.raw());
        if has_attributes
            && let Some(owner) =
                AnyRsAttrProcMacroOwner::from_psi_node(PsiNode::new(RsNode::from(node.clone())))
            && let Some(ProcMacroAttribute::Attr { attr, .. }) = owner.proc_macro_attribute(db)
            && attr.expansion(db).is_none()
        {
            self.add(node, true);
            return;
        }
        for child in node.children() {
            self.visit(db, root, &child);
        }
    }

    fn add(&mut self, node: &SyntaxNode, is_proc_macro: bool) {
        self.has_proc_macro |= is_proc_macro;
        self.names.extend(
            node.descendants_with_tokens()
                .filter_map(|element| element.into_token())
                .filter(|token| token.kind() == SyntaxKind::IDENTIFIER.raw())
                .map(|token| SmolStr::new(unescape_identifier(token.text()))),
        );
    }

    /// Whether `speck` may be used inside one of the calls.
    fn may_use(&self, db: &RoverDb, speck: &PsiNode<RsUseSpeck>) -> bool {
        if self.has_proc_macro {
            return true;
        }
        if self.names.is_empty() {
            return false;
        }
        if speck.is_star_import(db) {
            return true;
        }
        let Some(name) = speck.item_name(db, true) else {
            return true;
        };
        if self.names.contains(&name) {
            return true;
        }
        let Some(path) = speck.path(db) else {
            return false;
        };
        let targets = path
            .reference(db)
            .map(|reference| reference.multi_resolve(db))
            .unwrap_or_default();
        targets
            .iter()
            .filter_map(|target| target.cast::<PsiNode<RsTraitItem>>())
            .any(|trait_item| {
                trait_item.expanded_members(db).iter().any(|member| {
                    member
                        .name(db)
                        .is_some_and(|name| self.names.contains(&name))
                })
            })
    }
}

/// What decides whether the imports of a scope are used.
#[derive(Default)]
struct ScopeAnalysis {
    /// `None` if usages are not analyzed.
    path_usage: Option<Arc<PathUsageMap>>,
    opaque: OpaqueMacroCalls,
}

impl ScopeAnalysis {
    fn of(db: &RoverDb, scope: &AnyRsItemsOwner, analyze_usages: bool) -> ScopeAnalysis {
        let path_usage = if analyze_usages {
            get_path_usage(db, scope)
        } else {
            None
        };
        let opaque = if path_usage.is_some() {
            OpaqueMacroCalls::collect(db, scope)
        } else {
            OpaqueMacroCalls::default()
        };
        ScopeAnalysis { path_usage, opaque }
    }
}

/// The optimization of the specks of a scope.
#[derive(Clone, Copy)]
struct Optimization<'a> {
    analysis: &'a ScopeAnalysis,
    external: ExternalUnused<'a>,
    specks: SpeckOrder,
}

impl Optimization<'_> {
    /// Whether `speck`, a speck of the file without a group, is unused.
    fn is_unused(&self, db: &RoverDb, speck: &PsiNode<RsUseSpeck>) -> bool {
        if self.external.contains_speck(&speck.syntax(db)) {
            return true;
        }
        self.is_unused_by_analysis(db, speck)
    }

    fn is_unused_by_analysis(&self, db: &RoverDb, speck: &PsiNode<RsUseSpeck>) -> bool {
        let Some(path_usage) = self.analysis.path_usage.as_deref() else {
            return false;
        };
        !speck.is_used(db, path_usage) && !self.analysis.opaque.may_use(db, speck)
    }
}

impl RsImportOptimizer {
    pub fn supports(&self, file: &RsFileBase) -> bool {
        matches!(file, RsFileBase::File(_))
    }

    /// Optimizes the imports of `file`, after committing the pending modifications of `ctx`.
    pub fn process_file(&self, ctx: &mut ActionContext<'_>, file: &RsFile) {
        self.process_file_with_options(ctx, file, &ImportOptimizerOptions::default());
    }

    /// [`RsImportOptimizer::process_file`] with `options`.
    pub fn process_file_with_options(
        &self,
        ctx: &mut ActionContext<'_>,
        file: &RsFile,
        options: &ImportOptimizerOptions,
    ) {
        let Some(file_id) = file.file_id() else {
            return;
        };
        if let Err(error) = ctx.commit() {
            tracing::error!("failed to commit the pending modifications: {error}");
            return;
        }
        if let Some(edit) = RsImportOptimizer::optimize_imports(ctx.db, file_id, options) {
            add_file_edit(ctx, file_id, edit);
        }
    }

    /// The edit optimizing the imports of the file, computed without modifying the database, or
    /// `None` if nothing changes. An optimization that would introduce syntax errors is given
    /// up.
    pub fn optimize_imports(
        db: &RoverDb,
        file_id: FileId,
        options: &ImportOptimizerOptions,
    ) -> Option<TextEdit> {
        let file = RsFile::from_file_id(db, file_id)?;
        let text = db.file_text(file_id)?;
        let strategy = Strategy {
            external: ExternalUnused {
                imports: &options.external_unused,
                text: &text,
            },
            conservative: options
                .large_file_threshold
                .is_some_and(|threshold| text.lines().count() > threshold),
            rustfmt: options.rustfmt,
        };

        let mut editor = SyntaxEditor::new(file.syntax(db));
        RsImportOptimizer::optimize_and_reorder_use_items(db, &mut editor, &file, &strategy);
        remove_unused_imports_in_macro_calls(db, &mut editor, &file, &strategy);
        let edit = editor.finish_text_edit();
        let optimized = edit.apply(&text);

        let reordered = if strategy.conservative || strategy.rustfmt.is_some() {
            None
        } else {
            reorder_extern_crates(&optimized).filter(|reordered| *reordered != optimized)
        };
        let (edit, optimized) = match reordered {
            Some(reordered) => (text_diff(&text, &reordered), reordered),
            None => (edit, optimized),
        };
        if optimized == *text {
            return None;
        }
        let errors = |text: &str| {
            parse_file_with_origin(text, TreeOrigin::synthetic())
                .syntax_errors()
                .len()
        };
        if errors(&optimized) > errors(&text) {
            tracing::warn!("optimizing the imports would break the syntax of the file");
            return None;
        }
        Some(edit)
    }

    fn optimize_and_reorder_use_items(
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        file: &RsFile,
        strategy: &Strategy<'_>,
    ) {
        for_each_scope(db, file, !strategy.conservative, |scope, uses, analysis| {
            let optimization = Optimization {
                analysis: &analysis,
                external: strategy.external,
                specks: strategy.speck_order(),
            };
            match (&scope, strategy.rustfmt) {
                (AnyRsItemsOwner::ReplCodeFragment(_), _) => {}
                _ if strategy.conservative => {
                    Self::optimize_use_items_of_scope(db, editor, &uses, optimization);
                }
                (_, Some(style)) => {
                    Self::reorder_use_items_like_rustfmt(db, editor, &uses, optimization, style);
                }
                (AnyRsItemsOwner::File(_) | AnyRsItemsOwner::ModItem(_), None) => {
                    Self::replace_order_of_use_items(db, editor, &scope, &uses, optimization);
                }
                (AnyRsItemsOwner::Block(_), None) => {
                    Self::optimize_use_items_of_scope(db, editor, &uses, optimization);
                }
            }
        });
    }

    /// Removes the unused imports of the modules of `file` and simplifies their use groups,
    /// without reordering `use` items.
    pub fn optimize_use_items(db: &RoverDb, editor: &mut SyntaxEditor, file: &RsFile) {
        for_each_scope(db, file, true, |scope, uses, analysis| {
            if matches!(
                scope,
                AnyRsItemsOwner::File(_) | AnyRsItemsOwner::ModItem(_)
            ) {
                let optimization = Optimization {
                    analysis: &analysis,
                    external: ExternalUnused::NONE,
                    specks: SpeckOrder::IntelliJ,
                };
                Self::optimize_use_items_of_scope(db, editor, &uses, optimization);
            }
        });
    }

    fn optimize_use_items_of_scope(
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        uses: &[PsiNode<RsUseItem>],
        optimization: Optimization<'_>,
    ) {
        let removed: Vec<SyntaxNode> = uses
            .iter()
            .filter(|use_item| Self::optimize_use_item(db, editor, use_item, optimization))
            .map(|use_item| use_item.syntax(db))
            .collect();
        let runs = Run::group(&removed);
        if optimization.specks == SpeckOrder::IntelliJ {
            delete_runs(editor, &runs, None, false);
        } else {
            delete_runs_keeping_blank_lines(editor, &runs);
        }
    }

    /// Returns `true` if `use_item` is empty and should be removed by the caller.
    fn optimize_use_item(
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        use_item: &PsiNode<RsUseItem>,
        optimization: Optimization<'_>,
    ) -> bool {
        let Some(use_speck) = use_item.use_speck(db) else {
            return false;
        };
        !Self::optimize_use_speck(db, editor, &use_speck, optimization)
    }

    /// Returns `false` if `use_speck` is empty and should be removed. The usages are computed
    /// before any modification.
    fn optimize_use_speck(
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        use_speck: &PsiNode<RsUseSpeck>,
        optimization: Optimization<'_>,
    ) -> bool {
        match Self::optimized_use_speck(db, use_speck, optimization) {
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
        optimization: Optimization<'_>,
    ) -> Optimized {
        let Some(use_group) = use_speck.use_group(db) else {
            return if optimization.is_unused(db, use_speck) {
                Optimized::Removed
            } else {
                Optimized::Unchanged
            };
        };

        let mut removed = Vec::new();
        let mut replaced = Vec::new();
        for speck in use_group.use_speck_list(db) {
            match Self::optimized_use_speck(db, &speck, optimization) {
                Optimized::Unchanged => {}
                Optimized::Changed(optimized) => replaced.push((speck.syntax(db), optimized)),
                Optimized::Removed => removed.push(speck.syntax(db)),
            }
        }

        let original = use_speck.syntax(db);
        let changed = !removed.is_empty() || !replaced.is_empty();
        let mut current = original.clone();
        let mut current_speck = use_speck.clone();
        if changed {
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
        if optimization.specks == SpeckOrder::Unchanged && !changed {
            return Optimized::Unchanged;
        }
        let mut editor = SyntaxEditor::new(current.clone());
        if !Self::remove_curly_braces_if_possible(db, &mut editor, &current_speck)
            && let Some(use_group) = current_speck.use_group(db)
        {
            match optimization.specks {
                SpeckOrder::IntelliJ => Self::sort_use_specks(db, &mut editor, &use_group),
                SpeckOrder::Rustfmt => sort_use_specks_by(db, &mut editor, &use_group, |a, b| {
                    UseTreeKey::parse(&a.text(db)).cmp(&UseTreeKey::parse(&b.text(db)))
                }),
                SpeckOrder::Unchanged => {}
            }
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
        sort_use_specks_by(db, editor, use_group, |a, b| {
            COMPARATOR_FOR_SPECKS_IN_USE_GROUP(db, a, b)
        });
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

    /// The optimized `use_item`, a node of another tree if it changed, or `None` if it is
    /// removed.
    fn optimized_use_item(
        db: &RoverDb,
        use_item: &PsiNode<RsUseItem>,
        optimization: Optimization<'_>,
    ) -> Option<SyntaxNode> {
        let item = use_item.syntax(db);
        let Some(use_speck) = use_item.use_speck(db) else {
            return Some(item);
        };
        match Self::optimized_use_speck(db, &use_speck, optimization) {
            Optimized::Removed => None,
            Optimized::Unchanged => Some(item),
            Optimized::Changed(optimized) => {
                let mut item_editor = SyntaxEditor::new(item.clone());
                item_editor.replace(use_speck.syntax(db), optimized);
                Some(finish_node(item_editor, &item).unwrap_or(item))
            }
        }
    }

    /// Sorts and groups each run of consecutive `use` items in place, like rustfmt does: the
    /// items are never moved across other items or comments.
    fn reorder_use_items_like_rustfmt(
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        uses: &[PsiNode<RsUseItem>],
        optimization: Optimization<'_>,
        style: RustfmtImportStyle,
    ) {
        let nodes: Vec<SyntaxNode> = uses.iter().map(|use_item| use_item.syntax(db)).collect();
        let runs = Run::group(&nodes);
        let mut remaining = uses;
        for run in &runs {
            let (run_uses, rest) = remaining.split_at(run.items.len());
            remaining = rest;

            let mut groups: Vec<Vec<(UseTreeKey, SyntaxNode)>> = vec![Vec::new()];
            for (index, use_item) in run_uses.iter().enumerate() {
                if index > 0 && starts_after_blank_line(&run.items[index]) {
                    groups.push(Vec::new());
                }
                if let Some(item) = Self::optimized_use_item(db, use_item, optimization)
                    && let Some(group) = groups.last_mut()
                {
                    group.push((use_tree_key(&item), item));
                }
            }
            let mut groups = match style.group_imports {
                GroupImports::Preserve => groups,
                GroupImports::One => vec![groups.into_iter().flatten().collect()],
                GroupImports::StdExternalCrate => {
                    let mut by_origin: [Vec<(UseTreeKey, SyntaxNode)>; 3] = Default::default();
                    for (key, item) in groups.into_iter().flatten() {
                        let index = match key.group() {
                            ImportGroup::Std => 0,
                            ImportGroup::External => 1,
                            ImportGroup::Crate => 2,
                        };
                        by_origin[index].push((key, item));
                    }
                    Vec::from(by_origin)
                }
            };
            groups.retain(|group| !group.is_empty());
            if style.reorder_imports {
                for group in &mut groups {
                    group.sort_by(|(a, _), (b, _)| a.cmp(b));
                }
            }
            if groups.is_empty() {
                delete_runs_keeping_blank_lines(editor, std::slice::from_ref(run));
                continue;
            }

            let first = run.items[0].clone();
            let indent = indent_before(&first);
            let factory = RsPsiFactory::new();
            let mut inserted: Vec<SyntaxElement> = Vec::new();
            for (group_index, group) in groups.into_iter().enumerate() {
                if group_index > 0 {
                    inserted.push(factory.create_whitespace(&format!("\n\n{indent}")).into());
                }
                for (item_index, (_, item)) in group.into_iter().enumerate() {
                    if item_index > 0 {
                        inserted.push(factory.create_whitespace(&format!("\n{indent}")).into());
                    }
                    inserted.push(item.into());
                }
            }
            editor.insert_all_before(first, inserted);
            for item in &run.items {
                editor.delete(item.clone());
            }
            for whitespace in &run.inner_whitespace {
                editor.delete(whitespace.clone());
            }
        }
    }

    fn replace_order_of_use_items(
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        scope: &AnyRsItemsOwner,
        uses: &[PsiNode<RsUseItem>],
        optimization: Optimization<'_>,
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
            let optimized_item = match Self::optimized_use_speck(db, &use_speck, optimization) {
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

/// Sorts the `extern crate` items of the file `text` before its first item, or returns `None`
/// if the file has none. The text is parsed again, as the `use` items are optimized first.
fn reorder_extern_crates(text: &str) -> Option<String> {
    let root = parse_file_with_origin(text, TreeOrigin::synthetic()).syntax_node();
    let first = root.children().find(|child| {
        child.error_message().is_none()
            && !matches!(
                child.kind(),
                kind if kind == SyntaxKind::INNER_ATTR.raw()
                    || kind == SyntaxKind::OUTER_ATTR.raw()
                    || kind == SyntaxKind::VIS.raw()
            )
    })?;
    let mut extern_crates: Vec<(Option<SmolStr>, SyntaxNode)> = root
        .children()
        .filter_map(RsExternCrateItem::cast)
        .map(|item| {
            let name = item
                .identifier()
                .or_else(|| item.self_())
                .map(|name| SmolStr::new(unescape_identifier(name.text())));
            (name, item.syntax().clone())
        })
        .collect();
    if extern_crates.is_empty() {
        return None;
    }
    let runs = Run::group(
        &extern_crates
            .iter()
            .map(|(_, node)| node.clone())
            .collect::<Vec<_>>(),
    );
    extern_crates.sort_by(|(a, _), (b, _)| a.cmp(b));

    let mut editor = SyntaxEditor::new(root);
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
    delete_leading_whitespace_of_file(&mut editor, &first);
    delete_runs(&mut editor, &runs, Some(&first), true);
    Some(editor.finish_text_edit().apply(text))
}

/// Sorts the specks of `use_group` with `compare`.
fn sort_use_specks_by(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    use_group: &PsiNode<RsUseGroup>,
    mut compare: impl FnMut(&PsiNode<RsUseSpeck>, &PsiNode<RsUseSpeck>) -> Ordering,
) {
    let specks = use_group.use_speck_list(db);
    let mut sorted = specks.clone();
    sorted.sort_by(|a, b| compare(a, b));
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

/// The key rustfmt sorts the use item `item` by.
fn use_tree_key(item: &SyntaxNode) -> UseTreeKey {
    let speck = item
        .children()
        .find(|child| child.kind() == SyntaxKind::USE_SPECK.raw());
    UseTreeKey::parse(&speck.map(|speck| speck.text()).unwrap_or_default())
}

/// Whether a blank line separates `item` from the previous element.
fn starts_after_blank_line(item: &SyntaxNode) -> bool {
    match item.prev_sibling_or_token() {
        Some(SyntaxElement::Token(whitespace))
            if whitespace.kind() == SyntaxKind::WHITE_SPACE.raw() =>
        {
            whitespace.text().matches('\n').count() >= 2
        }
        _ => false,
    }
}

/// Removes the unused imports written inside the bodies of macro calls, e.g. the ones of
/// `items! { use std::io::Read; }`. Only the imports whose tokens are each placed exactly once
/// in the expansion are removed.
fn remove_unused_imports_in_macro_calls(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    file: &RsFile,
    strategy: &Strategy<'_>,
) {
    let analyze_usages = !strategy.conservative && RsUnusedImportInspection::is_enabled(db);
    if !analyze_usages && strategy.external.imports.is_empty() {
        return;
    }
    let root = file.syntax(db);
    let text = strategy.external.text;
    let mut analyses: FxHashMap<NodeKey, ScopeAnalysis> = FxHashMap::default();
    let mut removed_items: Vec<SyntaxElement> = Vec::new();
    let mut removed_specks: Vec<(SyntaxNode, Vec<Vec<SyntaxElement>>)> = Vec::new();
    for call in file.descendants_of_type::<PsiNode<RsMacroCall>>(db) {
        let has_use = call.syntax(db).descendants_with_tokens().any(|element| {
            element
                .as_token()
                .is_some_and(|token| token.text() == "use")
        });
        if !has_use {
            continue;
        }
        let Some(expansion) = call.expansion(db) else {
            continue;
        };
        if !matches!(
            expansion.kind,
            MacroExpansionKind::Items { .. } | MacroExpansionKind::Stmts { .. }
        ) {
            continue;
        }
        let call = AnyRsPossibleMacroCall::MacroCall(call);
        for element in expansion.elements() {
            let Some(use_item) = element.cast::<PsiNode<RsUseItem>>() else {
                continue;
            };
            if is_reexport_of_legacy_macro_rs_use_item(db, &use_item) {
                continue;
            }
            let Some(use_speck) = use_item.use_speck(db) else {
                continue;
            };
            let Some(scope) = use_item
                .context(db)
                .and_then(AnyRsItemsOwner::from_psi_node)
            else {
                continue;
            };
            let analysis: &ScopeAnalysis = analyses
                .entry(scope.node_key())
                .or_insert_with(|| ScopeAnalysis::of(db, &scope, analyze_usages));
            let source = |node: &SyntaxNode| source_range(db, &root, text, &call, node);
            let is_unused = |speck: &PsiNode<RsUseSpeck>| {
                let node = speck.syntax(db);
                let reported = source(&node).is_some_and(|range| {
                    strategy.external.contains(range)
                        || speck.parent(db).is_some_and(|parent| {
                            parent.kind() == SyntaxKind::USE_ITEM
                                && source(&parent.syntax(db))
                                    .is_some_and(|range| strategy.external.contains(range))
                        })
                });
                reported
                    || Optimization {
                        analysis,
                        external: ExternalUnused::NONE,
                        specks: SpeckOrder::Unchanged,
                    }
                    .is_unused_by_analysis(db, speck)
            };
            let mut unused = Vec::new();
            if maximal_unused_specks(db, &use_speck, &is_unused, &mut unused) {
                if let Some(range) = source(&use_item.syntax(db))
                    && let Some((_, elements)) = elements_in_range(&root, range)
                {
                    removed_items.extend(elements);
                }
                continue;
            }
            for speck in unused {
                let Some(range) = source(&speck.syntax(db)) else {
                    continue;
                };
                let Some((list, elements)) = elements_in_range(&root, range) else {
                    continue;
                };
                match removed_specks.iter_mut().find(|(other, _)| *other == list) {
                    Some((_, entries)) => entries.push(elements),
                    None => removed_specks.push((list, vec![elements])),
                }
            }
        }
    }
    delete_elements_with_whitespace(editor, &removed_items);
    for (list, entries) in removed_specks {
        remove_list_entries(editor, list.children_with_tokens().collect(), &entries);
    }
}

/// Collects the specks of the tree of `speck` that are unused, a speck whose group is entirely
/// unused rather than its specks. Returns `true` if `speck` itself is unused, without
/// collecting it.
fn maximal_unused_specks(
    db: &RoverDb,
    speck: &PsiNode<RsUseSpeck>,
    is_unused: &dyn Fn(&PsiNode<RsUseSpeck>) -> bool,
    unused: &mut Vec<PsiNode<RsUseSpeck>>,
) -> bool {
    let Some(group) = speck.use_group(db) else {
        return is_unused(speck);
    };
    let specks = group.use_speck_list(db);
    let mut nested = Vec::new();
    let mut all_unused = !specks.is_empty();
    for child in specks {
        if maximal_unused_specks(db, &child, is_unused, &mut nested) {
            nested.push(child);
        } else {
            all_unused = false;
        }
    }
    if !all_unused {
        unused.extend(nested);
    }
    all_unused
}

/// The range of the body of `call` that `node` of its expansion is expanded from, if it maps to
/// a single range with the same text, each of its tokens placed only once into the expansion.
fn source_range(
    db: &RoverDb,
    root: &SyntaxNode,
    text: &str,
    call: &AnyRsPossibleMacroCall,
    node: &SyntaxNode,
) -> Option<TextRange> {
    let range = call.map_range_from_expansion_to_call_body_strict(db, node.text_range())?;
    if !root.text_range().contains_range(range)
        || text.get(std::ops::Range::<usize>::from(range)) != Some(node.text().as_str())
    {
        return None;
    }
    let mut token = root.token_at_offset(range.start()).right_biased();
    while let Some(current) = token.filter(|token| range.contains_range(token.text_range())) {
        let is_trivia = is_whitespace_or_comment(&current.clone().into());
        let placed_once = current
            .find_expansion_elements(db, &AttrCache::NoCache)
            .is_some_and(|elements| elements.len() == 1);
        if !is_trivia && !placed_once {
            return None;
        }
        token = current.next_token();
    }
    Some(range)
}

/// The node whose children cover exactly `range` and these children.
fn elements_in_range(
    root: &SyntaxNode,
    range: TextRange,
) -> Option<(SyntaxNode, Vec<SyntaxElement>)> {
    let mut covering = root.covering_element(range);
    if covering.text_range() == range {
        while let Some(parent) = covering
            .parent()
            .filter(|parent| parent.text_range() == range)
        {
            covering = parent.into();
        }
        let parent = covering.parent()?;
        return Some((parent, vec![covering]));
    }
    let node = covering.into_node()?;
    let elements: Vec<SyntaxElement> = node
        .children_with_tokens()
        .filter(|child| range.contains_range(child.text_range()))
        .collect();
    let start = elements.first()?.text_range().start();
    let end = elements.last()?.text_range().end();
    (TextRange::new(start, end) == range).then_some((node, elements))
}

/// Deletes `elements`, consecutive siblings, with the whitespace that follows them, or the one
/// that precedes them before the end of their parent.
fn delete_elements_with_whitespace(editor: &mut SyntaxEditor, elements: &[SyntaxElement]) {
    let mut deleted: FxHashSet<SyntaxElement> = FxHashSet::default();
    for element in elements {
        if deleted.insert(element.clone()) {
            editor.delete(element.clone());
        }
    }
    for element in elements {
        let is_last = element
            .next_sibling_or_token()
            .is_none_or(|next| !deleted.contains(&next));
        if !is_last {
            continue;
        }
        let after = element.next_sibling_or_token().filter(is_whitespace);
        let ends_parent = after
            .as_ref()
            .map_or_else(
                || element.next_sibling_or_token(),
                |after| after.next_sibling_or_token(),
            )
            .is_none_or(|next| is_closing_delimiter(&next));
        let whitespace = match after {
            Some(after) if !ends_parent => Some(after),
            _ => {
                let first = iter::successors(Some(element.clone()), |element| {
                    element
                        .prev_sibling_or_token()
                        .filter(|previous| deleted.contains(previous))
                })
                .last();
                first
                    .and_then(|first| first.prev_sibling_or_token())
                    .filter(is_whitespace)
            }
        };
        if let Some(whitespace) = whitespace
            && deleted.insert(whitespace.clone())
        {
            editor.delete(whitespace);
        }
    }
}

/// Calls `callback` for every module and block of `file` with its `use` items (except
/// re-exports of legacy macros) and, if `analyze_usages`, their usages.
fn for_each_scope(
    db: &RoverDb,
    file: &RsFile,
    analyze_usages: bool,
    mut callback: impl FnMut(AnyRsItemsOwner, Vec<PsiNode<RsUseItem>>, ScopeAnalysis),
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
        let analysis = ScopeAnalysis::of(db, &scope, analyze_usages);
        callback(scope, uses, analysis);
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

/// Adds `edit` to the transaction of `ctx`. Returns `false` if it changes nothing.
fn add_file_edit(ctx: &mut ActionContext<'_>, file_id: FileId, edit: TextEdit) -> bool {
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
    let entries: Vec<Vec<SyntaxElement>> = removed
        .iter()
        .map(|speck| vec![SyntaxElement::from(speck.clone())])
        .collect();
    remove_list_entries(editor, group.children_with_tokens().collect(), &entries);
}

/// Removes `entries` of the comma-separated list `elements`, each entry being consecutive
/// elements, with the comma that separates it from the entries that stay.
fn remove_list_entries(
    editor: &mut SyntaxEditor,
    mut elements: Vec<SyntaxElement>,
    entries: &[Vec<SyntaxElement>],
) {
    for entry in entries {
        let (Some(first), Some(last)) = (entry.first(), entry.last()) else {
            continue;
        };
        let (Some(start), Some(end)) = (
            elements.iter().position(|element| element == first),
            elements.iter().position(|element| element == last),
        ) else {
            continue;
        };
        if end < start {
            continue;
        }
        let is_separator = |element: &SyntaxElement| {
            !is_whitespace_or_comment(element) && element.kind() == SyntaxKind::COMMA.raw()
        };
        let following = elements[end + 1..]
            .iter()
            .position(|element| !is_whitespace_or_comment(element))
            .map(|index| end + 1 + index)
            .filter(|&index| is_separator(&elements[index]));
        let preceding = elements[..start]
            .iter()
            .rposition(|element| !is_whitespace_or_comment(element))
            .filter(|&index| is_separator(&elements[index]));
        let before = start
            .checked_sub(1)
            .filter(|&index| is_whitespace(&elements[index]));

        let mut to_remove: Vec<usize> = (start..=end).collect();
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

/// Like [`delete_runs`] without an anchor, but of the whitespace around a run the one with the
/// most line breaks is kept, so that the blank lines separating groups of items survive.
fn delete_runs_keeping_blank_lines(editor: &mut SyntaxEditor, runs: &[Run]) {
    let line_breaks = |whitespace: &Option<SyntaxElement>| {
        whitespace
            .as_ref()
            .and_then(|whitespace| {
                whitespace
                    .as_token()
                    .map(|token| token.text().matches('\n').count())
            })
            .unwrap_or(0)
    };
    for run in runs {
        if run.ends_before_rbrace() {
            delete_runs(editor, std::slice::from_ref(run), None, false);
            continue;
        }
        for item in &run.items {
            editor.delete(item.clone());
        }
        for whitespace in &run.inner_whitespace {
            editor.delete(whitespace.clone());
        }
        let deleted = if line_breaks(&run.after) > line_breaks(&run.before) {
            run.before.as_ref().or(run.after.as_ref())
        } else {
            run.after.as_ref()
        };
        if let Some(whitespace) = deleted {
            editor.delete(whitespace.clone());
        }
    }
}

/// Deletes the whitespace before `element` if it starts the file: the formatter run on the
/// inserted items leaves no whitespace at the start of a file.
fn delete_leading_whitespace_of_file(editor: &mut SyntaxEditor, element: &SyntaxNode) {
    if element
        .parent()
        .is_some_and(|parent| parent.parent().is_none())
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

fn is_closing_delimiter(element: &SyntaxElement) -> bool {
    [SyntaxKind::RBRACE, SyntaxKind::RPAREN, SyntaxKind::RBRACK]
        .iter()
        .any(|kind| element.kind() == kind.raw())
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
