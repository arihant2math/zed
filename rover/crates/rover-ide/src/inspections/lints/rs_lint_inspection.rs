//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsLintInspection.kt

use rover_base::bundle::RsBundle;
use rover_base::text::TextRange;
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::AnyRsDocAndAttributeOwner;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::SyntaxElement;

use crate::framework::action::{ActionContext, LocalQuickFix};
use crate::framework::annotator::{ProblemHighlightType, RsProblemsHolder};
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_highlighting_type::RsLintHighlightingType;
use crate::inspections::lints::rs_lint_level::RsLintLevel;
use crate::inspections::{RsInspectionSuppressor, RsLocalInspectionTool};

/// An inspection reporting problems of a Rust lint: the problems are highlighted according to
/// the level of the lint at the element and can be suppressed with `#[allow(lint)]`.
pub trait RsLintInspection: RsLocalInspectionTool {
    fn get_lint(&self, element: &PsiNode<RsNode>) -> Option<RsLint>;

    fn register_lint_problem(
        &self,
        db: &RoverDb,
        holder: &mut RsProblemsHolder<'_>,
        element: &impl PsiElement,
        description: impl Into<String>,
        lint_highlighting_type: RsLintHighlightingType,
        fixes: Vec<Box<dyn LocalQuickFix>>,
    ) where
        Self: Sized,
    {
        let highlight_type =
            problem_highlight_type(self, db, &element.psi(), lint_highlighting_type);
        holder.register_problem_with_highlight_type(
            db,
            element,
            description,
            highlight_type,
            fixes,
        );
    }

    fn register_lint_problem_with_range_in_element(
        &self,
        db: &RoverDb,
        holder: &mut RsProblemsHolder<'_>,
        element: &impl PsiElement,
        description: impl Into<String>,
        range_in_element: TextRange,
        lint_highlighting_type: RsLintHighlightingType,
        fixes: Vec<Box<dyn LocalQuickFix>>,
    ) where
        Self: Sized,
    {
        let highlight_type =
            problem_highlight_type(self, db, &element.psi(), lint_highlighting_type);
        holder.register_problem_with_highlight_type_and_range(
            db,
            element,
            description,
            highlight_type,
            range_in_element,
            fixes,
        );
    }

    /// Whether problems on `element` are suppressed, either by a suppression comment or by
    /// `#[allow(lint)]`.
    fn is_suppressed_for(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
        is_lint_inspection_suppressed_for(self, db, element)
    }

    /// The fixes suppressing the problem on `element`: the generic suppression fixes followed by
    /// the [`RsSuppressQuickFix`]es adding `#[allow(lint)]` to the enclosing elements.
    fn batch_suppress_actions(
        &self,
        db: &RoverDb,
        element: Option<&PsiNode<RsNode>>,
    ) -> Vec<Box<dyn LocalQuickFix>> {
        let mut fixes = RsInspectionSuppressor
            .get_suppress_actions(element, RsLocalInspectionTool::short_name(self));
        let Some(element) = element else {
            return fixes;
        };
        let Some(lint) = self.get_lint(element) else {
            return fixes;
        };
        fixes.extend(
            RsSuppressQuickFix::create_suppress_fixes(db, element, &lint)
                .into_iter()
                .map(|fix| Box::new(fix) as Box<dyn LocalQuickFix>),
        );
        fixes
    }
}

/// The default [`RsLintInspection::is_suppressed_for`], for implementations extending it.
pub fn is_lint_inspection_suppressed_for<I: RsLintInspection + ?Sized>(
    inspection: &I,
    db: &RoverDb,
    element: &PsiNode<RsNode>,
) -> bool {
    if RsInspectionSuppressor.is_suppressed_for(
        db,
        element,
        RsLocalInspectionTool::short_name(inspection),
    ) {
        return true;
    }
    inspection
        .get_lint(element)
        .is_some_and(|lint| lint.level_for(db, element) == RsLintLevel::Allow)
}

fn problem_highlight_type<I: RsLintInspection + ?Sized>(
    inspection: &I,
    db: &RoverDb,
    element: &PsiNode<RsNode>,
    lint_highlighting_type: RsLintHighlightingType,
) -> ProblemHighlightType {
    let Some(lint) = inspection.get_lint(element) else {
        return ProblemHighlightType::Warning;
    };
    match lint.level_for(db, element) {
        RsLintLevel::Allow => lint_highlighting_type.allow,
        RsLintLevel::Warn => lint_highlighting_type.warn,
        RsLintLevel::Deny => lint_highlighting_type.deny,
        RsLintLevel::Forbid => lint_highlighting_type.forbid,
    }
}

/// The typed handle of `element` if it is a node of type `N`.
pub(crate) fn node_of<N: AstNode>(element: &SyntaxElement) -> Option<PsiNode<N>> {
    element
        .as_node()
        .cloned()
        .and_then(N::cast)
        .map(PsiNode::new)
}

/// Suppresses a lint by adding `#[allow(lint)]` to `suppress_at`.
#[derive(Debug, Clone)]
pub struct RsSuppressQuickFix {
    suppress_at: AnyRsDocAndAttributeOwner,
    lint: RsLint,
    target: String,
}

impl RsSuppressQuickFix {
    pub fn new(
        suppress_at: AnyRsDocAndAttributeOwner,
        lint: RsLint,
        target: impl Into<String>,
    ) -> RsSuppressQuickFix {
        RsSuppressQuickFix {
            suppress_at,
            lint,
            target: target.into(),
        }
    }

    pub fn is_available(&self, db: &RoverDb) -> bool {
        todo!()
    }

    pub fn is_suppress_all(&self) -> bool {
        false
    }

    /// The element the attribute is added to; `None` for files.
    pub fn container(&self) -> Option<AnyRsDocAndAttributeOwner> {
        match &self.suppress_at {
            AnyRsDocAndAttributeOwner::File(_) => None,
            owner => Some(owner.clone()),
        }
    }

    /// The fixes adding `#[allow(lint)]` to every enclosing statement, field, enum variant, item
    /// and file of `element`, innermost first. Empty unless the lint is at the `warn` level.
    pub fn create_suppress_fixes(
        db: &RoverDb,
        element: &impl PsiElement,
        lint: &RsLint,
    ) -> Vec<RsSuppressQuickFix> {
        todo!()
    }
}

impl LocalQuickFix for RsSuppressQuickFix {
    fn name(&self) -> String {
        RsBundle::message(
            "intention.name.suppress.for",
            &[&self.lint.id(), &self.target],
        )
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.suppress.warnings", &[])
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        todo!()
    }
}
