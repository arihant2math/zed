//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/import/AutoImportFix.kt

use std::sync::atomic::{AtomicBool, Ordering};

use parking_lot::RwLock;
use rover_base::bundle::RsBundle;
use rover_base::ids::TreeId;
use rover_base::openapiext::Testmark;
use rover_base::settings::RsCodeInsightSettings;
use rover_base::text::{TextRange, TextSize};
use rover_core::import::{
    ImportCandidate, ImportCandidatesCollector, ImportContext, Type as ImportContextType,
};
use rover_core::macros::rs_expanded_element::RsExpandedElementPsiElementExt;
use rover_core::psi::element::{AnyRsElement, PsiElement, PsiNode};
use rover_core::psi::ext::{
    PathResolveStatus, RsNameIdentifierOwner, RsPathExt, RsReferenceElement, RsReferenceElementBase,
};
use rover_core::resolve::impl_lookup::TraitImplSource;
use rover_core::resolve::ref_::RsReference;
use rover_core::types::extensions::ExtensionsPsiElementExt;
use rover_core::types::infer::{ResolvedPathKind, RsInferenceData};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsAssocTypeBinding, RsMethodCall, RsPatBinding, RsPath, RsPathExpr, RsTraitItem, RsUseSpeck,
};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::{ActionContext, LocalQuickFix};
use crate::inspections::import::ui::show_items_to_import_chooser;
use crate::intentions::util::macros::intention_in_macro_util::IntentionInMacroUtil;
use crate::utils::import::ImportUtilsImportCandidateExt;

/// Hit when the path of a `use` item is not imported.
pub static PATH_IN_USE_ITEM: Testmark = Testmark::new("PathInUseItem");

/// Imports an item the element refers to, choosing one of the candidates if there are several.
pub struct AutoImportFix {
    element: AnyRsElement,
    context: Context,
    is_consumed: AtomicBool,
}

impl AutoImportFix {
    pub fn new(element: AnyRsElement, context: Context) -> AutoImportFix {
        AutoImportFix {
            element,
            context,
            is_consumed: AtomicBool::new(false),
        }
    }

    pub fn element(&self) -> &AnyRsElement {
        &self.element
    }

    pub fn context(&self) -> &Context {
        &self.context
    }

    /// The name of the fix, IntelliJ-Rust's `AutoImportFix.NAME`.
    pub fn intention_name() -> String {
        RsBundle::message("intention.name.import", &[])
    }

    pub fn is_available(&self) -> bool {
        !self.is_consumed.load(Ordering::Relaxed)
    }

    /// Imports the only candidate of the context, or the one the user chooses of several, into
    /// the module of `element`.
    pub fn invoke(&self, ctx: &mut ActionContext<'_>, element: &AnyRsElement) {
        let candidates = &self.context.candidates;
        if let [candidate] = candidates.as_slice() {
            import_candidate(ctx, candidate, element);
        } else {
            self.choose_item_and_import(ctx, candidates, element);
        }
        self.is_consumed.store(true, Ordering::Relaxed);
    }

    /// Applies the fixes of several problems at once: every fix with a single candidate that is
    /// not in a macro expansion imports it.
    pub fn apply_fix_batch(ctx: &mut ActionContext<'_>, fixes: &[&AutoImportFix]) {
        let db = ctx.db;
        let mut editors: Vec<(TreeId, SyntaxEditor)> = Vec::new();
        for fix in fixes {
            let [candidate] = fix.context.candidates.as_slice() else {
                continue;
            };
            let context = &fix.element;
            // Quick fixes don't work inside macros for now anyway
            if context.is_expanded_from_macro(db) {
                continue;
            }
            let root = context.syntax(db).root();
            let tree_id = context.tree_id();
            let index = match editors.iter().position(|(id, _)| *id == tree_id) {
                Some(index) => index,
                None => {
                    editors.push((tree_id, SyntaxEditor::new(root)));
                    editors.len() - 1
                }
            };
            candidate.import(db, &mut editors[index].1, context);
        }
        for (_, editor) in editors {
            if let Err(error) = ctx.add_syntax_edit(editor) {
                tracing::error!("cannot import items: {error}");
            }
        }
        if let Err(error) = ctx.commit() {
            tracing::error!("cannot import items: {error}");
        }
    }

    fn choose_item_and_import(
        &self,
        ctx: &mut ActionContext<'_>,
        items: &[ImportCandidate],
        context: &AnyRsElement,
    ) {
        let Some(selected) = show_items_to_import_chooser(ctx.db, items) else {
            return;
        };
        import_candidate(ctx, &selected, context);
    }

    /// The hint offering to import the item, `None` if the import popup is disabled in the
    /// settings or the element is expanded from a macro.
    pub fn show_hint(&self, db: &RoverDb) -> Option<AutoImportHint> {
        if !show_import_popup(db) {
            return None;
        }
        // TODO support the hint action in macros
        if self.element.is_expanded_from_macro(db) {
            return None;
        }
        let candidates = &self.context.candidates;
        let hint = candidates.first()?.info.use_path();
        let message = if candidates.len() > 1 {
            format!("{hint}? (multiple choices...)")
        } else {
            format!("{hint}?")
        };
        let range = self.element.text_range();
        Some(AutoImportHint {
            message,
            range: TextRange::new(text_offset(db, &self.element), range.end()),
        })
    }

    pub fn find_applicable_context_rs_path(
        db: &RoverDb,
        path: &PsiNode<RsPath>,
        type_: ImportContextType,
    ) -> Option<Context> {
        RsReferenceElement::reference(path, db)?;

        // `impl Future<Output=i32>`
        //              ~~~~~~ path
        if let Some(binding) = path
            .parent(db)
            .and_then(|parent| parent.cast::<RsAssocTypeBinding>())
        {
            let binding = binding.syntax_node(db);
            if binding.eq().is_some()
                && binding
                    .path()
                    .is_some_and(|it| it.syntax().node_key() == path.node_key())
            {
                return None;
            }
        }

        let base_path = path.base_path(db);
        if base_path.resolve_status(db) != PathResolveStatus::Unresolved
            && type_ != ImportContextType::Other
        {
            return None;
        }

        if path.ancestor_strict::<PsiNode<RsUseSpeck>>(db).is_some() {
            // Don't try to import path in use item
            PATH_IN_USE_ITEM.hit();
            return None;
        }

        let reference_name = RsReferenceElementBase::reference_name(&base_path, db)?;
        let import_context = ImportContext::from_rs_path(db, path, type_)?;
        let candidates =
            ImportCandidatesCollector::get_import_candidates(db, &import_context, &reference_name);

        Some(Context {
            type_: Type::GeneralPath,
            candidates,
        })
    }

    pub fn find_applicable_context_rs_pat_binding(
        db: &RoverDb,
        pat: &PsiNode<RsPatBinding>,
    ) -> Option<Context> {
        let import_context =
            ImportContext::from_rs_element(db, pat, ImportContextType::AutoImport, None)?;
        let reference_name = RsReferenceElementBase::reference_name(pat, db)?;
        let candidates =
            ImportCandidatesCollector::get_import_candidates(db, &import_context, &reference_name);
        if candidates.is_empty() {
            return None;
        }
        Some(Context {
            type_: Type::GeneralPath,
            candidates,
        })
    }

    pub fn find_applicable_context_rs_method_call(
        db: &RoverDb,
        method_call: &PsiNode<RsMethodCall>,
    ) -> Option<Context> {
        let results = method_call
            .inference(db)
            .map(|it| it.get_resolved_method(method_call))
            .unwrap_or_default();
        if results.is_empty() {
            return Some(Context {
                type_: Type::Method,
                candidates: Vec::new(),
            });
        }
        let candidates =
            ImportCandidatesCollector::get_import_candidates_rs_element(db, method_call, &results)?;
        Some(Context {
            type_: Type::Method,
            candidates,
        })
    }

    /// Import traits for type-related UFCS method calls and assoc items.
    pub fn find_applicable_context_for_assoc_item_path(
        db: &RoverDb,
        path: &PsiNode<RsPath>,
    ) -> Option<Context> {
        let parent = path.parent(db)?.cast::<RsPathExpr>()?;

        // `std::default::Default::default()`
        let qualifier_element = path
            .qualifier(db)
            .and_then(|qualifier| RsReferenceElement::reference(&qualifier, db))
            .and_then(|reference| reference.resolve(db));
        if qualifier_element.is_some_and(|it| it.cast::<PsiNode<RsTraitItem>>().is_some()) {
            return None;
        }

        // `<Foo as bar::Baz>::qux()`
        let type_qual = path.syntax_node(db).type_qual();
        if type_qual.is_some_and(|it| it.trait_ref().is_some()) {
            return None;
        }

        let resolved = path.inference(db)?.get_resolved_path(&parent);
        let sources = resolved
            .iter()
            .map(|it| match &it.kind {
                ResolvedPathKind::AssocItem { source, .. } => Some(source.clone()),
                ResolvedPathKind::Item { .. } => None,
            })
            .collect::<Option<Vec<TraitImplSource>>>()?;
        let candidates =
            ImportCandidatesCollector::get_trait_import_candidates(db, path, &sources)?;
        Some(Context {
            type_: Type::AssocItemPath,
            candidates,
        })
    }
}

fn import_candidate(
    ctx: &mut ActionContext<'_>,
    candidate: &ImportCandidate,
    context: &AnyRsElement,
) {
    let db = ctx.db;
    let mut syntax_editor = SyntaxEditor::new(context.syntax(db).root());
    candidate.import(db, &mut syntax_editor, context);
    if let Err(error) = ctx
        .add_syntax_edit(syntax_editor)
        .and_then(|()| ctx.commit())
    {
        tracing::error!("cannot import {}: {error}", candidate.info.use_path());
        return;
    }
    if let Some(editor) = ctx.editor() {
        IntentionInMacroUtil::finish_action_in_macro_expansion_copy_editor(db, editor);
    }
}

fn show_import_popup(db: &RoverDb) -> bool {
    match db.try_service::<RwLock<RsCodeInsightSettings>>() {
        Some(settings) => settings.read().show_import_popup,
        None => RsCodeInsightSettings::default().show_import_popup,
    }
}

fn text_offset(db: &RoverDb, element: &AnyRsElement) -> TextSize {
    match element.cast::<PsiNode<RsPatBinding>>() {
        Some(binding) => RsNameIdentifierOwner::text_offset(&binding, db),
        None => element.text_range().start(),
    }
}

impl LocalQuickFix for AutoImportFix {
    fn family_name(&self) -> String {
        AutoImportFix::intention_name()
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        let element = self.element.clone();
        self.invoke(ctx, &element);
    }

    fn starts_in_write_action(&self) -> bool {
        false
    }

    fn supports_macros(&self) -> bool {
        true
    }
}

/// The question offering to import an item, shown at the element that refers to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoImportHint {
    pub message: String,
    /// The range of the element to import the item for.
    pub range: TextRange,
}

#[derive(Debug, Clone)]
pub struct Context {
    pub type_: Type,
    pub candidates: Vec<ImportCandidate>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Type {
    GeneralPath,
    AssocItemPath,
    Method,
}
