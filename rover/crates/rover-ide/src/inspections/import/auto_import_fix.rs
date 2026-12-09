//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/import/AutoImportFix.kt

use std::sync::atomic::{AtomicBool, Ordering};

use rover_base::bundle::RsBundle;
use rover_base::openapiext::Testmark;
use rover_base::text::TextRange;
use rover_core::import::{ImportCandidate, Type as ImportContextType};
use rover_core::psi::element::{AnyRsElement, PsiNode};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsMethodCall, RsPatBinding, RsPath};

use crate::framework::{ActionContext, LocalQuickFix};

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
        todo!()
    }

    /// Applies the fixes of several problems at once: every fix with a single candidate that is
    /// not in a macro expansion imports it.
    pub fn apply_fix_batch(ctx: &mut ActionContext<'_>, fixes: &[&AutoImportFix]) {
        todo!()
    }

    fn choose_item_and_import(
        &self,
        ctx: &mut ActionContext<'_>,
        items: &[ImportCandidate],
        context: &AnyRsElement,
    ) {
        todo!()
    }

    /// The hint offering to import the item, `None` if the import popup is disabled in the
    /// settings or the element is expanded from a macro.
    pub fn show_hint(&self, db: &RoverDb) -> Option<AutoImportHint> {
        todo!()
    }

    pub fn find_applicable_context_rs_path(
        db: &RoverDb,
        path: &PsiNode<RsPath>,
        type_: ImportContextType,
    ) -> Option<Context> {
        todo!()
    }

    pub fn find_applicable_context_rs_pat_binding(
        db: &RoverDb,
        pat: &PsiNode<RsPatBinding>,
    ) -> Option<Context> {
        todo!()
    }

    pub fn find_applicable_context_rs_method_call(
        db: &RoverDb,
        method_call: &PsiNode<RsMethodCall>,
    ) -> Option<Context> {
        todo!()
    }

    /// Import traits for type-related UFCS method calls and assoc items.
    pub fn find_applicable_context_for_assoc_item_path(
        db: &RoverDb,
        path: &PsiNode<RsPath>,
    ) -> Option<Context> {
        todo!()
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
