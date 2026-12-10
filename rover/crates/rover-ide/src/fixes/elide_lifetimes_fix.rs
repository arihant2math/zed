//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ElideLifetimesFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsAssocTypeBinding, RsExpr, RsFunction, RsLifetime, RsRefLikeType, RsSelfParameter,
    RsTypeArgumentList, RsTypeParameterList, RsTypeReference, RsValueParameterList,
};
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Removes the lifetimes of a function signature that can be elided.
#[derive(Debug, Clone)]
pub struct ElideLifetimesFix {
    element: PsiNode<RsFunction>,
}

impl ElideLifetimesFix {
    pub fn new(element: PsiNode<RsFunction>) -> ElideLifetimesFix {
        ElideLifetimesFix { element }
    }
}

impl RsQuickFixBase for ElideLifetimesFix {
    type Element = PsiNode<RsFunction>;

    fn element(&self) -> &PsiNode<RsFunction> {
        &self.element
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.elide.lifetimes", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsFunction>) {
        let function = element.syntax_node(ctx.db);
        let mut remover = LifetimeRemover::new(function.syntax().clone());
        remover.visit_function(&function);
        if let Err(error) = ctx.add_syntax_edit(remover.editor) {
            tracing::error!("cannot elide the lifetimes: {error}");
        }
    }
}

/// Removes the lifetime parameters of a function and the lifetimes in its parameter and
/// return types.
///
/// The types are rewritten as text bottom-up, so that a type is rebuilt from its already
/// rewritten parts, and replaced as a whole in the edited tree.
struct LifetimeRemover {
    factory: RsPsiFactory,
    editor: SyntaxEditor,
}

impl LifetimeRemover {
    fn new(root: SyntaxNode) -> LifetimeRemover {
        LifetimeRemover {
            factory: RsPsiFactory::new(),
            editor: SyntaxEditor::new(root),
        }
    }

    fn visit_function(&mut self, fn_: &RsFunction) {
        if let Some(type_parameters) = fn_.type_parameter_list() {
            self.remove_lifetime_parameters(&type_parameters);
        }
        if let Some(value_parameters) = fn_.value_parameter_list() {
            self.visit_value_parameter_list(&value_parameters);
        }
        if let Some(ret_type) = fn_.ret_type() {
            self.replace_type_references(ret_type.syntax());
        }
    }

    /// Removes the lifetime parameters, and the whole list if only lifetimes are declared.
    fn remove_lifetime_parameters(&mut self, type_parameters: &RsTypeParameterList) {
        let names = Self::generic_parameter_names(type_parameters);
        if names.is_empty() {
            self.editor.delete(type_parameters.syntax().clone());
        } else {
            let types = self.factory.create_type_parameter_list_iterable(names);
            self.editor
                .replace(type_parameters.syntax().clone(), types.syntax().clone());
        }
    }

    /// The texts of the type and const parameters of the list.
    fn generic_parameter_names(type_parameters: &RsTypeParameterList) -> Vec<String> {
        type_parameters
            .syntax()
            .children()
            .filter(|it| {
                matches!(
                    SyntaxKind::from_raw(it.kind()),
                    Some(SyntaxKind::TYPE_PARAMETER | SyntaxKind::CONST_PARAMETER)
                )
            })
            .map(|it| it.text())
            .collect()
    }

    /// The text of the type parameter list without the lifetimes, empty if no parameters are
    /// left.
    fn visit_type_parameter_list(&self, type_parameters: &RsTypeParameterList) -> String {
        let names = Self::generic_parameter_names(type_parameters);
        if names.is_empty() {
            String::new()
        } else {
            format!("<{}>", names.join(", "))
        }
    }

    /// The text of the type argument list without the lifetimes, empty if no arguments are
    /// left.
    fn visit_type_argument_list(&self, type_arguments: &RsTypeArgumentList) -> String {
        let rest: Vec<String> = type_arguments
            .syntax()
            .children()
            .filter(|it| {
                let kind = it.kind();
                RsTypeReference::can_cast(kind)
                    || RsExpr::can_cast(kind)
                    || RsAssocTypeBinding::can_cast(kind)
            })
            .map(|it| self.visit_node(&it))
            .collect();
        if rest.is_empty() {
            String::new()
        } else {
            format!("<{}>", rest.join(", "))
        }
    }

    fn visit_value_parameter_list(&mut self, value_parameters: &RsValueParameterList) {
        if let Some(self_parameter) = value_parameters.self_parameter() {
            self.visit_self_parameter(&self_parameter);
        }
        for value_parameter in value_parameters.value_parameter_list() {
            self.replace_type_references(value_parameter.syntax());
        }
    }

    /// Replaces `&'a self` with `&self` and elides the lifetimes of the explicit type of `self`.
    fn visit_self_parameter(&mut self, self_parameter: &RsSelfParameter) {
        if self_parameter.lifetime().is_some() {
            let new_self_parameter = self
                .factory
                .create_self_reference(self_parameter.mut_().is_some());
            self.editor.replace(
                self_parameter.syntax().clone(),
                new_self_parameter.syntax().clone(),
            );
        } else {
            self.replace_type_references(self_parameter.syntax());
        }
    }

    /// Elides the lifetimes of the types that are children of `parent`.
    fn replace_type_references(&mut self, parent: &SyntaxNode) {
        for type_reference in parent
            .children()
            .filter(|it| RsTypeReference::can_cast(it.kind()))
        {
            let text = self.visit_node(&type_reference);
            if text == type_reference.text() {
                continue;
            }
            match self.factory.try_create_type(&text) {
                Some(new_type) => self
                    .editor
                    .replace(type_reference, new_type.syntax().clone()),
                None => tracing::error!("cannot create the type `{text}`"),
            }
        }
    }

    /// The text of `ref_like` with the lifetime removed: `&'a T` becomes `&T`.
    fn visit_ref_like_type(&self, ref_like: &RsRefLikeType) -> String {
        let type_reference = ref_like.type_reference();
        let type_text = type_reference
            .as_ref()
            .map(|it| self.visit_type_reference(it.syntax()));
        if ref_like.and().is_some() && ref_like.lifetime().is_some() {
            let mutability = if ref_like.mut_().is_some() {
                "mut "
            } else {
                ""
            };
            return format!("&{mutability}{}", type_text.unwrap_or_default());
        }
        ref_like
            .syntax()
            .children_with_tokens()
            .map(|child| match (&child, &type_reference, &type_text) {
                (SyntaxElement::Node(node), Some(type_reference), Some(type_text))
                    if node == type_reference.syntax() =>
                {
                    type_text.clone()
                }
                _ => child.text(),
            })
            .collect()
    }

    /// The text of the children of `type_reference` after visiting them.
    fn visit_type_reference(&self, type_reference: &SyntaxNode) -> String {
        self.visit_element(type_reference)
    }

    fn visit_node(&self, node: &SyntaxNode) -> String {
        if let Some(type_arguments) = RsTypeArgumentList::cast(node.clone()) {
            self.visit_type_argument_list(&type_arguments)
        } else if let Some(ref_like) = RsRefLikeType::cast(node.clone()) {
            self.visit_ref_like_type(&ref_like)
        } else if let Some(type_parameters) = RsTypeParameterList::cast(node.clone()) {
            self.visit_type_parameter_list(&type_parameters)
        } else if node.kind() == SyntaxKind::PRECISE_CAPTURING.raw() {
            Self::visit_precise_capturing(node)
        } else {
            self.visit_element(node)
        }
    }

    /// The text of the `use<..>` bound with the lifetimes elided: `use<'a, T>` becomes
    /// `use<'_, T>`.
    fn visit_precise_capturing(precise_capturing: &SyntaxNode) -> String {
        precise_capturing
            .children_with_tokens()
            .map(|child| match child {
                SyntaxElement::Node(node) if RsLifetime::can_cast(node.kind()) => "'_".to_owned(),
                child => child.text(),
            })
            .collect()
    }

    /// The text of `element` after visiting its children.
    fn visit_element(&self, element: &SyntaxNode) -> String {
        element
            .children_with_tokens()
            .map(|child| match child {
                SyntaxElement::Node(node) if node.kind() != SyntaxKind::ERROR.raw() => {
                    self.visit_node(&node)
                }
                child => child.text(),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn elide(text: &str) -> String {
        let function = RsPsiFactory::new().create_function(text);
        let mut remover = LifetimeRemover::new(function.syntax().clone());
        remover.visit_function(&function);
        remover.editor.finish().unwrap().new_root.text()
    }

    #[test]
    fn removes_lifetime_parameters_and_references() {
        assert_eq!(
            elide("fn foo<'a>(x: &'a u8) -> &'a u8 { x }"),
            "fn foo(x: &u8) -> &u8 { x }"
        );
        assert_eq!(
            elide("fn foo<'a, T>(x: &'a mut T) {}"),
            "fn foo<T>(x: &mut T) {}"
        );
    }

    #[test]
    fn elides_lifetimes_of_precise_capturing() {
        assert_eq!(
            elide("fn foo<'a, T>(x: &'a T) -> impl Sized + use<'a, T> { x }"),
            "fn foo<T>(x: &T) -> impl Sized + use<'_, T> { x }"
        );
    }

    #[test]
    fn removes_lifetime_arguments() {
        assert_eq!(
            elide("fn foo<'a, T>(x: Foo<'a, T>, y: Bar<'a>) {}"),
            "fn foo<T>(x: Foo<T>, y: Bar) {}"
        );
        assert_eq!(elide("fn foo<'a>(x: &'a Foo<'a>) {}"), "fn foo(x: &Foo) {}");
    }

    #[test]
    fn removes_lifetime_of_self() {
        assert_eq!(
            elide("fn foo<'a>(&'a mut self, x: &'a u8) {}"),
            "fn foo(&mut self, x: &u8) {}"
        );
        assert_eq!(
            elide("fn foo<'a>(self: &'a Self) {}"),
            "fn foo(self: &Self) {}"
        );
    }
}
