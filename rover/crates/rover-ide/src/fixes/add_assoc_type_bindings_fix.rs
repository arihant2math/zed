//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddAssocTypeBindingsFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{AnyRsElement, PsiElement, PsiNode};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsPathType, RsTraitRef};
use rover_syntax::red::SyntaxElement;

use crate::fixes::add_generic_arguments::{
    AddGenericArgumentsRsPathExt, AddGenericArgumentsRsTypeArgumentListExt,
};
use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;
use crate::utils::template::editor_ext::EditorExtExt;

/// Adds `Name = ()` bindings for the missing associated types of a trait reference or a path
/// type and lets the user edit the types.
#[derive(Debug, Clone)]
pub struct AddAssocTypeBindingsFix {
    element: AnyRsElement,
    missing_types: Vec<String>,
}

impl AddAssocTypeBindingsFix {
    pub fn new(element: AnyRsElement, missing_types: Vec<String>) -> AddAssocTypeBindingsFix {
        AddAssocTypeBindingsFix {
            element,
            missing_types,
        }
    }
}

impl RsQuickFixBase for AddAssocTypeBindingsFix {
    type Element = AnyRsElement;

    fn element(&self) -> &AnyRsElement {
        &self.element
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.add.missing.associated.types", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &AnyRsElement) {
        let db = ctx.db;
        let path = if let Some(trait_ref) = element.cast::<PsiNode<RsTraitRef>>() {
            trait_ref.path(db)
        } else if let Some(path_type) = element.cast::<PsiNode<RsPathType>>() {
            path_type.path(db)
        } else {
            return;
        };
        let Some(path) = path else {
            return;
        };

        let factory = RsPsiFactory::new();
        let default_type = "()";

        let arguments = match path.type_argument_list(db) {
            Some(arguments) => arguments,
            None => match path.add_empty_type_arguments(ctx, &factory) {
                Some(arguments) => arguments,
                None => return,
            },
        };
        let list = arguments.syntax_node(db);
        let last_argument = list
            .assoc_type_binding_list()
            .map(|it| it.syntax().clone())
            .chain(list.type_reference_list().map(|it| it.syntax().clone()))
            .chain(list.lifetime_list().map(|it| it.syntax().clone()))
            .max_by_key(|it| it.text_range().start())
            .map(SyntaxElement::from)
            .or_else(|| list.lt().map(SyntaxElement::from));
        let Some(last_argument) = last_argument else {
            return;
        };
        let missing_types = self
            .missing_types
            .iter()
            .map(|name| factory.create_assoc_type_binding(name, default_type))
            .collect();
        let added_arguments = arguments.add_elements(ctx, missing_types, &last_argument, &factory);

        let type_references: Vec<_> = added_arguments
            .iter()
            .filter_map(|binding| binding.type_reference(db))
            .collect();
        let owner = added_arguments.first().and_then(|binding| {
            binding
                .ancestors(db)
                .find(|ancestor| ancestor.raw_kind() == element.psi().raw_kind())
        });
        if let (Some(editor), Some(owner)) = (ctx.editor(), owner)
            && editor.can_run_template_for(db, &owner)
        {
            editor.build_and_run_template(db, &owner, type_references, None);
        }
    }
}
