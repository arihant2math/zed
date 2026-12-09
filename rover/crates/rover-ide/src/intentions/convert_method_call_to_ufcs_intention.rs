//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/ConvertMethodCallToUFCSIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::resolve::ref_::rs_method_call_reference_impl::MethodResolveVariant;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsExpr, RsFunction, RsMethodCall};
use rover_syntax::red::SyntaxToken;

use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Converts a method call `a.foo(b)` into a call in the universal function call syntax,
/// `Type::foo(&a, b)`.
#[derive(Debug, Clone, Copy, Default)]
pub struct ConvertMethodCallToUFCSIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ConvertMethodCallToUFCSIntentionContext {
    pub method_call: PsiNode<RsMethodCall>,
    pub function: PsiNode<RsFunction>,
    pub method_variants: Vec<MethodResolveVariant>,
}

impl RsElementBaseIntentionAction for ConvertMethodCallToUFCSIntention {
    type Ctx = ConvertMethodCallToUFCSIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.convert.to.ufcs", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<ConvertMethodCallToUFCSIntentionContext> {
        todo!()
    }

    fn invoke(
        &self,
        ctx: &mut ActionContext<'_>,
        applicable: ConvertMethodCallToUFCSIntentionContext,
    ) {
        todo!()
    }
}

/// The type or trait the function of the call is qualified with, preferring a variant from an
/// explicit impl.
fn get_owner_name(db: &RoverDb, method_variants: &[MethodResolveVariant]) -> String {
    todo!()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum SelfType {
    Move,
    Ref,
    RefMut,
}

fn get_self_type(db: &RoverDb, function: &PsiNode<RsFunction>) -> Option<SelfType> {
    todo!()
}

/// What to put before the receiver to pass it as the `self` argument.
fn get_self_argument_prefix(
    db: &RoverDb,
    self_type: SelfType,
    receiver: &PsiNode<RsExpr>,
) -> &'static str {
    todo!()
}
