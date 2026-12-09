//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddSelfFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsFunction, RsSelfParameter};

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
        todo!()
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
        todo!()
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
        todo!()
    }
}
