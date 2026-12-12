//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsLintInspection.kt

use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::text::TextRange;
use rover_core::psi::element::{AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsDocAndAttributeOwner, AnyRsInnerAttributeOwner, AnyRsOuterAttributeOwner, Attribute,
    RsDocAndAttributeOwnerRsInnerAttributeOwnerExt as _,
    RsDocAndAttributeOwnerRsOuterAttributeOwnerExt as _, RsNamedElement as _,
    RsOuterAttributeOwner as _,
};
use rover_db::RoverDb;
use rover_db::edit::PsiTransactionError;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsExprStmt;
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use crate::framework::action::{ActionContext, LocalQuickFix};
use crate::framework::annotator::{ProblemHighlightType, RsProblemsHolder};
use crate::framework::{CommonCodeStyleSettings, format_ranges};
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
        let fixes = with_suppress_actions(self, db, element, fixes);
        holder.register_problem_with_highlight_type(
            db,
            element,
            description,
            highlight_type,
            fixes,
        );
    }

    #[allow(clippy::too_many_arguments)]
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
        let fixes = with_suppress_actions(self, db, element, fixes);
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

/// The fixes of a problem followed by the actions suppressing it, which IntelliJ offers as the
/// options of the problem.
fn with_suppress_actions<I: RsLintInspection + ?Sized>(
    inspection: &I,
    db: &RoverDb,
    element: &impl PsiElement,
    mut fixes: Vec<Box<dyn LocalQuickFix>>,
) -> Vec<Box<dyn LocalQuickFix>> {
    fixes.extend(inspection.batch_suppress_actions(db, Some(&element.psi())));
    fixes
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
        self.suppress_at.psi().try_syntax(db).is_some()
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
        if lint.level_for(db, element) != RsLintLevel::Warn {
            return Vec::new();
        }
        element
            .ancestors(db)
            .filter_map(|ancestor| suppress_fix_for(db, &ancestor, lint))
            .collect()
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
        let db = ctx.db;
        let psi = self.suppress_at.psi();
        let Some(node) = psi.try_syntax(db) else {
            return;
        };
        let attribute = Attribute::new("allow", Some(self.lint.id().to_owned()));
        let mut editor = SyntaxEditor::new(node.root());
        let attr = if let Some(owner) = AnyRsOuterAttributeOwner::from_psi_node(psi.clone()) {
            let anchor = match owner.outer_attr_list(db).first() {
                Some(attr) => Some(SyntaxElement::Node(attr.syntax(db))),
                None => node.first_child_or_token(),
            };
            let Some(anchor) = anchor else {
                return;
            };
            let attr = owner.add_outer_attribute(db, &mut editor, &attribute, &anchor);
            TextRange::at(anchor.text_range().start(), attr.text_range().len())
        } else if let Some(owner) = AnyRsInnerAttributeOwner::from_psi_node(psi) {
            let Some(anchor) = node
                .children()
                .find(|child| child.kind() != SyntaxKind::INNER_ATTR.raw())
            else {
                return;
            };
            let anchor = SyntaxElement::Node(anchor);
            let attr = owner.add_inner_attribute(db, &mut editor, &attribute, &anchor);
            TextRange::at(anchor.text_range().start(), attr.text_range().len())
        } else {
            return;
        };
        let result = ctx
            .add_syntax_edit(editor)
            .and_then(|()| match node.file_id() {
                Some(file_id) => reformat(ctx, file_id, attr),
                None => Ok(()),
            });
        if let Err(error) = result {
            tracing::error!("cannot suppress `{}`: {error}", self.lint.id());
        }
    }
}

/// Formats the whitespace around the added attribute, as IntelliJ does for generated elements.
fn reformat(
    ctx: &mut ActionContext<'_>,
    file_id: FileId,
    range: TextRange,
) -> Result<(), PsiTransactionError> {
    ctx.commit()?;
    let db = ctx.db;
    let (Some(root), Some(text)) = (db.rust_syntax(file_id), db.file_text(file_id)) else {
        return Ok(());
    };
    let settings = CodeStyleSettings::new(
        CommonCodeStyleSettings::default(),
        RsCodeStyleSettings::default(),
    );
    let model = RsFormattingModelBuilder.create_model(&root, &settings);
    let edit = format_ranges(&*model, &text, &[range], settings.common_settings());
    ctx.transaction.add_file_edit(file_id, edit)?;
    ctx.commit()
}

fn suppress_fix_for(
    db: &RoverDb,
    ancestor: &PsiNode<RsNode>,
    lint: &RsLint,
) -> Option<RsSuppressQuickFix> {
    let kind = ancestor.kind();
    if kind == SyntaxKind::EXPR_STMT {
        let stmt = ancestor.cast::<RsExprStmt>()?.syntax_node(db);
        let expr = PsiNode::new(RsNode::from(stmt.expr()?.syntax().clone()));
        AnyRsOuterAttributeOwner::from_psi_node(expr.clone())?;
        let owner = AnyRsDocAndAttributeOwner::from_psi_node(expr)?;
        return Some(RsSuppressQuickFix::new(owner, lint.clone(), "statement"));
    }
    let mut target = match kind {
        SyntaxKind::LET_DECL => "statement",
        SyntaxKind::NAMED_FIELD_DECL | SyntaxKind::TUPLE_FIELD_DECL => "field",
        SyntaxKind::ENUM_VARIANT => "enum variant",
        SyntaxKind::STRUCT_ITEM => "struct",
        SyntaxKind::ENUM_ITEM => "enum",
        SyntaxKind::FUNCTION => "fn",
        SyntaxKind::TYPE_ALIAS => "type",
        SyntaxKind::CONSTANT => "const",
        SyntaxKind::MOD_ITEM => "mod",
        SyntaxKind::IMPL_ITEM => "impl",
        SyntaxKind::TRAIT_ITEM => "trait",
        SyntaxKind::USE_ITEM => "use",
        SyntaxKind::FILE => "file",
        _ => return None,
    }
    .to_owned();
    if let Some(name) =
        AnyRsNamedElement::from_psi_node(ancestor.clone()).and_then(|named| named.name(db))
    {
        target.push(' ');
        target.push_str(&name);
    }
    let owner = AnyRsDocAndAttributeOwner::from_psi_node(ancestor.clone())?;
    Some(RsSuppressQuickFix::new(owner, lint.clone(), target))
}
