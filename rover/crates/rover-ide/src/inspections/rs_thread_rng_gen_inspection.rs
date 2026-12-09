//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsThreadRngGenInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::resolve::KnownItems;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsDotExpr, RsFunction};
use rover_syntax::red::SyntaxElement;

use crate::framework::action::{ActionContext, LocalQuickFix};
use crate::framework::annotator::HighlightSeverity;
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Suggests replacing `thread_rng().gen()` with `random()` of the `rand` crate.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsThreadRngGenInspection;

impl RsLocalInspectionTool for RsThreadRngGenInspection {
    fn short_name(&self) -> &'static str {
        "RsThreadRngGen"
    }

    fn display_name(&self) -> String {
        RsBundle::message(
            "inspection.rs.thread.rng.gen.can.be.replaced.with.random",
            &[],
        )
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::WeakWarning
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        Visitor { holder }.visit(db, element);
    }
}

struct Visitor<'a, 'h> {
    holder: &'a mut RsProblemsHolder<'h>,
}

impl RsWithMacrosInspectionVisitor for Visitor<'_, '_> {
    fn visit_element(&mut self, db: &RoverDb, element: &SyntaxElement) {
        todo!()
    }
}

/// Replaces `thread_rng().gen::<T>()` with `random::<T>()`, importing `rand::random` unless
/// another `random` is in scope, in which case the path is qualified.
struct ReplaceWithRandomCall {
    element: PsiNode<RsDotExpr>,
    type_argument: String,
    needs_qualified_name: bool,
    random: &'static str,
    text: String,
}

impl ReplaceWithRandomCall {
    fn new(
        element: PsiNode<RsDotExpr>,
        type_argument: String,
        needs_qualified_name: bool,
    ) -> ReplaceWithRandomCall {
        let random = if needs_qualified_name {
            "rand::random"
        } else {
            "random"
        };
        let text = RsBundle::message(
            "intention.name.replace.with2",
            &[&format!("{random}{type_argument}()")],
        );
        ReplaceWithRandomCall {
            element,
            type_argument,
            needs_qualified_name,
            random,
            text,
        }
    }
}

impl LocalQuickFix for ReplaceWithRandomCall {
    fn name(&self) -> String {
        self.text.clone()
    }

    fn family_name(&self) -> String {
        self.text.clone()
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        todo!()
    }

    fn supports_macros(&self) -> bool {
        true
    }
}

fn thread_rng(db: &RoverDb, items: &KnownItems) -> Option<PsiNode<RsFunction>> {
    items.find_item(db, "rand::rngs::thread::thread_rng", false)
}

fn gen_(db: &RoverDb, items: &KnownItems) -> Option<PsiNode<RsFunction>> {
    items.find_item(db, "rand::rng::Rng::gen", false)
}

fn random(db: &RoverDb, items: &KnownItems) -> Option<PsiNode<RsFunction>> {
    items.find_item(db, "rand::random", false)
}
