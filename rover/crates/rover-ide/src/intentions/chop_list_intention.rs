//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/ChopListIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsBlockFields, RsEnumBody, RsEnumVariant, RsExpr, RsNamedFieldDecl, RsStructLiteralBody,
    RsStructLiteralField, RsValueArgumentList, RsValueParameter, RsValueParameterList,
};
use rover_syntax::red::{SyntaxElement, SyntaxToken};

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::{ListIntentionBase, RsElementBaseIntentionAction};

/// Puts every element of a list on its own line.
pub trait ChopListIntentionBase: ListIntentionBase {
    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<PsiNode<Self::List>> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: PsiNode<Self::List>) {
        todo!()
    }
}

macro_rules! impl_chop_list_intention {
    ($($name:ident),+ $(,)?) => {$(
        impl ChopListIntentionBase for $name {}

        impl RsElementBaseIntentionAction for $name {
            type Ctx = PsiNode<<$name as ListIntentionBase>::List>;

            fn text(&self) -> String {
                self.intention_text()
            }

            fn family_name(&self) -> String {
                self.intention_text()
            }

            fn attribute_macro_handling_strategy(&self) -> InvokeInside {
                InvokeInside::MacroCall
            }

            fn find_applicable_context(
                &self,
                db: &RoverDb,
                editor: &Editor,
                element: &SyntaxToken,
            ) -> Option<Self::Ctx> {
                ChopListIntentionBase::find_applicable_context(self, db, editor, element)
            }

            fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: Self::Ctx) {
                ChopListIntentionBase::invoke(self, ctx, applicable)
            }
        }
    )+};
}

impl_chop_list_intention!(
    ChopParameterListIntention,
    ChopArgumentListIntention,
    ChopFieldListIntention,
    ChopLiteralFieldListIntention,
    ChopVariantListIntention,
);

#[derive(Debug, Clone, Copy, Default)]
pub struct ChopParameterListIntention;

impl ListIntentionBase for ChopParameterListIntention {
    type List = RsValueParameterList;
    type Element = RsValueParameter;

    fn intention_text(&self) -> String {
        RsBundle::message("intention.name.put.parameters.on.separate.lines", &[])
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ChopArgumentListIntention;

impl ListIntentionBase for ChopArgumentListIntention {
    type List = RsValueArgumentList;
    type Element = RsExpr;

    fn intention_text(&self) -> String {
        RsBundle::message("intention.name.put.arguments.on.separate.lines", &[])
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ChopFieldListIntention;

impl ListIntentionBase for ChopFieldListIntention {
    type List = RsBlockFields;
    type Element = RsNamedFieldDecl;

    fn intention_text(&self) -> String {
        RsBundle::message("intention.name.put.fields.on.separate.lines", &[])
    }
}

/// Treats the `..` of a struct literal as one more element of the list.
#[derive(Debug, Clone, Copy, Default)]
pub struct ChopLiteralFieldListIntention;

impl ListIntentionBase for ChopLiteralFieldListIntention {
    type List = RsStructLiteralBody;
    type Element = RsStructLiteralField;

    fn intention_text(&self) -> String {
        RsBundle::message("intention.name.put.fields.on.separate.lines", &[])
    }

    fn get_elements(
        &self,
        db: &RoverDb,
        context: &PsiNode<RsStructLiteralBody>,
    ) -> Vec<SyntaxElement> {
        todo!()
    }

    fn get_end_element(
        &self,
        db: &RoverDb,
        ctx: &PsiNode<RsStructLiteralBody>,
        element: &SyntaxElement,
    ) -> SyntaxElement {
        todo!()
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ChopVariantListIntention;

impl ListIntentionBase for ChopVariantListIntention {
    type List = RsEnumBody;
    type Element = RsEnumVariant;

    fn intention_text(&self) -> String {
        RsBundle::message("intention.name.put.variants.on.separate.lines", &[])
    }
}
