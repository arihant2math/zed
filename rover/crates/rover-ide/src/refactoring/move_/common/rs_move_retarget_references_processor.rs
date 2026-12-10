//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/move/common/RsMoveRetargetReferencesProcessor.kt

use indexmap::{IndexMap, IndexSet};
use rover_base::ids::FileId;
use rover_core::psi::element::{AnyRsElement, AnyRsMod, PsiElement, PsiNode, RsElement};
use rover_core::psi::ext::{
    AnyRsItemsOwner, AnyRsQualifiedNamedElement, RsElementExt, RsPathExt, RsReferenceElement,
    RsReferenceElementBase, RsUseGroupExt,
};
use rover_core::psi::rs_code_fragment_factory::RsCodeFragmentFactory;
use rover_core::psi::rs_file::RsFile;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_db::edit::{PsiTransaction, PsiTransactionError};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsPatIdent, RsPath, RsUseGroup, RsUseItem, RsUseSpeck};
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::syntax_editor::SyntaxEditor;
use rustc_hash::{FxBuildHasher, FxHashSet};

use super::{RsMoveReferenceInfo, RsMoveUtil, import_scope};
use crate::refactoring::RsImportOptimizer;
use crate::utils::import::insert_use_items;

struct PendingImports {
    scope: AnyRsItemsOwner,
    use_items: Vec<PsiNode<RsUseItem>>,
}

/// Replaces the old paths of references with their new paths, adding imports where needed.
pub struct RsMoveRetargetReferencesProcessor<'db> {
    pub db: &'db RoverDb,
    source_mod: AnyRsMod,
    target_mod: AnyRsMod,
    psi_factory: RsPsiFactory,
    code_fragment_factory: RsCodeFragmentFactory<'db>,
    files_to_optimize_imports: IndexSet<RsFile, FxBuildHasher>,
    /// The imports added by the pending edits, as the edits don't see each other.
    pending_imports: FxHashSet<(SyntaxNode, String, Option<String>)>,
    /// The `use` items to insert by scope, inserted together since the insertions don't see
    /// each other.
    pending_use_items: IndexMap<SyntaxNode, PendingImports, FxBuildHasher>,
}

impl<'db> RsMoveRetargetReferencesProcessor<'db> {
    pub fn new(
        db: &'db RoverDb,
        source_mod: AnyRsMod,
        target_mod: AnyRsMod,
    ) -> RsMoveRetargetReferencesProcessor<'db> {
        let files_to_optimize_imports = [&source_mod, &target_mod]
            .into_iter()
            .filter_map(|mod_| mod_.containing_file(db)?.as_file().cloned())
            .collect();
        RsMoveRetargetReferencesProcessor {
            db,
            source_mod,
            target_mod,
            psi_factory: RsPsiFactory::new(),
            code_fragment_factory: RsCodeFragmentFactory::new(db),
            files_to_optimize_imports,
            pending_imports: FxHashSet::default(),
            pending_use_items: IndexMap::default(),
        }
    }

    pub fn retarget_references(
        &mut self,
        references_all: &[RsMoveReferenceInfo],
        transaction: &mut PsiTransaction,
    ) -> Result<(), PsiTransactionError> {
        let db = self.db;
        let (references_directly, references_other): (Vec<_>, Vec<_>) =
            references_all.iter().partition(|reference| {
                reference.is_inside_use_directive(db) || reference.force_replace_directly
            });

        self.pending_imports.clear();
        self.pending_use_items.clear();
        let mut editors: IndexMap<FileId, SyntaxEditor, FxBuildHasher> = IndexMap::default();
        for reference in references_directly {
            let Some(editor) = editor_for(db, &mut editors, reference) else {
                continue;
            };
            self.retarget_reference_directly(editor, reference);
        }
        for reference in references_other {
            let path_old = &reference.path_old;
            if RsMoveUtil::resolves_to_and_accessible(db, path_old, &reference.target) {
                continue;
            }
            let Some(editor) = editor_for(db, &mut editors, reference) else {
                continue;
            };
            let success = !RsMoveUtil::is_absolute(db, path_old)
                && self.try_retarget_reference_keep_existing_style(editor, reference);
            if !success {
                self.retarget_reference_directly(editor, reference);
            }
        }
        for (scope, imports) in std::mem::take(&mut self.pending_use_items) {
            let Some(file_id) = scope.file_id() else {
                continue;
            };
            let editor = editors
                .entry(file_id)
                .or_insert_with(|| SyntaxEditor::new(scope.clone()));
            insert_use_items(
                db,
                editor,
                &imports.scope,
                &self.psi_factory,
                imports.use_items,
            );
        }
        for (_, editor) in editors {
            transaction.add_syntax_edit(editor)?;
        }
        Ok(())
    }

    fn retarget_reference_directly(
        &mut self,
        editor: &mut SyntaxEditor,
        reference: &RsMoveReferenceInfo,
    ) {
        let Some(path_new) = reference.path_new() else {
            return;
        };
        self.replace_path_old(editor, reference, path_new);
    }

    /// Keeps the style of the old path: `foo` stays `foo` and gets an import of `foo`,
    /// `mod1::foo` becomes `mod2::foo` and gets an import of `mod2`, and so on.
    fn try_retarget_reference_keep_existing_style(
        &mut self,
        editor: &mut SyntaxEditor,
        reference: &RsMoveReferenceInfo,
    ) -> bool {
        let Some(path_new) = reference.path_new() else {
            return false;
        };

        let path_old_number_segments = RsMoveUtil::text_normalized(self.db, &reference.path_old)
            .split("::")
            .count();
        let path_new_text = RsMoveUtil::text_normalized(self.db, path_new);
        let path_new_segments: Vec<&str> = path_new_text.split("::").collect();

        let path_new_short_number_segments =
            self.adjust_path_new_number_segments(reference, path_old_number_segments);
        self.do_retarget_reference_keep_existing_style(
            editor,
            reference,
            &path_new_segments,
            path_new_short_number_segments,
        )
    }

    fn do_retarget_reference_keep_existing_style(
        &mut self,
        editor: &mut SyntaxEditor,
        reference: &RsMoveReferenceInfo,
        path_new_segments: &[&str],
        path_new_short_number_segments: usize,
    ) -> bool {
        let db = self.db;
        let mut short_number_segments = path_new_short_number_segments;
        loop {
            if short_number_segments >= path_new_segments.len() {
                return false;
            }
            let split = path_new_segments.len() - short_number_segments;
            let path_new_short_text = path_new_segments[split..].join("::");
            let use_path = path_new_segments[..=split].join("::");

            let path_old = &reference.path_old;
            let alias =
                if path_old.syntax_node(db).coloncolon().is_none() && short_number_segments == 1 {
                    RsReferenceElementBase::reference_name(path_old, db)
                        .filter(|name| name.as_str() != path_new_short_text)
                } else {
                    None
                };

            let Some(containing_mod) = reference.path_old_original.containing_mod(db) else {
                return false;
            };
            let context = AnyRsElement::from(containing_mod);
            let path_new_short_name = alias.as_deref().unwrap_or(path_new_short_text.as_str());
            let Some(path_new_short) = RsMoveUtil::to_rs_path_rs_code_fragment_factory(
                path_new_short_name,
                &self.code_fragment_factory,
                &context,
            ) else {
                return false;
            };
            let resolved = path_new_short
                .base_path(db)
                .reference(db)
                .and_then(|reference| reference.resolve(db));
            let containing_mod_has_same_name_in_scope = resolved.is_some_and(|resolved| {
                RsMoveUtil::to_rs_path_rs_code_fragment_factory(
                    &use_path,
                    &self.code_fragment_factory,
                    &context,
                )
                .and_then(|path| path.reference(db)?.resolve(db))
                .is_some_and(|element_to_import| resolved != element_to_import)
            });
            if containing_mod_has_same_name_in_scope {
                short_number_segments += 1;
                continue;
            }
            self.add_import(&reference.path_old_original, &use_path, alias.as_deref());
            self.replace_path_old(editor, reference, &path_new_short);
            return true;
        }
    }

    /// Structs, enums and other items are imported themselves, functions through their
    /// containing module (the idiomatic `use` paths).
    fn adjust_path_new_number_segments(
        &self,
        reference: &RsMoveReferenceInfo,
        number_segments: usize,
    ) -> usize {
        let db = self.db;
        let path_old_original = &reference.path_old_original;
        let target = &reference.target;
        let target_is_function = matches!(target, AnyRsQualifiedNamedElement::Function(_));

        // it is unclear how to replace relative reference starting with `super::` to keep its
        // style so lets always add full import for such references
        if RsMoveUtil::starts_with_super(db, &reference.path_old) {
            return if target_is_function { 2 } else { 1 };
        }

        if number_segments != 1 || !target_is_function {
            return number_segments;
        }
        let containing_mod = path_old_original.containing_mod(db);
        let target_containing_mod = RsMoveUtil::containing_mod_strict(db, target);
        let is_reference_between_elements_in_source_mod =
            // from item in source mod to moved item
            (containing_mod.as_ref() == Some(&self.source_mod)
                && target_containing_mod.as_ref() == Some(&self.target_mod))
            // from moved item to item in source mod
            || (containing_mod.as_ref() == Some(&self.target_mod)
                && target_containing_mod.as_ref() == Some(&self.source_mod));
        if is_reference_between_elements_in_source_mod {
            2
        } else {
            number_segments
        }
    }

    fn replace_path_old(
        &mut self,
        editor: &mut SyntaxEditor,
        reference: &RsMoveReferenceInfo,
        path_new: &PsiNode<RsPath>,
    ) {
        let db = self.db;
        let path_old = &reference.path_old;
        let path_old_original = &reference.path_old_original;

        let Some(path_old_original) = path_old_original.cast::<PsiNode<RsPath>>() else {
            match path_old_original.cast::<PsiNode<RsPatIdent>>() {
                Some(pat_ident) => self.replace_path_old_in_pat_ident(editor, &pat_ident, path_new),
                None => tracing::error!(
                    "unexpected pathOldOriginal: '{}'",
                    path_old_original.text(db)
                ),
            }
            return;
        };

        if self.try_replace_path_old_in_use_group(editor, &path_old_original, path_new) {
            return;
        }

        let path_old_text = RsMoveUtil::text_normalized(db, path_old);
        let path_new_text = RsMoveUtil::text_normalized(db, path_new);
        if path_old_text == path_new_text {
            return;
        }
        if path_old.node_key() != path_old_original.node_key() {
            if !RsMoveUtil::text_normalized(db, &path_old_original).starts_with(&path_old_text) {
                tracing::error!(
                    "Expected '{}' to start with '{}'",
                    path_old_original.text(db),
                    path_old.text(db)
                );
            } else if self.replace_path_old_with_type_arguments(
                editor,
                &path_old_original,
                &path_new_text,
            ) {
                return;
            }
        }

        // when moving `fn foo() { use crate::mod2::bar; ... }` to `mod2`, we can just delete
        // this import
        if let Some(use_item) = path_old
            .parent(db)
            .filter(|parent| parent.kind() == SyntaxKind::USE_SPECK)
            .and_then(|use_speck| use_speck.parent(db))
            .filter(|parent| parent.kind() == SyntaxKind::USE_ITEM)
            && !path_new.has_colon_colon(db)
        {
            delete_with_whitespace(editor, use_item.syntax(db));
            return;
        }
        editor.replace(path_old_original.syntax(db), path_new.syntax(db));
    }

    fn replace_path_old_in_pat_ident(
        &self,
        editor: &mut SyntaxEditor,
        path_old_original: &PsiNode<RsPatIdent>,
        path_new: &PsiNode<RsPath>,
    ) {
        let db = self.db;
        if path_new.syntax_node(db).coloncolon().is_some() {
            tracing::error!(
                "Expected paths in patIdent to be one-segment, got: '{}'",
                path_new.text(db)
            );
            return;
        }
        let Some(reference_name) = RsReferenceElementBase::reference_name(path_new, db) else {
            tracing::error!("Generated paths can't be incomplete");
            return;
        };
        let Some(identifier) = path_old_original
            .syntax_node(db)
            .pat_binding()
            .and_then(|pat_binding| pat_binding.identifier())
        else {
            tracing::error!(
                "Expected '{}' to have an identifier",
                path_old_original.text(db)
            );
            return;
        };
        let pat_binding_new = self.psi_factory.create_identifier(&reference_name);
        editor.replace(identifier, pat_binding_new);
    }

    /// Replaces the `mod1::func` part of `mod1::func::<T>` with `path_new_text`, keeping the
    /// elements of the type arguments, which can contain paths that are replaced later.
    fn replace_path_old_with_type_arguments(
        &self,
        editor: &mut SyntaxEditor,
        path_old_original: &PsiNode<RsPath>,
        path_new_text: &str,
    ) -> bool {
        let db = self.db;
        // `mod1::func::<T>`
        //  ^~~~~~~~~^ pathOld - replace by pathNewText
        //  ^~~~~~~~~~~~~~^ pathOldOriginal
        let path_old_original_node = path_old_original.syntax_node(db);
        if path_old_original_node.type_argument_list().is_none() {
            tracing::error!(
                "Expected '{}' to have type arguments",
                path_old_original.text(db)
            );
            return false;
        }
        let Some(path_new) =
            RsMoveUtil::to_rs_path_rs_psi_factory(path_new_text, &self.psi_factory)
        else {
            return false;
        };

        let path_old_elements: Vec<SyntaxElement> = path_old_original_node
            .path()
            .map(|path| SyntaxElement::from(path.syntax().clone()))
            .into_iter()
            .chain(path_old_original_node.coloncolon().map(SyntaxElement::from))
            .chain(
                RsReferenceElementBase::reference_name_element(path_old_original, db)
                    .map(SyntaxElement::from),
            )
            .collect();
        let path_new_node = path_new.syntax_node(db);
        let path_new_elements: Vec<SyntaxElement> = path_new_node
            .path()
            .map(|path| SyntaxElement::from(path.syntax().clone()))
            .into_iter()
            .chain(path_new_node.coloncolon().map(SyntaxElement::from))
            .chain(
                RsReferenceElementBase::reference_name_element(&path_new, db)
                    .map(SyntaxElement::from),
            )
            .collect();

        let mut path_old_elements = path_old_elements.into_iter();
        let Some(first) = path_old_elements.next() else {
            return false;
        };
        editor.replace_with_many(first, path_new_elements);
        for element in path_old_elements {
            editor.delete(element);
        }
        true
    }

    /// Moving `foo1` and `foo2` from `mod1` to `mod2` replaces `use mod1::{foo1, foo2};` with
    /// `use mod2::{foo1, foo2};`. Complex use groups (`use mod1::{foo1, foo2::{inner1, inner2}};`)
    /// currently get two imports.
    fn try_replace_path_old_in_use_group(
        &mut self,
        editor: &mut SyntaxEditor,
        path_old: &PsiNode<RsPath>,
        path_new: &PsiNode<RsPath>,
    ) -> bool {
        let db = self.db;
        let Some(use_speck) = path_old.ancestor_strict::<PsiNode<RsUseSpeck>>(db) else {
            return false;
        };
        let Some(use_group) = use_speck
            .parent(db)
            .and_then(|parent| parent.cast::<RsUseGroup>())
        else {
            return false;
        };
        let Some(use_item) = use_group.ancestor_strict::<PsiNode<RsUseItem>>(db) else {
            return false;
        };

        // Before:
        //   `use prefix::{mod1::foo::inner::{inner1, inner2}, other1, other2};`
        //                ^~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~^ useGroup
        //                 ^~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~^ useSpeck
        //                 ^~~~~~~~^ pathOld
        // After:
        //   `use prefix::{other1, other2};`
        //   `use prefix::mod2::foo::inner::{inner1, inner2};`
        let use_speck_text = use_speck.text(db);
        let path_old_range = path_old.text_range() - use_speck.text_range().start();
        let use_speck_text = format!(
            "{}{}{}",
            &use_speck_text[..usize::from(path_old_range.start())],
            path_new.text(db),
            &use_speck_text[usize::from(path_old_range.end())..],
        );
        use_speck.delete_with_surrounding_comma(db, editor);
        if use_speck_text.contains("::") {
            self.insert_use_item_and_copy_attributes(&use_speck_text, &use_item);
        }

        // consider pathOld == `foo1` in `use mod1::{foo1, foo2};`
        // we just removed `foo1` from old use group and added new import:
        // `use mod1::{foo2}; use mod2::foo1;`
        // we can't optimize use speck right now,
        // because otherwise `use mod1::{foo2};` becomes `use mod1::foo2;`
        // which destroys `foo2` reference
        if let Some(file) = use_group
            .parent_use_speck(db)
            .containing_file(db)
            .and_then(|file| file.as_file().cloned())
        {
            self.files_to_optimize_imports.insert(file);
        }
        true
    }

    fn insert_use_item_and_copy_attributes(
        &mut self,
        use_speck_text: &str,
        existing_use_item: &PsiNode<RsUseItem>,
    ) {
        let db = self.db;
        let Some(containing_mod) = existing_use_item.containing_mod(db) else {
            return;
        };
        let use_speck = self.psi_factory.create_use_speck(use_speck_text);
        let Some(use_item) = copy_use_item_with_use_speck(db, existing_use_item, &use_speck) else {
            tracing::error!(
                "cannot copy '{}' with use speck '{use_speck_text}'",
                existing_use_item.text(db)
            );
            return;
        };
        self.add_pending_use_item(AnyRsItemsOwner::from(containing_mod.clone()), use_item);

        if let Some(file) = containing_mod
            .containing_file(db)
            .and_then(|file| file.as_file().cloned())
        {
            self.files_to_optimize_imports.insert(file);
        }
    }

    fn add_pending_use_item(&mut self, scope: AnyRsItemsOwner, use_item: PsiNode<RsUseItem>) {
        self.pending_use_items
            .entry(scope.syntax(self.db))
            .or_insert_with(|| PendingImports {
                scope,
                use_items: Vec::new(),
            })
            .use_items
            .push(use_item);
    }

    fn add_import(&mut self, context: &AnyRsElement, use_path: &str, alias: Option<&str>) {
        let db = self.db;
        if !use_path.contains("::") {
            return;
        }
        let Some(scope) = import_scope(db, context) else {
            return;
        };
        let key = (
            scope.syntax(db),
            use_path.to_owned(),
            alias.map(str::to_owned),
        );
        if !self.pending_imports.insert(key) {
            return;
        }
        let use_item = PsiNode::new(self.psi_factory.create_use_item(use_path, "", alias));
        self.add_pending_use_item(scope, use_item);
        if let Some(file) = context
            .containing_file(self.db)
            .and_then(|file| file.as_file().cloned())
        {
            self.files_to_optimize_imports.insert(file);
        }
    }

    pub fn optimize_imports(
        &self,
        transaction: &mut PsiTransaction,
    ) -> Result<(), PsiTransactionError> {
        let db = self.db;
        if transaction.has_pending_edits() {
            transaction.commit_to_db(db)?;
        }
        let mut visited = FxHashSet::default();
        for file in &self.files_to_optimize_imports {
            let Some(file_id) = file.file_id() else {
                continue;
            };
            if !visited.insert(file_id) {
                continue;
            }
            let Some(file) = RsFile::from_file_id(db, file_id) else {
                continue;
            };
            let mut editor = SyntaxEditor::new(file.psi_node().syntax(db));
            RsImportOptimizer::optimize_use_items(db, &mut editor, &file);
            transaction.add_syntax_edit(editor)?;
        }
        Ok(())
    }
}

/// The editor of the file containing `reference`, `None` if the reference is not inside a file.
fn editor_for<'a>(
    db: &RoverDb,
    editors: &'a mut IndexMap<FileId, SyntaxEditor, FxBuildHasher>,
    reference: &RsMoveReferenceInfo,
) -> Option<&'a mut SyntaxEditor> {
    let syntax = reference.path_old_original.syntax(db);
    let Some(file_id) = syntax.file_id() else {
        tracing::error!(
            "Path '{}' is not inside a file",
            reference.path_old_original.text(db)
        );
        return None;
    };
    Some(
        editors
            .entry(file_id)
            .or_insert_with(|| SyntaxEditor::new(syntax)),
    )
}

/// Deletes `node` together with the whitespace before or after it, so that no empty line is
/// left in its place.
fn delete_with_whitespace(editor: &mut SyntaxEditor, node: SyntaxNode) {
    let whitespace = |element: Option<SyntaxElement>| {
        element.filter(|it| it.kind() == SyntaxKind::WHITE_SPACE.raw())
    };
    let newlines = |element: &SyntaxElement| element.text().matches('\n').count();
    let element = SyntaxElement::from(node);
    let prev = whitespace(element.prev_sibling_or_token());
    let next = whitespace(element.next_sibling_or_token());
    match (prev, next) {
        (Some(prev), Some(next)) if newlines(&prev) > newlines(&next) => {
            editor.delete_all(element..=next);
        }
        (Some(prev), _) => editor.delete_all(prev..=element),
        (None, Some(next)) => editor.delete_all(element..=next),
        (None, None) => editor.delete(element),
    }
}

/// A detached copy of `use_item` with its use speck replaced by `use_speck`.
fn copy_use_item_with_use_speck(
    db: &RoverDb,
    use_item: &PsiNode<RsUseItem>,
    use_speck: &RsUseSpeck,
) -> Option<PsiNode<RsUseItem>> {
    let copy = SyntaxNode::new_detached(use_item.syntax(db).green().clone());
    let use_speck_old = RsUseItem::cast(copy.clone())?.use_speck()?;
    let mut editor = SyntaxEditor::new(copy);
    editor.replace(use_speck_old.syntax().clone(), use_speck.syntax().clone());
    let edit = editor.finish().ok()?;
    Some(PsiNode::new(RsUseItem::cast(edit.new_root)?))
}
