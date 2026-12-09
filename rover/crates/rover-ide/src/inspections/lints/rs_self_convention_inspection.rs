//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsSelfConventionInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsFunction;
use rover_syntax::red::SyntaxElement;

use crate::framework::annotator::RsProblemsHolder;
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_inspection::{RsLintInspection, node_of};

const SELF_CONVENTIONS: [SelfConvention; 6] = [
    SelfConvention::new(
        "as_",
        &[SelfSignature::BY_REF, SelfSignature::BY_MUT_REF],
        None,
    ),
    SelfConvention::new("from_", &[SelfSignature::NO_SELF], None),
    SelfConvention::new("into_", &[SelfSignature::BY_VAL], None),
    SelfConvention::new(
        "is_",
        &[SelfSignature::BY_REF, SelfSignature::NO_SELF],
        None,
    ),
    SelfConvention::new("to_", &[SelfSignature::BY_MUT_REF], Some("_mut")),
    SelfConvention::new("to_", &[SelfSignature::BY_REF, SelfSignature::BY_VAL], None),
];

/// Analogue of Clippy's `wrong_self_convention`: reports methods whose `self` parameter does
/// not match the convention of their name prefix, e.g. `as_*` methods taking `self` by value.
#[derive(Debug, Default, Clone, Copy)]
pub struct RsSelfConventionInspection;

impl RsSelfConventionInspection {
    fn visit_function(
        &self,
        db: &RoverDb,
        m: &PsiNode<RsFunction>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        todo!()
    }
}

impl RsLocalInspectionTool for RsSelfConventionInspection {
    fn short_name(&self) -> &'static str {
        "RsSelfConvention"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.self.convention.display.name", &[])
    }

    fn is_syntax_only(&self) -> bool {
        true
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        if let Some(m) = node_of::<RsFunction>(element) {
            self.visit_function(db, &m, holder);
        }
    }
}

impl RsLintInspection for RsSelfConventionInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::WrongSelfConvention)
    }
}

/// How a method takes `self`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SelfSignature {
    /// `self` of a type other than `Self`, `&Self` and `&mut Self`, e.g. `self: Box<Self>`.
    ArbitrarySelfSignature,
    BasicSelfSignature(BasicSelfSignature),
}

impl SelfSignature {
    pub const NO_SELF: BasicSelfSignature = BasicSelfSignature::new("no self");
    pub const BY_VAL: BasicSelfSignature = BasicSelfSignature::new("self by value");
    pub const BY_REF: BasicSelfSignature = BasicSelfSignature::new("self by reference");
    pub const BY_MUT_REF: BasicSelfSignature = BasicSelfSignature::new("self by mutable reference");
}

impl From<BasicSelfSignature> for SelfSignature {
    fn from(signature: BasicSelfSignature) -> SelfSignature {
        SelfSignature::BasicSelfSignature(signature)
    }
}

/// One of [`SelfSignature::NO_SELF`], [`SelfSignature::BY_VAL`], [`SelfSignature::BY_REF`] and
/// [`SelfSignature::BY_MUT_REF`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BasicSelfSignature {
    pub description: &'static str,
}

impl BasicSelfSignature {
    const fn new(description: &'static str) -> BasicSelfSignature {
        BasicSelfSignature { description }
    }
}

/// The `self` signatures allowed for methods named `{prefix}*{postfix}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SelfConvention {
    pub prefix: &'static str,
    pub self_signatures: &'static [BasicSelfSignature],
    pub postfix: Option<&'static str>,
}

impl SelfConvention {
    pub const fn new(
        prefix: &'static str,
        self_signatures: &'static [BasicSelfSignature],
        postfix: Option<&'static str>,
    ) -> SelfConvention {
        SelfConvention {
            prefix,
            self_signatures,
            postfix,
        }
    }
}

fn self_signature(db: &RoverDb, function: &PsiNode<RsFunction>) -> SelfSignature {
    todo!()
}

fn register_problem(
    db: &RoverDb,
    holder: &mut RsProblemsHolder<'_>,
    element: &impl PsiElement,
    convention: &SelfConvention,
) {
    todo!()
}
