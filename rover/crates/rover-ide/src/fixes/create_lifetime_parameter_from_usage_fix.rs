//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/CreateLifetimeParameterFromUsageFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::AnyRsGenericDeclaration;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsLifetime;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Declares an undeclared lifetime as a parameter of the enclosing generic declaration.
#[derive(Debug, Clone)]
pub struct CreateLifetimeParameterFromUsageFix {
    lifetime: PsiNode<RsLifetime>,
}

impl CreateLifetimeParameterFromUsageFix {
    fn new(lifetime: PsiNode<RsLifetime>) -> CreateLifetimeParameterFromUsageFix {
        CreateLifetimeParameterFromUsageFix { lifetime }
    }

    /// The fix for `lifetime` if it is used inside a named generic declaration.
    pub fn try_create(
        db: &RoverDb,
        lifetime: &PsiNode<RsLifetime>,
    ) -> Option<CreateLifetimeParameterFromUsageFix> {
        gather_context(db, lifetime)
            .map(|context| CreateLifetimeParameterFromUsageFix::new(context.lifetime))
    }

    /// Adds `start_element` after the lifetime parameters of `declaration`, creating the
    /// parameter list if there is none.
    fn insert_lifetime(
        &self,
        ctx: &mut ActionContext<'_>,
        declaration: &AnyRsGenericDeclaration,
        start_element: &PsiNode<RsLifetime>,
    ) {
        todo!()
    }
}

impl RsQuickFixBase for CreateLifetimeParameterFromUsageFix {
    type Element = PsiNode<RsLifetime>;

    fn element(&self) -> &PsiNode<RsLifetime> {
        &self.lifetime
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.create.lifetime.parameter", &[])
    }

    fn text(&self) -> String {
        self.family_name()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsLifetime>) {
        if let Some(context) = gather_context(ctx.db, element) {
            self.insert_lifetime(ctx, &context.declaration, &context.lifetime);
        }
    }
}

struct Context {
    lifetime: PsiNode<RsLifetime>,
    declaration: AnyRsGenericDeclaration,
}

/// The lifetime and the innermost generic declaration containing it, if that one has a name.
fn gather_context(db: &RoverDb, element: &PsiNode<RsLifetime>) -> Option<Context> {
    todo!()
}
