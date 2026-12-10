//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/inlineTypeAlias/RsInlineTypeAliasProcessor.kt

use std::{iter, mem};

use rover_base::bundle::RsBundle;
use rover_base::ids::{FileId, TreeId};
use rover_base::text::{TextRange, TextSize};
use rover_core::import::rs_import_helper::RsImportHelper;
use rover_core::macros::rs_expanded_element::RsExpandedElementPsiElementExt;
use rover_core::presentation::rs_psi_renderer::RsPsiRendererRsTypeReferenceExt;
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsElement};
use rover_core::psi::ext::{
    AnyRsGenericDeclaration, RsElementExt, RsNamedElement, RsReferenceElement,
    RsReferenceElementBase,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::ref_::RsReference;
use rover_core::types::extensions::{ExtensionsRsElementExt, ExtensionsRsTypeReferenceExt};
use rover_core::types::infer::fold::FoldExt;
use rover_core::types::substitution::Substitution;
use rover_core::types::ty::TyTypeParameter;
use rover_db::RoverDb;
use rover_db::edit::PsiTransactionError;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsPath, RsTypeAlias, RsTypeReference, RsUseSpeck};
use rover_syntax::parser::rust_parser_util::PathParsingMode;
use rover_syntax::red::SyntaxNode;
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::TextEdit;
use rustc_hash::FxHashSet;

use crate::fixes::add_remaining_arms_fix::add_reformat_edit;
use crate::fixes::remove_import_fix::delete_use_speck;
use crate::framework::action::ActionContext;
use crate::framework::refactoring::RefactoringContext;
use crate::utils::import::import_candidates;

/// See also `SubstituteTypeAliasIntention`.
pub struct RsInlineTypeAliasProcessor {
    type_alias: PsiNode<RsTypeAlias>,
    reference: Option<Box<dyn RsReference>>,
    inline_this_only: bool,
}

struct PathUsage {
    path: PsiNode<RsPath>,
    substitution: Substitution,
}

struct PartitionedUsages {
    path_usages: Vec<PathUsage>,
    use_specks: Vec<PsiNode<RsUseSpeck>>,
    has_other_usages: bool,
}

impl RsInlineTypeAliasProcessor {
    pub fn new(
        type_alias: PsiNode<RsTypeAlias>,
        reference: Option<Box<dyn RsReference>>,
        inline_this_only: bool,
    ) -> RsInlineTypeAliasProcessor {
        RsInlineTypeAliasProcessor {
            type_alias,
            reference,
            inline_this_only,
        }
    }

    pub fn type_alias(&self) -> &PsiNode<RsTypeAlias> {
        &self.type_alias
    }

    pub fn inline_this_only(&self) -> bool {
        self.inline_this_only
    }

    /// The elements referring to the type alias: the single reference the refactoring was
    /// invoked on if inlining only this, all the references otherwise.
    pub fn find_usages(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        match &self.reference {
            Some(reference) if self.inline_this_only => vec![reference.element()],
            _ => self
                .type_alias
                .search_references(db, None)
                .into_iter()
                .map(|reference| reference.element())
                .collect(),
        }
    }

    pub fn perform_refactoring(&self, ctx: &mut RefactoringContext<'_>, usages: &[AnyRsElement]) {
        let db = ctx.db;
        let PartitionedUsages {
            path_usages,
            use_specks,
            has_other_usages,
        } = self.partition_usages(db, usages);

        let Some(type_reference) = self.type_alias.type_reference(db) else {
            return;
        };
        let mut editors = Vec::new();
        let mut inlined = Vec::new();
        for usage in &path_usages {
            let editor = editor_of(&mut editors, db, &usage.path);
            if fill_path_with_actual_type(
                db,
                editor,
                &usage.path,
                &type_reference,
                &usage.substitution,
            )
            .is_some()
            {
                inlined.push(usage.path.clone());
            }
        }
        for (_, editor) in editors {
            if let Err(error) = ctx.transaction.add_syntax_edit(editor) {
                tracing::error!("cannot inline the type alias: {error}");
            }
        }

        let mut action_ctx = ActionContext::new(db);
        action_ctx.transaction = mem::take(&mut ctx.transaction);
        for use_speck in &use_specks {
            delete_use_speck(&mut action_ctx, use_speck);
        }
        ctx.transaction = action_ctx.transaction;

        self.add_needed_imports(ctx, &inlined);

        if !self.inline_this_only && !has_other_usages && inlined.len() == path_usages.len() {
            let mut editor = SyntaxEditor::new(self.type_alias.syntax(db));
            self.type_alias
                .delete_with_previous_whitespace(db, &mut editor);
            if let Err(error) = ctx.transaction.add_syntax_edit(editor) {
                tracing::error!("cannot delete the type alias: {error}");
            }
        }

        let files = iter::once(self.type_alias.syntax(db))
            .chain(path_usages.iter().map(|usage| usage.path.syntax(db)))
            .chain(use_specks.iter().map(|use_speck| use_speck.syntax(db)))
            .filter_map(|node| node.root().file_id());
        if let Err(error) = reformat_junctions(ctx, files) {
            tracing::error!("cannot reformat the inlined type alias: {error}");
        }
    }

    /// Finds the usages of the type alias and performs the refactoring without a preview.
    pub fn run(&self, ctx: &mut RefactoringContext<'_>) {
        let usages = self.find_usages(ctx.db);
        self.perform_refactoring(ctx, &usages);
    }

    fn partition_usages(&self, db: &RoverDb, usages: &[AnyRsElement]) -> PartitionedUsages {
        let mut path_usages = Vec::new();
        let mut use_specks = Vec::new();
        for usage in usages {
            let Some(path) = usage.cast::<PsiNode<RsPath>>() else {
                continue;
            };
            if path.is_expanded_from_macro(db) {
                continue;
            }
            if let Some(use_speck) = path.ancestor_or_self::<PsiNode<RsUseSpeck>>(db) {
                use_specks.push(use_speck);
            } else {
                let Some(resolved) =
                    RsReferenceElement::reference(&path, db).and_then(|it| it.advanced_resolve(db))
                else {
                    continue;
                };
                debug_assert_eq!(resolved.element.node_key(), self.type_alias.node_key());
                let substitution =
                    try_get_type_alias_substitution_using_parent(db, &path, &self.type_alias)
                        .unwrap_or(resolved.subst);
                path_usages.push(PathUsage { path, substitution });
            }
        }
        let has_other_usages = path_usages.len() + use_specks.len() != usages.len();
        PartitionedUsages {
            path_usages,
            use_specks,
            has_other_usages,
        }
    }

    /// Imports the items referenced by the type of the alias into the modules of `inlined`,
    /// the paths replaced by the type.
    fn add_needed_imports(&self, ctx: &mut RefactoringContext<'_>, inlined: &[PsiNode<RsPath>]) {
        let db = ctx.db;
        let Some(type_reference) = self
            .type_alias
            .type_reference(db)
            .and_then(|it| AnyRsElement::from_psi_node(it.upcast()))
        else {
            return;
        };
        let mut handled_mods = FxHashSet::default();
        handled_mods.extend(self.type_alias.containing_mod(db));
        let mut editors = Vec::new();
        for context in inlined {
            let Some(mod_) = context.containing_mod(db) else {
                continue;
            };
            if !handled_mods.insert(mod_) {
                continue;
            }
            let mut candidates = Vec::new();
            RsImportHelper::import_type_references_from_element(
                db,
                context,
                &type_reference,
                &mut |candidate| candidates.push(candidate.clone()),
            );
            let editor = editor_of(&mut editors, db, context);
            import_candidates(db, editor, &candidates, context);
        }
        for (_, editor) in editors {
            if let Err(error) = ctx.transaction.add_syntax_edit(editor) {
                tracing::error!("cannot import the items of the type alias: {error}");
            }
        }
    }

    pub fn get_command_name(&self, db: &RoverDb) -> String {
        RsBundle::message(
            "command.name.inline.type.alias",
            &[&self.type_alias.name(db).unwrap_or_default().as_str()],
        )
    }

    pub fn get_refactoring_id(&self) -> &'static str {
        "refactoring.inline.type.alias"
    }
}

/// ```text
/// type Foo<T> = Vec<T>;
/// fn main() {
///     let v = Foo::new();
///             ~~~ has substitution `T => T`
///             ~~~~~~~~ has substitution `Self => Vec<i32>`
///     v.push(1);
/// }
/// ```
pub fn try_get_type_alias_substitution_using_parent(
    db: &RoverDb,
    path: &PsiNode<RsPath>,
    type_alias: &PsiNode<RsTypeAlias>,
) -> Option<Substitution> {
    let parent_path = path.parent(db)?.cast::<RsPath>()?;
    if parent_path.parent(db)?.kind() != SyntaxKind::PATH_EXPR {
        return None;
    }
    let resolved_method = RsReferenceElement::reference(&parent_path, db)?.advanced_resolve(db)?;
    let self_ty = resolved_method
        .subst
        .get_ty_type_parameter(&TyTypeParameter::self_())?
        .clone();
    let lookup = path.impl_lookup(db);
    let inference = lookup.ctx();
    let declaration = AnyRsGenericDeclaration::from_psi_node(type_alias.upcast())?;
    let subst = inference.instantiate_bounds_rs_generic_declaration(
        &lookup,
        &declaration,
        Some(self_ty.clone()),
        &Substitution::empty(),
    );
    let type_reference = type_alias.type_reference(db)?;
    let ty = type_reference.norm_type(db).substitute(&subst);
    // A mismatch only leaves the type variables unresolved.
    let _ = inference.combine_types(&ty, &self_ty);
    Some(subst.map_type_values(|_, value| inference.resolve_type_vars_if_possible(value)))
}

/// Records in `editor` the replacement of `path` by `type_reference` with `substitution`
/// applied. Returns the node replacing the path, or the parent of the path if it is replaced
/// as a whole.
///
/// ```text
/// type Foo<T> = Vec<T>;
///               ~~~~~~ type
/// fn main() {
///     let _: Foo<i32>;
///            ~~~~~~~~ path
/// }                   subst = "T => i32"
/// ```
pub fn fill_path_with_actual_type(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    path: &PsiNode<RsPath>,
    type_reference: &PsiNode<RsTypeReference>,
    substitution: &Substitution,
) -> Option<SyntaxNode> {
    // TODO: Render qualified paths if needed (see `test qualify path`)
    let type_text = type_reference.get_stub_only_text(db, substitution, true, false);
    fill_path_with_actual_type_text(db, editor, path, &type_text)
}

fn fill_path_with_actual_type_text(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    path: &PsiNode<RsPath>,
    type_text: &str,
) -> Option<SyntaxNode> {
    let factory = RsPsiFactory::new();
    let type_reference = factory.try_create_type(type_text)?;
    let type_as_path = match &type_reference {
        RsTypeReference::PathType(path_type) => path_type.path(),
        _ => None,
    };

    let parent = path.parent(db)?;
    let replacement = if RsTypeReference::can_cast(parent.raw_kind()) {
        let replacement = type_reference.syntax().clone();
        editor.replace(parent.syntax(db), replacement.clone());
        replacement
    } else if let Some(type_as_path) = type_as_path {
        if path
            .ancestor_strict::<PsiNode<RsTypeReference>>(db)
            .is_none()
        {
            // Consider `type Foo = HashSet<i32>;`
            // Replace `Foo::new()` to `HashSet::<i32>::new()`
            if let Some(type_arguments) = type_as_path.type_argument_list() {
                editor.prepend_child(type_arguments.syntax(), factory.create_colon_colon());
            }
        }
        let replacement = type_as_path.syntax().clone();
        editor.replace(path.syntax(db), replacement.clone());
        replacement
    } else if let Some(parent) = parent.cast::<RsPath>() {
        // Consider `type Foo = [i32];`
        // Replace `Foo::is_empty(x)` to `<[i32]>::is_empty(x)`
        let parent_name = RsReferenceElementBase::reference_name(&parent, db)?;
        let parent_type_arguments = parent
            .syntax_node(db)
            .type_argument_list()
            .map(|it| it.syntax().text())
            .unwrap_or_default();
        let parent_new_text = format!("<{type_text}>::{parent_name}{parent_type_arguments}");
        let parent_new = factory.try_create_path(&parent_new_text, PathParsingMode::Type)?;
        let replacement = parent_new.syntax().clone();
        editor.replace(parent.syntax(db), replacement.clone());
        replacement
    } else {
        return None;
    };
    Some(replacement)
}

/// Commits the pending edits of `files` and reformats the places they changed, IntelliJ's
/// postponed reformatting of the modified PSI.
fn reformat_junctions(
    ctx: &mut RefactoringContext<'_>,
    files: impl IntoIterator<Item = FileId>,
) -> Result<(), PsiTransactionError> {
    let mut junctions: Vec<(FileId, Vec<TextRange>)> = Vec::new();
    for file_id in files {
        if junctions.iter().any(|(it, _)| *it == file_id) {
            continue;
        }
        if let Some(edit) = ctx.transaction.pending_text_edit(file_id) {
            junctions.push((file_id, changed_ranges(edit)));
        }
    }
    if junctions.is_empty() {
        return Ok(());
    }
    ctx.commit()?;
    for (file_id, ranges) in &junctions {
        add_reformat_edit(ctx.db, &mut ctx.transaction, *file_id, ranges)?;
    }
    Ok(())
}

/// The ranges of the text after `edit` that it inserted, empty where it only deleted text.
fn changed_ranges(edit: &TextEdit) -> Vec<TextRange> {
    let mut shift = 0i64;
    let mut ranges = Vec::new();
    for indel in edit.iter() {
        let inserted = TextSize::of(&indel.insert);
        let start = i64::from(u32::from(indel.delete.start())) + shift;
        if let Ok(start) = u32::try_from(start) {
            ranges.push(TextRange::at(TextSize::new(start), inserted));
        }
        shift += i64::from(u32::from(inserted)) - i64::from(u32::from(indel.delete.len()));
    }
    ranges
}

fn editor_of<'a>(
    editors: &'a mut Vec<(TreeId, SyntaxEditor)>,
    db: &RoverDb,
    element: &impl PsiElement,
) -> &'a mut SyntaxEditor {
    let tree_id = element.tree_id();
    let index = match editors.iter().position(|(id, _)| *id == tree_id) {
        Some(index) => index,
        None => {
            editors.push((tree_id, SyntaxEditor::new(element.syntax(db))));
            editors.len() - 1
        }
    };
    &mut editors[index].1
}
