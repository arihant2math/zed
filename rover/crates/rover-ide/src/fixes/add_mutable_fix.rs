//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddMutableFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{AnyRsNamedElement, PsiElement, PsiNode};
use rover_core::psi::ext::{
    RsBindingModeKind, RsNamedElement, RsPatBindingExt, RsSelfParameterExt, RsTypeReferenceExt,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::extensions::ExtensionsRsExprExt;
use rover_core::types::ty::TyKind;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsExpr, RsRefLikeType, RsValueParameter};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::add_remaining_arms_fix::apply_and_reformat;
use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Makes a binding or `self` mutable.
#[derive(Debug, Clone)]
pub struct AddMutableFix {
    binding: AnyRsNamedElement,
    text: String,
}

impl AddMutableFix {
    pub fn new(db: &RoverDb, binding: AnyRsNamedElement) -> AddMutableFix {
        let text = AddMutableFix::fix_text(db, &binding);
        AddMutableFix { binding, text }
    }

    /// "Make `name` mutable".
    fn fix_text(db: &RoverDb, binding: &AnyRsNamedElement) -> String {
        let name = binding.name(db).unwrap_or_default();
        RsBundle::message("intention.name.make.mutable", &[&name])
    }

    pub fn mutable(&self) -> bool {
        true
    }

    /// The fix for the declaration `expr` refers to if it is `self` or a by-value binding that
    /// is a parameter or does not hold a reference.
    pub fn create_if_compatible(db: &RoverDb, expr: &PsiNode<RsExpr>) -> Option<AddMutableFix> {
        let declaration = expr.declaration(db)?.cast::<AnyRsNamedElement>()?;
        match &declaration {
            AnyRsNamedElement::SelfParameter(_) => Some(AddMutableFix::new(db, declaration)),
            AnyRsNamedElement::PatBinding(binding)
                if matches!(binding.binding_kind(db), RsBindingModeKind::BindByValue(_))
                    && (binding.is_arg(db)
                        || !matches!(expr.type_(db).kind(), TyKind::Reference(_))) =>
            {
                Some(AddMutableFix::new(db, declaration))
            }
            _ => None,
        }
    }
}

impl RsQuickFixBase for AddMutableFix {
    type Element = AnyRsNamedElement;

    fn element(&self) -> &AnyRsNamedElement {
        &self.binding
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.make.mutable", &[])
    }

    fn text(&self) -> String {
        self.text.clone()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &AnyRsNamedElement) {
        update_mutable(ctx, element, self.mutable());
    }
}

/// Makes `binding`, a pattern binding or `self`, mutable or immutable. A parameter of a
/// reference type gets a reference of the requested mutability instead.
pub fn update_mutable(ctx: &mut ActionContext<'_>, binding: &AnyRsNamedElement, mutable: bool) {
    let db = ctx.db;
    let factory = RsPsiFactory::new();
    match binding {
        AnyRsNamedElement::PatBinding(binding) => {
            let syntax = binding.syntax_node(db);
            let mut editor = SyntaxEditor::new(syntax.syntax().clone());

            let parameter = binding.ancestor_strict::<PsiNode<RsValueParameter>>(db);
            let type_ = parameter
                .as_ref()
                .and_then(|parameter| parameter.syntax_node(db).type_reference())
                .map(|type_| PsiNode::new(type_).skip_parens(db));
            if let (Some(parameter), Some(type_)) = (parameter, type_)
                && let Some(ref_like) = type_.cast::<RsRefLikeType>()
            {
                let ref_like = ref_like.syntax_node(db);
                let Some(type_reference) = ref_like.type_reference() else {
                    return;
                };
                let parameter = parameter.syntax_node(db);
                let Some(pat) = parameter.pat() else {
                    return;
                };
                let new_parameter = factory.create_value_parameter(
                    &pat.syntax().text().to_string(),
                    &type_reference,
                    mutable,
                    true,
                    ref_like.lifetime().as_ref(),
                );
                editor.replace(parameter.syntax().clone(), new_parameter.syntax().clone());
                add_edit(ctx, editor);
                return;
            }

            let is_ref = matches!(
                binding.binding_kind(db),
                RsBindingModeKind::BindByReference(_)
            );
            let Some(identifier) = syntax.identifier() else {
                return;
            };
            let new_binding = factory.create_pat_binding(identifier.text(), mutable, is_ref);
            editor.replace(syntax.syntax().clone(), new_binding.syntax().clone());
            add_edit(ctx, editor);
        }
        AnyRsNamedElement::SelfParameter(binding) => {
            let new_self = if binding.is_ref(db) {
                factory.create_self_reference(mutable)
            } else {
                factory.create_self(mutable)
            };
            let mut editor = SyntaxEditor::new(binding.syntax(db));
            editor.replace(binding.syntax(db), new_self.syntax().clone());
            add_edit(ctx, editor);
        }
        _ => {}
    }
}

fn add_edit(ctx: &mut ActionContext<'_>, editor: SyntaxEditor) {
    if let Err(error) = apply_and_reformat(ctx, editor) {
        tracing::error!("cannot make a binding mutable: {error}");
    }
}
