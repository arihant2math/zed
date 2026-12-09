//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsNeedlessLifetimesInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::ext::LifetimeName;
use rover_core::psi::rs_recursive_visitor::RsRecursiveVisitor;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsBlock, RsBound, RsFunction, RsLifetimeParameter, RsSelfParameter, RsWhereClause,
};
use rover_syntax::red::SyntaxElement;
use rustc_hash::FxHashSet;
use smol_str::SmolStr;

use crate::framework::annotator::{HighlightSeverity, RsProblemsHolder};
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_inspection::{RsLintInspection, node_of};

/// Checks for lifetime annotations which can be removed by relying on lifetime elision.
/// Corresponds to the `needless_lifetimes` lint of Clippy.
#[derive(Debug, Default, Clone, Copy)]
pub struct RsNeedlessLifetimesInspection;

impl RsNeedlessLifetimesInspection {
    fn visit_function(
        &self,
        db: &RoverDb,
        fn_: &PsiNode<RsFunction>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        if could_use_elision(db, fn_) {
            self.register_problem(db, holder, fn_);
        }
    }

    fn register_problem(
        &self,
        db: &RoverDb,
        holder: &mut RsProblemsHolder<'_>,
        fn_: &PsiNode<RsFunction>,
    ) {
        todo!()
    }
}

impl RsLocalInspectionTool for RsNeedlessLifetimesInspection {
    fn short_name(&self) -> &'static str {
        "RsNeedlessLifetimes"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.needless.lifetimes.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::WeakWarning
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        if let Some(fn_) = node_of::<RsFunction>(element) {
            self.visit_function(db, &fn_, holder);
        }
    }
}

impl RsLintInspection for RsNeedlessLifetimesInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::NeedlessLifetimes)
    }
}

/// There are two scenarios where elision works:
/// - no output references, all input references have different lifetimes
/// - output references, exactly one input reference with the same lifetime
///
/// All lifetimes must be unnamed, `'static` or defined without bounds on the level of the
/// current item. Note: async fn syntax does not allow lifetime elision outside of `&` and
/// `&mut` references.
fn could_use_elision(db: &RoverDb, fn_: &PsiNode<RsFunction>) -> bool {
    todo!()
}

/// Collects the lifetimes of the references in a signature, skipping nested items.
struct LifetimesCollector<'db> {
    db: &'db RoverDb,
    is_for_input_params: bool,
    abort: bool,
    has_lifetime_outside_ref: bool,
    lifetimes: Vec<ReferenceLifetime>,
}

impl<'db> LifetimesCollector<'db> {
    fn new(db: &'db RoverDb, is_for_input_params: bool) -> LifetimesCollector<'db> {
        LifetimesCollector {
            db,
            is_for_input_params,
            abort: false,
            has_lifetime_outside_ref: false,
            lifetimes: Vec::new(),
        }
    }
}

impl RsRecursiveVisitor for LifetimesCollector<'_> {
    fn visit_element(&mut self, element: &SyntaxElement) {
        todo!()
    }
}

/// Checks whether named lifetimes are used in a function body, skipping nested items.
struct BodyLifetimeChecker<'db> {
    db: &'db RoverDb,
    lifetimes_used_in_body: bool,
}

impl RsRecursiveVisitor for BodyLifetimeChecker<'_> {
    fn visit_element(&mut self, element: &SyntaxElement) {
        todo!()
    }
}

/// Collects the lifetimes of the input and the output types of `fn_`; `None` if the signature
/// contains lifetimes that cannot be reasoned about.
fn collect_lifetimes_from_fn_signature<'db>(
    db: &'db RoverDb,
    fn_: &PsiNode<RsFunction>,
) -> Option<(LifetimesCollector<'db>, LifetimesCollector<'db>)> {
    todo!()
}

fn allowed_lifetimes_from(
    db: &RoverDb,
    lifetime_parameters: &[PsiNode<RsLifetimeParameter>],
) -> FxHashSet<ReferenceLifetime> {
    todo!()
}

/// Are any lifetimes mentioned in the `where` clause? If yes, we don't try to reason about
/// elision.
fn has_where_lifetimes(db: &RoverDb, where_clause: Option<&PsiNode<RsWhereClause>>) -> bool {
    todo!()
}

fn has_named_reference_lifetime(db: &RoverDb, bound: &PsiNode<RsBound>) -> bool {
    todo!()
}

/// Whether a lifetime is used in `body`.
fn check_lifetimes_used_in_body(db: &RoverDb, body: Option<&PsiNode<RsBlock>>) -> bool {
    todo!()
}

/// The lifetime of a `&`-reference.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum ReferenceLifetime {
    Unnamed,
    Static,
    Named(SmolStr),
}

fn to_reference_lifetime(name: &LifetimeName) -> ReferenceLifetime {
    match name {
        LifetimeName::Parameter(name) => ReferenceLifetime::Named(name.clone()),
        LifetimeName::Static => ReferenceLifetime::Static,
        LifetimeName::Implicit | LifetimeName::Underscore => ReferenceLifetime::Unnamed,
    }
}

pub trait RsNeedlessLifetimesInspectionRsSelfParameterExt {
    /// Includes:
    /// - `&self` and `&mut self`
    /// - `self: &Self` and `self: &mut Self`
    /// - `self: Box<&Self>`, `self: Rc<&Self>`, `self: Arc<&Self>`, `self: Pin<&Self>`
    /// - `self: Rc<Box<&Self>>` and other combinations
    fn is_ref_like(&self, db: &RoverDb) -> bool;
}

impl RsNeedlessLifetimesInspectionRsSelfParameterExt for PsiNode<RsSelfParameter> {
    fn is_ref_like(&self, db: &RoverDb) -> bool {
        todo!()
    }
}

pub trait RsNeedlessLifetimesInspectionRsFunctionExt {
    /// Whether the return type of the function has elided lifetimes that cannot be inferred
    /// from the parameters.
    fn has_missing_lifetimes(&self, db: &RoverDb) -> bool;
}

impl RsNeedlessLifetimesInspectionRsFunctionExt for PsiNode<RsFunction> {
    fn has_missing_lifetimes(&self, db: &RoverDb) -> bool {
        todo!()
    }
}
