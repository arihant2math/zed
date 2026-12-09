//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/CreateLifetimeParameterFromUsageFix.kt

use std::iter;

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiElement, PsiNode};
use rover_core::psi::ext::{
    AnyRsGenericDeclaration, RsGenericDeclaration, RsNameIdentifierOwner, RsTypeParameterListExt,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsLifetime;
use rover_syntax::red::SyntaxToken;
use rover_syntax::syntax_editor::SyntaxEditor;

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
        let db = ctx.db;
        let factory = RsPsiFactory::new();
        let mut editor = SyntaxEditor::new(start_element.syntax(db));
        match declaration.type_parameter_list(db) {
            Some(original_params) => {
                let parameters: Vec<String> = original_params
                    .lifetime_parameter_list(db)
                    .iter()
                    .map(|it| it.text(db))
                    .chain(iter::once(start_element.text(db)))
                    .chain(
                        original_params
                            .get_generic_parameters(db, false, true, true)
                            .iter()
                            .map(|it| it.text(db)),
                    )
                    .collect();
                let parameter_list = factory.create_type_parameter_list_iterable(parameters);
                editor.replace(original_params.syntax(db), parameter_list.syntax().clone());
            }
            None => {
                let parameter_list =
                    factory.create_type_parameter_list_string(&start_element.text(db));
                let Some(name_identifier) = name_identifier(db, declaration) else {
                    return;
                };
                editor.insert_after(name_identifier, parameter_list.syntax().clone());
            }
        }
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot create the lifetime parameter: {error}");
        }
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
    let declaration = element.ancestor_or_self::<AnyRsGenericDeclaration>(db)?;
    if matches!(declaration, AnyRsGenericDeclaration::ImplItem(_)) {
        return None;
    }
    Some(Context {
        lifetime: element.clone(),
        declaration,
    })
}

/// The name identifier of a declaration; `None` for the declarations without a name.
fn name_identifier(db: &RoverDb, declaration: &AnyRsGenericDeclaration) -> Option<SyntaxToken> {
    match declaration {
        AnyRsGenericDeclaration::Function(it) => it.name_identifier(db),
        AnyRsGenericDeclaration::StructItem(it) => it.name_identifier(db),
        AnyRsGenericDeclaration::EnumItem(it) => it.name_identifier(db),
        AnyRsGenericDeclaration::TraitItem(it) => it.name_identifier(db),
        AnyRsGenericDeclaration::TraitAlias(it) => it.name_identifier(db),
        AnyRsGenericDeclaration::TypeAlias(it) => it.name_identifier(db),
        AnyRsGenericDeclaration::ImplItem(_) => None,
    }
}
