//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddSelfFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{
    RsAbstractableExt, RsAbstractableOwner, RsFunctionExt, RsSelfParameterExt,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsFunction, RsSelfParameter};
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::add_remaining_arms_fix::apply_and_reformat;
use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// The kind of `self` parameter to add.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SelfType {
    /// `self` or `mut self`.
    Pure { mutable: bool },
    /// `&self` or `&mut self`.
    Reference { mutable: bool },
    /// `self: Type`.
    Adt { type_text: String },
}

impl SelfType {
    pub fn create_self_psi_element(&self, psi_factory: &RsPsiFactory) -> RsSelfParameter {
        match self {
            SelfType::Pure { mutable } => psi_factory.create_self(*mutable),
            SelfType::Reference { mutable } => psi_factory.create_self_reference(*mutable),
            SelfType::Adt { type_text } => psi_factory.create_self_with_type(type_text),
        }
    }

    /// The kind of `self_`.
    pub fn from_self(db: &RoverDb, self_: &PsiNode<RsSelfParameter>) -> SelfType {
        let mutable = self_.mutability(db).is_mut();
        if let Some(self_type) = self_.syntax_node(db).type_reference() {
            SelfType::Adt {
                type_text: self_type.syntax().text(),
            }
        } else if self_.is_ref(db) {
            SelfType::Reference { mutable }
        } else {
            SelfType::Pure { mutable }
        }
    }
}

impl Default for SelfType {
    fn default() -> SelfType {
        SelfType::Reference { mutable: false }
    }
}

/// Adds a `self` parameter to a function of an impl or a trait.
#[derive(Debug, Clone)]
pub struct AddSelfFix {
    function: PsiNode<RsFunction>,
    self_type: SelfType,
    element_name: &'static str,
}

impl AddSelfFix {
    pub fn new(db: &RoverDb, function: PsiNode<RsFunction>, self_type: SelfType) -> AddSelfFix {
        let element_name = AddSelfFix::element_name(db, &function);
        AddSelfFix {
            function,
            self_type,
            element_name,
        }
    }

    /// `function` for a function of an impl, `trait` otherwise.
    fn element_name(db: &RoverDb, function: &PsiNode<RsFunction>) -> &'static str {
        if matches!(function.owner(db), RsAbstractableOwner::Impl { .. }) {
            "function"
        } else {
            "trait"
        }
    }
}

impl RsQuickFixBase for AddSelfFix {
    type Element = PsiNode<RsFunction>;

    fn element(&self) -> &PsiNode<RsFunction> {
        &self.function
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.add.self.to", &[&self.element_name])
    }

    fn text(&self) -> String {
        RsBundle::message("intention.family.name.add.self.to", &[&self.element_name])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsFunction>) {
        let db = ctx.db;
        let has_parameters = !element.raw_value_parameters(db).is_empty();
        let psi_factory = RsPsiFactory::new();

        let Some(value_parameter_list) = element.syntax_node(db).value_parameter_list() else {
            return;
        };
        let Some(lparen) = value_parameter_list.syntax().first_child_or_token() else {
            return;
        };

        let mut new_elements = vec![SyntaxElement::Node(
            self.self_type
                .create_self_psi_element(&psi_factory)
                .syntax()
                .clone(),
        )];
        if has_parameters {
            new_elements.push(SyntaxElement::Token(psi_factory.create_comma()));
        }
        let mut editor = SyntaxEditor::new(value_parameter_list.syntax().clone());
        editor.insert_all_after(lparen, new_elements);
        if let Err(error) = apply_and_reformat(ctx, editor) {
            tracing::error!("cannot add `self` to a function: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use rover_base::vfs::VfsPath;
    use rover_db::Change;

    use super::*;

    fn self_type(text: &str) -> SelfType {
        let db = RoverDb::new();
        let path = VfsPath::new_memory("/main.rs");
        db.apply_change(Change::new().set_file_text(path.clone(), text).clone())
            .unwrap();
        let file_id = db.vfs().file_id(&path).unwrap();
        let root = db.rust_syntax(file_id).unwrap();
        let self_ = root.descendants().find_map(RsSelfParameter::cast).unwrap();
        SelfType::from_self(&db, &PsiNode::new(self_))
    }

    #[test]
    fn determines_the_kind_of_self() {
        assert_eq!(
            self_type("impl S { fn f(self) {} }"),
            SelfType::Pure { mutable: false }
        );
        assert_eq!(
            self_type("impl S { fn f(mut self) {} }"),
            SelfType::Pure { mutable: true }
        );
        assert_eq!(
            self_type("impl S { fn f(&mut self) {} }"),
            SelfType::Reference { mutable: true }
        );
        assert_eq!(
            self_type("impl S { fn f(self: Box<Self>) {} }"),
            SelfType::Adt {
                type_text: "Box<Self>".to_owned()
            }
        );
    }
}
