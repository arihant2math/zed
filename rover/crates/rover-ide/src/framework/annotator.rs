//! Annotators and local inspections with the holders collecting their results, replacing
//! IntelliJ's `Annotator`, `AnnotationHolder`, `LocalInspectionTool`, `ProblemsHolder` and
//! `ProblemDescriptor`, together with IntelliJ-Rust's `RsAnnotationHolder` and `RsProblemsHolder`
//! wrappers that map elements expanded from macros back to the macro calls.

use std::fmt;
use std::hash::{Hash, Hasher};
use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;

use rover_base::cancel::{Cancelled, check_canceled_current};
use rover_base::colors::RsColor;
use rover_base::ids::{FileId, TreeId};
use rover_base::openapiext::is_unit_test_mode;
use rover_base::text::{TextRange, TextSize};
use rover_base::user_data::UserDataMap;
use rover_core::injected::{InjectedFile, injected_files};
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::utils::rs_diagnostic::{FixDescriptor, IdeFix, RsDiagnostic, Severity};
use rover_db::{CacheKey, CacheNs, Deps, Relocate, RoverDb, TreeRelocation};
use rover_syntax::ptr::{NodeKey, SyntaxNodePtr};
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};
use rustc_hash::FxHasher;
use serde::{Deserialize, Serialize};
use smol_str::SmolStr;

use crate::annotator::RsMacroExpansionHighlightingPassFactory;
use crate::framework::action::{ActionContext, LocalQuickFix};

/// The severity of an annotation, IntelliJ's `HighlightSeverity`, ordered from the weakest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum HighlightSeverity {
    Information,
    /// Highlighting without a message, e.g. semantic coloring.
    TextAttributes,
    WeakWarning,
    Warning,
    Error,
}

/// The severity and the highlight type of an annotation reporting a diagnostic of `severity`.
pub(crate) fn diagnostic_highlight(
    severity: Severity,
) -> (HighlightSeverity, ProblemHighlightType) {
    let highlight_severity = match severity {
        Severity::Info => HighlightSeverity::Information,
        Severity::Warn => HighlightSeverity::Warning,
        Severity::Error | Severity::UnknownSymbol => HighlightSeverity::Error,
    };
    (highlight_severity, problem_highlight_type(severity))
}

/// The highlight type of a problem reporting a diagnostic of `severity`.
pub(crate) fn problem_highlight_type(severity: Severity) -> ProblemHighlightType {
    match severity {
        Severity::Info => ProblemHighlightType::Information,
        Severity::Warn => ProblemHighlightType::Warning,
        Severity::Error => ProblemHighlightType::GenericError,
        Severity::UnknownSymbol => ProblemHighlightType::LikeUnknownSymbol,
    }
}

/// The key of `token` in its tree.
pub(crate) fn token_key(token: &SyntaxToken) -> NodeKey {
    NodeKey::new(
        token.tree_id(),
        SyntaxNodePtr {
            raw_kind: token.kind(),
            range: token.text_range(),
        },
    )
}

/// A quick fix shared by several annotations, or by a diagnostic carrying it as an [`IdeFix`]
/// and the annotation the diagnostic is reported with.
#[derive(Clone)]
pub(crate) struct SharedFix(pub(crate) Arc<dyn LocalQuickFix>);

impl SharedFix {
    /// `fix` carried through an [`RsDiagnostic`].
    pub(crate) fn descriptor(fix: Arc<dyn LocalQuickFix>) -> FixDescriptor {
        FixDescriptor::Ide(IdeFix(Arc::new(SharedFix(fix))))
    }
}

impl LocalQuickFix for SharedFix {
    fn name(&self) -> String {
        self.0.name()
    }

    fn family_name(&self) -> String {
        self.0.family_name()
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        self.0.apply(ctx)
    }

    fn starts_in_write_action(&self) -> bool {
        self.0.starts_in_write_action()
    }

    fn available_in_batch_mode(&self) -> bool {
        self.0.available_in_batch_mode()
    }

    fn supports_macros(&self) -> bool {
        self.0.supports_macros()
    }
}

/// `fix` carried through an [`RsDiagnostic`] as a [`SharedFix`].
pub(crate) fn ide_fix(fix: impl LocalQuickFix + 'static) -> FixDescriptor {
    SharedFix::descriptor(Arc::new(fix))
}

/// Adds `diagnostic` to `holder` with the [`SharedFix`]es it carries, followed by `extra_fixes`,
/// IntelliJ-Rust's `RsDiagnostic.addToHolder(AnnotationHolder)`.
pub(crate) fn add_to_holder(
    db: &RoverDb,
    holder: &mut AnnotationHolder,
    diagnostic: &RsDiagnostic,
    extra_fixes: Vec<Box<dyn LocalQuickFix>>,
) {
    let prepared = diagnostic.prepare(db);
    let (severity, highlight_type) = diagnostic_highlight(prepared.severity);
    let mut builder = holder
        .new_annotation(severity, prepared.message())
        .tooltip(prepared.full_description())
        .range(diagnostic.text_range())
        .highlight_type(highlight_type);
    if let Some(text_attributes) = prepared.text_attributes {
        builder = builder.text_attributes(text_attributes);
    }
    for quick_fix in &prepared.fixes {
        if let FixDescriptor::Ide(IdeFix(fix)) = &quick_fix.fix
            && let Some(fix) = fix.downcast_ref::<SharedFix>()
        {
            builder = builder.with_fix(Box::new(fix.clone()));
        }
    }
    for fix in extra_fixes {
        builder = builder.with_fix(fix);
    }
    builder.create();
}

/// How a problem is highlighted, IntelliJ's `ProblemHighlightType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProblemHighlightType {
    /// Highlighted according to the severity of the inspection.
    GenericErrorOrWarning,
    LikeUnknownSymbol,
    LikeDeprecated,
    LikeMarkedForRemoval,
    LikeUnusedSymbol,
    Error,
    Warning,
    GenericError,
    WeakWarning,
    /// Not highlighted; only offered as a fix at the caret. Reported in the editor only.
    Information,
    PossibleProblem,
}

impl ProblemHighlightType {
    /// The severity of a problem of this type reported by an inspection of `default` severity.
    pub fn severity(self, default: HighlightSeverity) -> HighlightSeverity {
        match self {
            ProblemHighlightType::Error | ProblemHighlightType::GenericError => {
                HighlightSeverity::Error
            }
            ProblemHighlightType::Warning => HighlightSeverity::Warning,
            ProblemHighlightType::WeakWarning => HighlightSeverity::WeakWarning,
            ProblemHighlightType::Information => HighlightSeverity::Information,
            ProblemHighlightType::GenericErrorOrWarning
            | ProblemHighlightType::LikeUnknownSymbol
            | ProblemHighlightType::LikeDeprecated
            | ProblemHighlightType::LikeMarkedForRemoval
            | ProblemHighlightType::LikeUnusedSymbol
            | ProblemHighlightType::PossibleProblem => default,
        }
    }
}

/// A highlighted range of a file with an optional message and fixes.
pub struct Annotation {
    pub range: TextRange,
    pub severity: HighlightSeverity,
    /// `None` for silent annotations, which only highlight.
    pub message: Option<String>,
    pub tooltip: Option<String>,
    pub highlight_kind: Option<ProblemHighlightType>,
    pub text_attributes: Option<RsColor>,
    pub error_code: Option<SmolStr>,
    pub after_end_of_line: bool,
    pub needs_update_on_typing: bool,
    pub fixes: Vec<Box<dyn LocalQuickFix>>,
}

impl Annotation {
    pub fn new(
        range: TextRange,
        severity: HighlightSeverity,
        message: Option<String>,
    ) -> Annotation {
        Annotation {
            range,
            severity,
            message,
            tooltip: None,
            highlight_kind: None,
            text_attributes: None,
            error_code: None,
            after_end_of_line: false,
            needs_update_on_typing: false,
            fixes: Vec::new(),
        }
    }

    /// The tooltip of the annotation, its message unless set explicitly.
    pub fn tooltip(&self) -> Option<&str> {
        self.tooltip.as_deref().or(self.message.as_deref())
    }
}

impl fmt::Debug for Annotation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Annotation")
            .field("range", &self.range)
            .field("severity", &self.severity)
            .field("message", &self.message)
            .field("highlight_kind", &self.highlight_kind)
            .field("text_attributes", &self.text_attributes)
            .field("error_code", &self.error_code)
            .field("fixes", &self.fixes)
            .finish()
    }
}

/// Maps elements of macro expansions back to the code they are expanded from.
pub trait MacroExpansionMapper: Send + Sync {
    /// Whether the element is present in the code after macro expansion and `cfg` evaluation,
    /// IntelliJ-Rust's `existsAfterExpansion`.
    fn exists_after_expansion(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> bool;

    /// The element of the macro call `element` (an element of a macro expansion) is expanded
    /// from, together with the range in it corresponding to `range_in_element`, IntelliJ-Rust's
    /// `findCorrespondingElementAndRangeExpandedFrom`.
    fn map_to_macro_call(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsNode>,
        range_in_element: TextRange,
    ) -> Option<(PsiNode<RsNode>, TextRange)>;

    /// The path of the macro call that directly expanded to `element`, IntelliJ-Rust's
    /// `findMacroCallExpandedFromNonRecursive()?.path`.
    fn macro_call_path(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> Option<PsiNode<RsNode>>;
}

/// The context of one annotation or inspection run over a file, IntelliJ's `AnnotationSession`.
pub struct AnnotationSession {
    pub file_id: FileId,
    /// The annotated tree: the tree of the file, or of a code fragment in the context of the
    /// file.
    pub tree_id: TreeId,
    pub is_on_the_fly: bool,
    pub user_data: UserDataMap,
    pub expansion_mapper: Option<Arc<dyn MacroExpansionMapper>>,
}

impl AnnotationSession {
    pub fn new(file_id: FileId) -> AnnotationSession {
        AnnotationSession {
            file_id,
            tree_id: TreeId::from_file(file_id),
            is_on_the_fly: true,
            user_data: UserDataMap::new(),
            expansion_mapper: None,
        }
    }

    pub fn batch_mode(mut self) -> AnnotationSession {
        self.is_on_the_fly = false;
        self
    }

    pub fn with_expansion_mapper(
        mut self,
        mapper: Arc<dyn MacroExpansionMapper>,
    ) -> AnnotationSession {
        self.expansion_mapper = Some(mapper);
        self
    }

    fn exists_after_expansion(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
        self.expansion_mapper
            .as_ref()
            .is_none_or(|mapper| mapper.exists_after_expansion(db, element))
    }

    /// Whether `element` belongs to the annotated tree rather than to a macro expansion.
    pub fn is_in_annotated_tree(&self, element: &impl PsiElement) -> bool {
        element.tree_id() == self.tree_id
    }

    /// The range of the file corresponding to `range_in_element` of `element`, mapping elements
    /// of macro expansions to the macro calls; `None` if the range has no counterpart in the file.
    fn map_range(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsNode>,
        range_in_element: TextRange,
    ) -> Option<TextRange> {
        let element_start = element.text_range().start();
        if self.is_in_annotated_tree(element) {
            return Some(range_in_element + element_start);
        }
        let (source, range) =
            self.expansion_mapper
                .as_ref()?
                .map_to_macro_call(db, element, range_in_element)?;
        self.is_in_annotated_tree(&source)
            .then(|| range + source.text_range().start())
    }
}

/// Collects the annotations of a file, IntelliJ's `AnnotationHolder`.
pub struct AnnotationHolder {
    session: AnnotationSession,
    current_element: Option<TextRange>,
    annotations: Vec<Annotation>,
}

impl AnnotationHolder {
    pub fn new(session: AnnotationSession) -> AnnotationHolder {
        AnnotationHolder {
            session,
            current_element: None,
            annotations: Vec::new(),
        }
    }

    pub fn session(&self) -> &AnnotationSession {
        &self.session
    }

    pub fn is_batch_mode(&self) -> bool {
        !self.session.is_on_the_fly
    }

    /// Sets the element being annotated, the default range of new annotations.
    pub fn set_current_element(&mut self, range: TextRange) {
        self.current_element = Some(range);
    }

    pub fn new_annotation(
        &mut self,
        severity: HighlightSeverity,
        message: impl Into<String>,
    ) -> AnnotationBuilder<'_> {
        self.builder(severity, Some(message.into()))
    }

    /// An annotation without a message that only highlights its range.
    pub fn new_silent_annotation(&mut self, severity: HighlightSeverity) -> AnnotationBuilder<'_> {
        self.builder(severity, None)
    }

    fn builder(
        &mut self,
        severity: HighlightSeverity,
        message: Option<String>,
    ) -> AnnotationBuilder<'_> {
        let range = self.current_element.unwrap_or_default();
        AnnotationBuilder {
            annotation: Annotation::new(range, severity, message),
            ranged_fixes: Vec::new(),
            holder: self,
        }
    }

    pub fn annotations(&self) -> &[Annotation] {
        &self.annotations
    }

    /// The annotations, without the ones covered by errors like the highlighters IntelliJ adds
    /// to the editor for the results of a highlighting pass, and without fixes that an annotation
    /// covering the same text already offers.
    pub fn into_annotations(self) -> Vec<Annotation> {
        finish_annotations(self.annotations)
    }
}

/// The annotations one annotator made in a file, without the ones covered by errors and without
/// duplicate fixes, see [`AnnotationHolder::into_annotations`].
pub fn finish_annotations(annotations: Vec<Annotation>) -> Vec<Annotation> {
    let mut annotations = remove_warnings_covered_by_errors(annotations);
    remove_duplicate_fixes(&mut annotations);
    annotations
}

/// Removes the fixes of an annotation that an annotation covering its range offers under the same
/// name, as `CachedIntentions` shows one intention for equal actions at the caret. Every position
/// inside the annotation is inside the covering one, so the available fix names don't change.
fn remove_duplicate_fixes(annotations: &mut [Annotation]) {
    let offered: Vec<(TextRange, Vec<String>)> = annotations
        .iter()
        .map(|annotation| {
            let names = annotation.fixes.iter().map(|fix| fix.name()).collect();
            (annotation.range, names)
        })
        .collect();
    for (index, annotation) in annotations.iter_mut().enumerate() {
        let range = annotation.range;
        annotation.fixes.retain(|fix| {
            let name = fix.name();
            !offered
                .iter()
                .enumerate()
                .any(|(other, (other_range, names))| {
                    let covers = other_range.contains_range(range)
                        && (*other_range != range || other < index);
                    other != index && covers && names.contains(&name)
                })
        });
    }
}

/// Removes the annotations that are less severe than errors and lie inside an error, IntelliJ's
/// `UpdateHighlightersUtil.isWarningCoveredByError` applied while sweeping over the annotations
/// sorted by `BY_ACTUAL_START_OFFSET_NO_DUPS`. The order of the remaining annotations is kept.
pub fn remove_warnings_covered_by_errors(annotations: Vec<Annotation>) -> Vec<Annotation> {
    let is_severe = |it: &Annotation| {
        matches!(
            it.severity,
            HighlightSeverity::Error | HighlightSeverity::TextAttributes
        )
    };
    let mut order: Vec<usize> = (0..annotations.len()).collect();
    order.sort_by(|&a, &b| {
        let (a, b) = (&annotations[a], &annotations[b]);
        a.range
            .start()
            .cmp(&b.range.start())
            .then(a.range.end().cmp(&b.range.end()))
            .then(b.severity.cmp(&a.severity))
    });

    let mut covered = vec![false; annotations.len()];
    let mut open: Vec<usize> = Vec::new();
    for index in order {
        let info = &annotations[index];
        open.retain(|&it| annotations[it].range.end() > info.range.start());
        covered[index] = !is_severe(info)
            && open.iter().any(|&it| {
                let candidate = &annotations[it];
                candidate.severity == HighlightSeverity::Error
                    && candidate.range.contains_range(info.range)
            });
        open.push(index);
    }

    annotations
        .into_iter()
        .zip(covered)
        .filter_map(|(annotation, covered)| (!covered).then_some(annotation))
        .collect()
}

/// Builds an annotation; the annotation is added to the holder by [`AnnotationBuilder::create`].
#[must_use = "the annotation is only added by `create`"]
pub struct AnnotationBuilder<'h> {
    holder: &'h mut AnnotationHolder,
    annotation: Annotation,
    ranged_fixes: Vec<(TextRange, Box<dyn LocalQuickFix>)>,
}

impl AnnotationBuilder<'_> {
    pub fn range(mut self, range: TextRange) -> Self {
        self.annotation.range = range;
        self
    }

    pub fn tooltip(mut self, tooltip: impl Into<String>) -> Self {
        self.annotation.tooltip = Some(tooltip.into());
        self
    }

    pub fn highlight_type(mut self, highlight_type: ProblemHighlightType) -> Self {
        self.annotation.highlight_kind = Some(highlight_type);
        self
    }

    pub fn text_attributes(mut self, color: RsColor) -> Self {
        self.annotation.text_attributes = Some(color);
        self
    }

    pub fn error_code(mut self, code: impl Into<SmolStr>) -> Self {
        self.annotation.error_code = Some(code.into());
        self
    }

    pub fn after_end_of_line(mut self) -> Self {
        self.annotation.after_end_of_line = true;
        self
    }

    pub fn needs_update_on_typing(mut self) -> Self {
        self.annotation.needs_update_on_typing = true;
        self
    }

    pub fn with_fix(mut self, fix: Box<dyn LocalQuickFix>) -> Self {
        self.annotation.fixes.push(fix);
        self
    }

    /// Registers a fix offered at the caret anywhere in `range` instead of the range of the
    /// annotation, IntelliJ's `newFix(fix).range(range).registerFix()`.
    ///
    /// The fixes of a range are carried by an extra annotation of that range that is not
    /// highlighted, like a problem of `ProblemHighlightType::Information`.
    pub fn with_fix_in_range(mut self, fix: Box<dyn LocalQuickFix>, range: TextRange) -> Self {
        if range == self.annotation.range {
            self.annotation.fixes.push(fix);
        } else {
            self.ranged_fixes.push((range, fix));
        }
        self
    }

    pub fn create(self) {
        let AnnotationBuilder {
            holder,
            annotation,
            ranged_fixes,
        } = self;
        let mut carriers: Vec<Annotation> = Vec::new();
        for (range, fix) in ranged_fixes {
            let index = match carriers.iter().position(|it| it.range == range) {
                Some(index) => index,
                None => {
                    let mut carrier = Annotation::new(
                        range,
                        HighlightSeverity::Information,
                        annotation.message.clone(),
                    );
                    carrier.highlight_kind = Some(ProblemHighlightType::Information);
                    carriers.push(carrier);
                    carriers.len() - 1
                }
            };
            carriers[index].fixes.push(fix);
        }
        holder.annotations.push(annotation);
        holder.annotations.extend(carriers);
    }
}

/// IntelliJ-Rust's `RsAnnotationHolder`: annotates elements, skipping those that do not exist
/// after macro expansion.
pub struct RsAnnotationHolder<'h> {
    pub holder: &'h mut AnnotationHolder,
}

impl<'h> RsAnnotationHolder<'h> {
    pub fn new(holder: &'h mut AnnotationHolder) -> RsAnnotationHolder<'h> {
        RsAnnotationHolder { holder }
    }

    pub fn current_annotation_session(&self) -> &AnnotationSession {
        self.holder.session()
    }

    pub fn create_error_annotation(
        &mut self,
        db: &RoverDb,
        element: &impl PsiElement,
        message: Option<String>,
        fixes: Vec<Box<dyn LocalQuickFix>>,
    ) {
        if let Some(builder) = self.new_error_annotation(db, element, message, fixes) {
            builder.create();
        }
    }

    pub fn create_weak_warning_annotation(
        &mut self,
        db: &RoverDb,
        element: &impl PsiElement,
        message: Option<String>,
        fixes: Vec<Box<dyn LocalQuickFix>>,
    ) {
        if let Some(builder) = self.new_weak_warning_annotation(db, element, message, fixes) {
            builder.create();
        }
    }

    pub fn new_error_annotation(
        &mut self,
        db: &RoverDb,
        element: &impl PsiElement,
        message: Option<String>,
        fixes: Vec<Box<dyn LocalQuickFix>>,
    ) -> Option<AnnotationBuilder<'_>> {
        self.new_annotation(db, element, HighlightSeverity::Error, message, fixes)
    }

    pub fn new_weak_warning_annotation(
        &mut self,
        db: &RoverDb,
        element: &impl PsiElement,
        message: Option<String>,
        fixes: Vec<Box<dyn LocalQuickFix>>,
    ) -> Option<AnnotationBuilder<'_>> {
        self.new_annotation(db, element, HighlightSeverity::WeakWarning, message, fixes)
    }

    pub fn new_annotation(
        &mut self,
        db: &RoverDb,
        element: &impl PsiElement,
        severity: HighlightSeverity,
        message: Option<String>,
        fixes: Vec<Box<dyn LocalQuickFix>>,
    ) -> Option<AnnotationBuilder<'_>> {
        let element = element.psi();
        let session = self.holder.session();
        if !session.exists_after_expansion(db, &element) {
            return None;
        }
        let range =
            session.map_range(db, &element, TextRange::up_to(element.text_range().len()))?;
        let mut builder = match message {
            Some(message) => self.holder.new_annotation(severity, message),
            None => self.holder.new_silent_annotation(severity),
        };
        builder = builder.range(range);
        for fix in fixes {
            builder = builder.with_fix(fix);
        }
        Some(builder)
    }
}

/// A problem found by an inspection, IntelliJ's `ProblemDescriptor`.
pub struct ProblemDescriptor {
    /// The range of the problem in the file.
    pub range: TextRange,
    /// The element the problem is reported on.
    pub element: Option<NodeKey>,
    pub description: String,
    pub highlight_type: ProblemHighlightType,
    pub is_on_the_fly: bool,
    pub after_end_of_line: bool,
    pub fixes: Vec<Box<dyn LocalQuickFix>>,
}

impl ProblemDescriptor {
    /// The annotation showing the problem, found by an inspection of `default_severity`.
    pub fn into_annotation(self, default_severity: HighlightSeverity) -> Annotation {
        let mut annotation = Annotation::new(
            self.range,
            self.highlight_type.severity(default_severity),
            Some(self.description),
        );
        annotation.highlight_kind = Some(self.highlight_type);
        annotation.after_end_of_line = self.after_end_of_line;
        annotation.fixes = self.fixes;
        annotation
    }

    pub fn new(
        range: TextRange,
        description: impl Into<String>,
        highlight_type: ProblemHighlightType,
        fixes: Vec<Box<dyn LocalQuickFix>>,
    ) -> ProblemDescriptor {
        ProblemDescriptor {
            range,
            element: None,
            description: description.into(),
            highlight_type,
            is_on_the_fly: true,
            after_end_of_line: false,
            fixes,
        }
    }
}

impl fmt::Debug for ProblemDescriptor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProblemDescriptor")
            .field("range", &self.range)
            .field("description", &self.description)
            .field("highlight_type", &self.highlight_type)
            .field("fixes", &self.fixes)
            .finish()
    }
}

/// Collects the problems an inspection finds in a file, IntelliJ's `ProblemsHolder`.
pub struct ProblemsHolder {
    session: AnnotationSession,
    problems: Vec<ProblemDescriptor>,
}

impl ProblemsHolder {
    pub fn new(session: AnnotationSession) -> ProblemsHolder {
        ProblemsHolder {
            session,
            problems: Vec::new(),
        }
    }

    pub fn session(&self) -> &AnnotationSession {
        &self.session
    }

    pub fn file_id(&self) -> FileId {
        self.session.file_id
    }

    pub fn is_on_the_fly(&self) -> bool {
        self.session.is_on_the_fly
    }

    pub fn register_problem(&mut self, mut descriptor: ProblemDescriptor) {
        descriptor.is_on_the_fly = self.session.is_on_the_fly;
        self.problems.push(descriptor);
    }

    pub fn problems(&self) -> &[ProblemDescriptor] {
        &self.problems
    }

    pub fn into_problems(self) -> Vec<ProblemDescriptor> {
        self.problems
    }
}

/// IntelliJ-Rust's `RsProblemsHolder`: reports problems on elements, mapping elements expanded
/// from macros to the macro calls and skipping elements that do not exist after expansion.
pub struct RsProblemsHolder<'h> {
    pub holder: &'h mut ProblemsHolder,
    /// Whether inspections that are not syntax-only apply to the file, once known.
    is_file_applicable: Option<bool>,
}

impl<'h> RsProblemsHolder<'h> {
    pub fn new(holder: &'h mut ProblemsHolder) -> RsProblemsHolder<'h> {
        RsProblemsHolder {
            holder,
            is_file_applicable: None,
        }
    }

    /// Whether inspections that are not syntax-only apply to the file, computed by `compute`
    /// for the first element visited.
    pub fn is_file_applicable(&mut self, compute: impl FnOnce() -> bool) -> bool {
        *self.is_file_applicable.get_or_insert_with(compute)
    }

    pub fn file_id(&self) -> FileId {
        self.holder.file_id()
    }

    pub fn is_on_the_fly(&self) -> bool {
        self.holder.is_on_the_fly()
    }

    pub fn register_problem(
        &mut self,
        db: &RoverDb,
        element: &impl PsiElement,
        description: impl Into<String>,
        fixes: Vec<Box<dyn LocalQuickFix>>,
    ) {
        self.register_problem_with_highlight_type(
            db,
            element,
            description,
            ProblemHighlightType::GenericErrorOrWarning,
            fixes,
        );
    }

    /// Registers the problem `diagnostic` reports on `element`, IntelliJ-Rust's
    /// `RsDiagnostic.addToHolder(RsProblemsHolder)`.
    pub fn register_diagnostic(
        &mut self,
        db: &RoverDb,
        element: &impl PsiElement,
        diagnostic: &RsDiagnostic,
        fixes: Vec<Box<dyn LocalQuickFix>>,
    ) {
        let prepared = diagnostic.prepare(db);
        self.register_problem_with_highlight_type(
            db,
            element,
            prepared.full_description(),
            problem_highlight_type(prepared.severity),
            fixes,
        );
    }

    pub fn register_problem_with_highlight_type(
        &mut self,
        db: &RoverDb,
        element: &impl PsiElement,
        description: impl Into<String>,
        highlight_type: ProblemHighlightType,
        fixes: Vec<Box<dyn LocalQuickFix>>,
    ) {
        let range_in_element = TextRange::up_to(element.text_range().len());
        self.register(
            db,
            &element.psi(),
            range_in_element,
            description.into(),
            highlight_type,
            fixes,
        );
    }

    /// Reports a problem spanning from `start_element` to `end_element`.
    pub fn register_problem_with_end_element(
        &mut self,
        db: &RoverDb,
        start_element: &impl PsiElement,
        end_element: &impl PsiElement,
        description: impl Into<String>,
        highlight_type: ProblemHighlightType,
        fixes: Vec<Box<dyn LocalQuickFix>>,
    ) {
        let start = start_element.psi();
        let end = end_element.psi();
        if start == end {
            self.register_problem_with_highlight_type(
                db,
                &start,
                description,
                highlight_type,
                fixes,
            );
            return;
        }
        let session = self.holder.session();
        if !session.exists_after_expansion(db, &start)
            || !self.is_problem_with_type_allowed(highlight_type)
        {
            return;
        }
        let fixes = self.filter_fixes(&start, fixes);
        let start_range = session.map_range(db, &start, TextRange::up_to(start.text_range().len()));
        let end_range = session.map_range(db, &end, TextRange::up_to(end.text_range().len()));
        let (Some(start_range), Some(end_range)) = (start_range, end_range) else {
            return;
        };
        let mut descriptor = ProblemDescriptor::new(
            start_range.cover(end_range),
            description,
            highlight_type,
            fixes,
        );
        descriptor.element = Some(start.node_key());
        self.holder.register_problem(descriptor);
    }

    /// Reports a problem on a part of `element`. When the part of an expanded element has no
    /// counterpart in the macro call and `always_show_in_macros` is set, the problem is reported
    /// on the path of the macro call instead.
    pub fn register_problem_with_range_in_element(
        &mut self,
        db: &RoverDb,
        element: &impl PsiElement,
        range_in_element: TextRange,
        message: impl Into<String>,
        fixes: Vec<Box<dyn LocalQuickFix>>,
        always_show_in_macros: bool,
    ) {
        let element = element.psi();
        let message = message.into();
        let session = self.holder.session();
        if !session.exists_after_expansion(db, &element) {
            return;
        }
        if session.map_range(db, &element, range_in_element).is_none() && always_show_in_macros {
            let path = session
                .expansion_mapper
                .as_ref()
                .and_then(|mapper| mapper.macro_call_path(db, &element));
            if let Some(path) = path {
                let range = TextRange::up_to(path.text_range().len());
                self.register_problem_with_range_in_element(db, &path, range, message, fixes, true);
            }
            return;
        }
        self.register(
            db,
            &element,
            range_in_element,
            message,
            ProblemHighlightType::GenericErrorOrWarning,
            fixes,
        );
    }

    pub fn register_problem_with_highlight_type_and_range(
        &mut self,
        db: &RoverDb,
        element: &impl PsiElement,
        message: impl Into<String>,
        highlight_type: ProblemHighlightType,
        range_in_element: TextRange,
        fixes: Vec<Box<dyn LocalQuickFix>>,
    ) {
        self.register(
            db,
            &element.psi(),
            range_in_element,
            message.into(),
            highlight_type,
            fixes,
        );
    }

    fn register(
        &mut self,
        db: &RoverDb,
        element: &PsiNode<RsNode>,
        range_in_element: TextRange,
        description: String,
        highlight_type: ProblemHighlightType,
        fixes: Vec<Box<dyn LocalQuickFix>>,
    ) {
        let session = self.holder.session();
        if !session.exists_after_expansion(db, element)
            || !self.is_problem_with_type_allowed(highlight_type)
        {
            return;
        }
        let Some(range) = session.map_range(db, element, range_in_element) else {
            return;
        };
        let fixes = self.filter_fixes(element, fixes);
        let mut descriptor = ProblemDescriptor::new(range, description, highlight_type, fixes);
        descriptor.element = Some(element.node_key());
        self.holder.register_problem(descriptor);
    }

    fn is_problem_with_type_allowed(&self, highlight_type: ProblemHighlightType) -> bool {
        highlight_type != ProblemHighlightType::Information || self.holder.is_on_the_fly()
    }

    /// Fixes of problems in macro expansions are only kept if they can modify macro calls, and
    /// only on the fly.
    fn filter_fixes(
        &self,
        element: &PsiNode<RsNode>,
        fixes: Vec<Box<dyn LocalQuickFix>>,
    ) -> Vec<Box<dyn LocalQuickFix>> {
        if self.holder.session().is_in_annotated_tree(element) {
            return fixes;
        }
        if !self.holder.is_on_the_fly() {
            return Vec::new();
        }
        fixes
            .into_iter()
            .filter(|fix| fix.supports_macros())
            .collect()
    }
}

/// Annotates syntax elements, IntelliJ's `Annotator`. Called for every node and token of a
/// file.
pub trait Annotator: Send + Sync {
    fn annotate(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut AnnotationHolder);
}

/// The inspections enabled in the project, IntelliJ's current `InspectionProfile`, as a service
/// of the database. Without the service, every inspection is in its default state, except in
/// unit test mode where, like in IntelliJ's test profile, only explicitly enabled inspections
/// are.
#[derive(Debug, Clone, Default)]
pub struct InspectionProfile {
    enabled_tools: Vec<SmolStr>,
}

impl InspectionProfile {
    /// The profile enabling exactly the inspections with the short names `enabled_tools`.
    pub fn new(enabled_tools: impl IntoIterator<Item = impl Into<SmolStr>>) -> InspectionProfile {
        InspectionProfile {
            enabled_tools: enabled_tools.into_iter().map(Into::into).collect(),
        }
    }

    /// `profile.isToolEnabled(HighlightDisplayKey.find(shortName))`.
    pub fn is_tool_enabled(db: &RoverDb, short_name: &str, enabled_by_default: bool) -> bool {
        match db.try_service::<InspectionProfile>() {
            Some(profile) => profile.enabled_tools.iter().any(|tool| tool == short_name),
            None => enabled_by_default && !is_unit_test_mode(),
        }
    }
}

/// An inspection reporting problems in a file, IntelliJ's `LocalInspectionTool`. Its visitor is
/// called for every node and token of a file.
pub trait LocalInspection: Send + Sync {
    /// The identifier of the inspection, used to suppress it.
    fn short_name(&self) -> &'static str;

    fn display_name(&self) -> String;

    /// The severity of the problems of the inspection reported as
    /// [`ProblemHighlightType::GenericErrorOrWarning`].
    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::Warning
    }

    fn is_enabled_by_default(&self) -> bool {
        true
    }

    /// Syntax-only inspections apply to any Rust file, the others only to files of a
    /// workspace that are included in the module tree.
    fn is_syntax_only(&self) -> bool {
        false
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>);
}

/// Runs `annotators` over every element of the tree of `root`. In a session mapping macro
/// expansions to their calls, the bodies of the macro calls of a file are also highlighted by
/// their expansions, like the daemon does. The files injected into the tree are annotated too,
/// their annotations being reported at the corresponding ranges of the host file.
pub fn annotate_tree(
    db: &RoverDb,
    root: &SyntaxNode,
    annotators: &[&dyn Annotator],
    holder: &mut AnnotationHolder,
) {
    holder.session.tree_id = root.tree_id();
    annotate_elements(db, root, annotators, holder);
    if holder.session.expansion_mapper.is_some()
        && let Some(file_id) = root.file_id()
        && let Some(mut pass) = RsMacroExpansionHighlightingPassFactory::default()
            .create_highlighting_pass(db, file_id, Some(root.text_range()))
    {
        pass.do_collect_information(db);
        holder.annotations.extend(pass.into_results());
    }
    let injected_files = injected_files(db, root);
    if injected_files.is_empty() {
        return;
    }
    let host_text = root.text();
    for injected in injected_files {
        let session = AnnotationSession {
            file_id: holder.session.file_id,
            tree_id: injected.root().tree_id(),
            is_on_the_fly: holder.session.is_on_the_fly,
            user_data: UserDataMap::new(),
            expansion_mapper: holder.session.expansion_mapper.clone(),
        };
        let mut injected_holder = AnnotationHolder::new(session);
        annotate_elements(db, injected.root(), annotators, &mut injected_holder);
        for annotation in injected_holder.into_annotations() {
            holder
                .annotations
                .extend(patch_injected_annotation(&injected, annotation, &host_text));
        }
    }
}

fn annotate_elements(
    db: &RoverDb,
    root: &SyntaxNode,
    annotators: &[&dyn Annotator],
    holder: &mut AnnotationHolder,
) {
    for element in root.descendants_with_tokens() {
        check_canceled_current();
        holder.set_current_element(element.text_range());
        for annotator in annotators {
            annotator.annotate(db, &element, holder);
        }
    }
}

/// The annotations of the host file showing `annotation` of `injected`, one per part of it
/// that comes from the host, IntelliJ's `AnnotatorRunner.addPatchedInfos`.
fn patch_injected_annotation(
    injected: &InjectedFile,
    mut annotation: Annotation,
    host_text: &str,
) -> Vec<Annotation> {
    let host_ranges: Vec<TextRange> = injected
        .intersect_with_all_editable_fragments(annotation.range)
        .into_iter()
        .filter_map(|range| injected.injected_to_host(range))
        .collect();
    let fixes: Vec<Arc<dyn LocalQuickFix>> = annotation.fixes.drain(..).map(Arc::from).collect();
    host_ranges
        .into_iter()
        .map(|mut range| {
            let mut after_end_of_line = annotation.after_end_of_line;
            if after_end_of_line {
                // An injected highlight after the end of a line that is not the end of a
                // host line highlights the character after the injected fragment instead
                let rest = &host_text[usize::from(range.end())..];
                if let Some(next) = rest.chars().next().filter(|&c| c != '\n') {
                    after_end_of_line = false;
                    range = TextRange::new(
                        range.start(),
                        range.end() + TextSize::new(next.len_utf8() as u32),
                    );
                }
            }
            Annotation {
                range,
                severity: annotation.severity,
                message: annotation.message.clone(),
                tooltip: annotation.tooltip.clone(),
                highlight_kind: annotation.highlight_kind,
                text_attributes: annotation.text_attributes,
                error_code: annotation.error_code.clone(),
                after_end_of_line,
                needs_update_on_typing: annotation.needs_update_on_typing,
                fixes: fixes
                    .iter()
                    .map(|fix| Box::new(SharedFix(fix.clone())) as Box<dyn LocalQuickFix>)
                    .collect(),
            }
        })
        .collect()
}

/// A range colored by the annotator number `annotator` of a list of annotators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AnnotatorColor {
    annotator: usize,
    range: TextRange,
    color: RsColor,
}

/// The colors of a child of the root of a file.
#[derive(Clone)]
struct ChildColors(Arc<[AnnotatorColor]>);

impl Relocate for ChildColors {
    fn relocate(&self, relocation: &TreeRelocation) -> Option<ChildColors> {
        self.0
            .iter()
            .map(|color| {
                Some(AnnotatorColor {
                    range: relocation.relocate_text_range(color.range)?,
                    ..*color
                })
            })
            .collect::<Option<Arc<[AnnotatorColor]>>>()
            .map(ChildColors)
    }
}

const CHILD_COLORS: CacheNs = CacheNs::new("org.rust.ide.annotator.CHILD_COLORS");

/// The colors `annotators` give to the elements of `root`, the tree of the Rust file
/// `file_id`, and to the files injected into it, in the order of running the annotators one
/// after another over the tree.
///
/// The colors of every child of the root, i.e. of every top-level item, are cached until the
/// Rust structure or the Cargo project changes or an edit touches the child: typing in a
/// function body recolors only that function.
pub fn annotator_colors(
    db: &RoverDb,
    file_id: FileId,
    root: &SyntaxNode,
    annotators: &[(&str, &dyn Annotator)],
) -> Vec<(TextRange, RsColor)> {
    let mut session = AnnotationSession::new(file_id);
    session.tree_id = root.tree_id();
    let mut holder = AnnotationHolder::new(session);
    let host_text = root.text().to_string();
    let mut annotate = |elements: &[SyntaxElement], injected: &[&InjectedFile]| {
        let mut colors = Vec::new();
        for (index, (name, annotator)) in annotators.iter().enumerate() {
            catch_annotator_panic(name, || {
                for element in elements {
                    holder.set_current_element(element.text_range());
                    annotator.annotate(db, element, &mut holder);
                }
                for injected in injected {
                    let session = AnnotationSession {
                        tree_id: injected.root().tree_id(),
                        ..AnnotationSession::new(file_id)
                    };
                    let mut injected_holder = AnnotationHolder::new(session);
                    annotate_elements(db, injected.root(), &[*annotator], &mut injected_holder);
                    for annotation in injected_holder.into_annotations() {
                        holder
                            .annotations
                            .extend(patch_injected_annotation(injected, annotation, &host_text));
                    }
                }
            });
            colors.extend(holder.annotations.drain(..).filter_map(|annotation| {
                Some(AnnotatorColor {
                    annotator: index,
                    range: annotation.range,
                    color: annotation.text_attributes?,
                })
            }));
        }
        colors
    };

    let mut hasher = FxHasher::default();
    for (name, _) in annotators {
        name.hash(&mut hasher);
    }
    let annotators_hash = hasher.finish();
    let injected = injected_files(db, root);
    let injected_into = |range: TextRange| -> Vec<&InjectedFile> {
        injected
            .iter()
            .filter(|file| range.contains_range(file.host().text_range()))
            .collect()
    };
    let mut colors = Vec::new();
    let mut pending: Vec<SyntaxElement> = Vec::new();
    let mut cached_children: Vec<TextRange> = Vec::new();
    // The range of the child of the root whose colors are cached, while visiting its elements
    let mut cached_child: Option<TextRange> = None;
    for element in root.descendants_with_tokens() {
        if element.parent().as_ref() == Some(root) {
            cached_child = None;
            if let SyntaxElement::Node(node) = &element {
                colors.extend(annotate(&pending, &[]));
                pending.clear();
                let range = node.text_range();
                let key = CacheKey::new(CHILD_COLORS, node.node_key())
                    .with_discriminator(annotators_hash);
                let child_colors =
                    db.cached_relocatable(key, Deps::RUST_STRUCTURE | Deps::CARGO, || {
                        let elements: Vec<SyntaxElement> = node.descendants_with_tokens().collect();
                        ChildColors(annotate(&elements, &injected_into(range)).into())
                    });
                colors.extend_from_slice(&child_colors.0);
                cached_children.push(range);
                cached_child = Some(range);
                continue;
            }
        } else if cached_child.is_some_and(|range| range.contains_range(element.text_range())) {
            continue;
        }
        pending.push(element);
    }
    let uncached_injected: Vec<&InjectedFile> = injected
        .iter()
        .filter(|file| {
            let host = file.host().text_range();
            !cached_children
                .iter()
                .any(|child| child.contains_range(host))
        })
        .collect();
    colors.extend(annotate(&pending, &uncached_injected));
    colors.sort_by_key(|color| color.annotator);
    colors
        .into_iter()
        .map(|color| (color.range, color.color))
        .collect()
}

/// Runs an annotator or an inspection, logging its panics instead of propagating them, except
/// for cancellation. Returns whether it completed.
fn catch_annotator_panic(name: &str, f: impl FnOnce()) -> bool {
    let Err(payload) = panic::catch_unwind(AssertUnwindSafe(f)) else {
        return true;
    };
    if Cancelled::is_cancelled_payload(payload.as_ref()) {
        panic::resume_unwind(payload);
    }
    let message = payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("unknown panic");
    tracing::warn!("`{name}` failed: {message}");
    false
}

/// What an annotator or an inspection reported on the elements a [`FusedPass`] visited.
#[derive(Debug, Default)]
pub struct ToolAnnotations {
    /// The annotations of the elements of the tree, in the order of the elements. The
    /// annotations of an annotator are not filtered with [`finish_annotations`] yet.
    pub tree: Vec<Annotation>,
    /// The annotations of the injected files, in the host file, in the order of the files.
    pub injected: Vec<Annotation>,
    /// Whether the tool panicked. A tool that panics is not run on the remaining elements
    /// of the part of the file being visited.
    pub failed: bool,
}

struct AnnotatorRun<'t> {
    name: &'t str,
    annotator: &'t dyn Annotator,
    holder: AnnotationHolder,
    injected: Vec<Annotation>,
    failed: bool,
}

struct InspectionRun<'t> {
    inspection: &'t dyn LocalInspection,
    holder: ProblemsHolder,
    is_file_applicable: Option<bool>,
    injected: Vec<ProblemDescriptor>,
    failed: bool,
}

/// Runs annotators and inspections over the elements of a file in a single traversal, instead
/// of one traversal per annotator ([`annotate_tree`]) and per inspection ([`inspect_tree`]).
/// The results of every tool are kept apart, so they are the same as those of separate
/// traversals.
///
/// A file can be visited part by part: [`FusedPass::take`] returns what the tools reported
/// since the previous call, and the results of a part don't depend on the other parts.
pub struct FusedPass<'t> {
    db: &'t RoverDb,
    annotators: Vec<AnnotatorRun<'t>>,
    inspections: Vec<InspectionRun<'t>>,
}

impl<'t> FusedPass<'t> {
    /// A pass whose tools each run in a session made by `session`, whose tree is the visited
    /// one.
    pub fn new(
        db: &'t RoverDb,
        annotators: &[(&'t str, &'t dyn Annotator)],
        inspections: &[&'t dyn LocalInspection],
        session: impl Fn() -> AnnotationSession,
    ) -> FusedPass<'t> {
        FusedPass {
            db,
            annotators: annotators
                .iter()
                .map(|&(name, annotator)| AnnotatorRun {
                    name,
                    annotator,
                    holder: AnnotationHolder::new(session()),
                    injected: Vec::new(),
                    failed: false,
                })
                .collect(),
            inspections: inspections
                .iter()
                .map(|&inspection| InspectionRun {
                    inspection,
                    holder: ProblemsHolder::new(session()),
                    is_file_applicable: None,
                    injected: Vec::new(),
                    failed: false,
                })
                .collect(),
        }
    }

    /// Runs every tool that has not panicked on `element`.
    pub fn visit(&mut self, element: &SyntaxElement) {
        check_canceled_current();
        let db = self.db;
        for run in &mut self.annotators {
            if run.failed {
                continue;
            }
            run.holder.set_current_element(element.text_range());
            let holder = &mut run.holder;
            let annotator = run.annotator;
            run.failed =
                !catch_annotator_panic(run.name, || annotator.annotate(db, element, holder));
        }
        for run in &mut self.inspections {
            if run.failed {
                continue;
            }
            let inspection = run.inspection;
            let mut holder = RsProblemsHolder {
                holder: &mut run.holder,
                is_file_applicable: run.is_file_applicable,
            };
            let completed = catch_annotator_panic(inspection.short_name(), || {
                inspection.visit(db, element, &mut holder)
            });
            run.is_file_applicable = holder.is_file_applicable;
            run.failed = !completed;
        }
    }

    /// Runs the tools over the file `injected`, whose host is among the visited elements,
    /// reporting its annotations at the corresponding ranges of the host file, whose text is
    /// `host_text`.
    pub fn visit_injected(&mut self, injected: &InjectedFile, host_text: &str) {
        let tree_id = injected.root().tree_id();
        let session = |session: &AnnotationSession| AnnotationSession {
            file_id: session.file_id,
            tree_id,
            is_on_the_fly: session.is_on_the_fly,
            user_data: UserDataMap::new(),
            expansion_mapper: session.expansion_mapper.clone(),
        };
        let mut pass = FusedPass {
            db: self.db,
            annotators: self
                .annotators
                .iter()
                .map(|run| AnnotatorRun {
                    holder: AnnotationHolder::new(session(&run.holder.session)),
                    injected: Vec::new(),
                    ..*run
                })
                .collect(),
            inspections: self
                .inspections
                .iter()
                .map(|run| InspectionRun {
                    holder: ProblemsHolder::new(session(&run.holder.session)),
                    is_file_applicable: None,
                    injected: Vec::new(),
                    ..*run
                })
                .collect(),
        };
        for element in injected.root().descendants_with_tokens() {
            pass.visit(&element);
        }
        for (run, injected_run) in self.annotators.iter_mut().zip(pass.annotators) {
            run.failed |= injected_run.failed;
            if run.failed {
                continue;
            }
            for annotation in injected_run.holder.into_annotations() {
                run.injected
                    .extend(patch_injected_annotation(injected, annotation, host_text));
            }
        }
        for (run, injected_run) in self.inspections.iter_mut().zip(pass.inspections) {
            run.failed |= injected_run.failed;
            if run.failed {
                continue;
            }
            for mut problem in injected_run.holder.into_problems() {
                if let Some(range) = injected.injected_to_host(problem.range) {
                    problem.range = range;
                    run.injected.push(problem);
                }
            }
        }
    }

    /// What every tool, the annotators followed by the inspections, reported since the
    /// previous call. The problems of the inspections are turned into annotations.
    pub fn take(&mut self) -> Vec<ToolAnnotations> {
        let annotators = self.annotators.iter_mut().map(|run| ToolAnnotations {
            tree: std::mem::take(&mut run.holder.annotations),
            injected: std::mem::take(&mut run.injected),
            failed: std::mem::take(&mut run.failed),
        });
        let inspections = self.inspections.iter_mut().map(|run| {
            let severity = run.inspection.default_severity();
            let into_annotations = |problems: Vec<ProblemDescriptor>| {
                problems
                    .into_iter()
                    .map(|problem| problem.into_annotation(severity))
                    .collect()
            };
            ToolAnnotations {
                tree: into_annotations(std::mem::take(&mut run.holder.problems)),
                injected: into_annotations(std::mem::take(&mut run.injected)),
                failed: std::mem::take(&mut run.failed),
            }
        });
        annotators.chain(inspections).collect()
    }
}

/// Runs `inspection` over every element of the tree of `root` and of the files injected into
/// it, reporting the problems of injected files at the corresponding ranges of the host file.
pub fn inspect_tree(
    db: &RoverDb,
    root: &SyntaxNode,
    inspection: &dyn LocalInspection,
    holder: &mut ProblemsHolder,
) {
    holder.session.tree_id = root.tree_id();
    inspect_elements(db, root, inspection, holder);
    for injected in injected_files(db, root) {
        let session = AnnotationSession {
            file_id: holder.session.file_id,
            tree_id: injected.root().tree_id(),
            is_on_the_fly: holder.session.is_on_the_fly,
            user_data: UserDataMap::new(),
            expansion_mapper: holder.session.expansion_mapper.clone(),
        };
        let mut injected_holder = ProblemsHolder::new(session);
        inspect_elements(db, injected.root(), inspection, &mut injected_holder);
        for mut problem in injected_holder.into_problems() {
            if let Some(range) = injected.injected_to_host(problem.range) {
                problem.range = range;
                holder.problems.push(problem);
            }
        }
    }
}

fn inspect_elements(
    db: &RoverDb,
    root: &SyntaxNode,
    inspection: &dyn LocalInspection,
    holder: &mut ProblemsHolder,
) {
    let mut holder = RsProblemsHolder::new(holder);
    for element in root.descendants_with_tokens() {
        check_canceled_current();
        inspection.visit(db, &element, &mut holder);
    }
}

/// The range of `element` relative to its start, IntelliJ's `TextRange(0, element.textLength)`.
pub fn range_in_element(element: &impl PsiElement) -> TextRange {
    TextRange::up_to(element.text_range().len())
}

/// The offset of a range relative to an element.
pub fn shift_into_element(range: TextRange, element: &impl PsiElement) -> Option<TextRange> {
    range.checked_sub(element.text_range().start())
}
