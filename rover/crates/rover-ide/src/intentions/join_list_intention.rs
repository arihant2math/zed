//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/JoinListIntention.kt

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

/// Puts all elements of a list on one line.
pub trait JoinListIntentionBase: ListIntentionBase {
    /// What replaces the line break after the last element.
    fn prefix(&self) -> &'static str {
        ""
    }

    /// What replaces the line break before the first element.
    fn suffix(&self) -> &'static str {
        ""
    }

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

/// Replaces the whitespace `whitespace` with `replace_string`, deleting it if the replacement is
/// empty.
fn replace_whitespace(ctx: &mut ActionContext<'_>, whitespace: &SyntaxToken, replace_string: &str) {
    todo!()
}

macro_rules! impl_join_list_intention {
    ($($name:ident),+ $(,)?) => {$(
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
                JoinListIntentionBase::find_applicable_context(self, db, editor, element)
            }

            fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: Self::Ctx) {
                JoinListIntentionBase::invoke(self, ctx, applicable)
            }
        }
    )+};
}

impl_join_list_intention!(
    JoinParameterListIntention,
    JoinArgumentListIntention,
    JoinFieldListIntention,
    JoinLiteralFieldListIntention,
    JoinVariantListIntention,
);

#[derive(Debug, Clone, Copy, Default)]
pub struct JoinParameterListIntention;

impl ListIntentionBase for JoinParameterListIntention {
    type List = RsValueParameterList;
    type Element = RsValueParameter;

    fn intention_text(&self) -> String {
        RsBundle::message("intention.name.put.parameters.on.one.line", &[])
    }
}

impl JoinListIntentionBase for JoinParameterListIntention {}

#[derive(Debug, Clone, Copy, Default)]
pub struct JoinArgumentListIntention;

impl ListIntentionBase for JoinArgumentListIntention {
    type List = RsValueArgumentList;
    type Element = RsExpr;

    fn intention_text(&self) -> String {
        RsBundle::message("intention.name.put.arguments.on.one.line", &[])
    }
}

impl JoinListIntentionBase for JoinArgumentListIntention {}

#[derive(Debug, Clone, Copy, Default)]
pub struct JoinFieldListIntention;

impl ListIntentionBase for JoinFieldListIntention {
    type List = RsBlockFields;
    type Element = RsNamedFieldDecl;

    fn intention_text(&self) -> String {
        RsBundle::message("intention.name.put.fields.on.one.line", &[])
    }
}

impl JoinListIntentionBase for JoinFieldListIntention {
    fn prefix(&self) -> &'static str {
        " "
    }

    fn suffix(&self) -> &'static str {
        " "
    }
}

/// Treats the `..` of a struct literal as one more element of the list.
#[derive(Debug, Clone, Copy, Default)]
pub struct JoinLiteralFieldListIntention;

impl ListIntentionBase for JoinLiteralFieldListIntention {
    type List = RsStructLiteralBody;
    type Element = RsStructLiteralField;

    fn intention_text(&self) -> String {
        RsBundle::message("intention.name.put.fields.on.one.line", &[])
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

impl JoinListIntentionBase for JoinLiteralFieldListIntention {
    fn prefix(&self) -> &'static str {
        " "
    }

    fn suffix(&self) -> &'static str {
        " "
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct JoinVariantListIntention;

impl ListIntentionBase for JoinVariantListIntention {
    type List = RsEnumBody;
    type Element = RsEnumVariant;

    fn intention_text(&self) -> String {
        RsBundle::message("intention.name.put.variants.on.one.line", &[])
    }
}

impl JoinListIntentionBase for JoinVariantListIntention {
    fn prefix(&self) -> &'static str {
        " "
    }

    fn suffix(&self) -> &'static str {
        " "
    }
}
