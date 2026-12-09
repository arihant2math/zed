//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/JoinListIntention.kt

use rover_base::bundle::RsBundle;
use rover_base::text::TextRange;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsBlockFields, RsEnumBody, RsEnumVariant, RsExpr, RsNamedFieldDecl, RsStructLiteralBody,
    RsStructLiteralField, RsValueArgumentList, RsValueParameter, RsValueParameterList,
};
use rover_syntax::red::{SyntaxElement, SyntaxToken};

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::list_intention_base::comma_after;
use crate::intentions::{ListIntentionBase, RsElementBaseIntentionAction};
use crate::utils::PsiModificationUtil;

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
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<PsiNode<Self::List>> {
        let list = self.list_context(db, element)?;
        let elements = self.get_elements(db, &list);
        let first = elements.first()?;
        let already_joined = !self.has_line_break_before(first)
            && !elements
                .iter()
                .any(|element| self.has_line_break_after(db, &list, element));
        if already_joined || self.has_eol_comment(&list.syntax(db)) {
            return None;
        }
        if !PsiModificationUtil::can_replace(db, &SyntaxElement::Node(list.syntax(db))) {
            return None;
        }
        Some(list)
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: PsiNode<Self::List>) {
        let db = ctx.db;
        let elements = self.get_elements(db, &applicable);
        let (Some(first), Some((last, others))) = (elements.first(), elements.split_last()) else {
            return;
        };

        let last = self.get_end_element(db, &applicable, last);
        if let Some(whitespace) = self.next_break(&last) {
            replace_whitespace(ctx, &whitespace, self.prefix());
        }
        for element in others.iter().rev() {
            if let Some(whitespace) = self.next_break(element) {
                replace_whitespace(ctx, &whitespace, " ");
            }
        }
        if let Some(whitespace) = self.prev_break(first) {
            replace_whitespace(ctx, &whitespace, self.suffix());
        }
    }
}

/// Replaces the whitespace `whitespace` with `replace_string`, deleting it if the replacement is
/// empty.
fn replace_whitespace(ctx: &mut ActionContext<'_>, whitespace: &SyntaxToken, replace_string: &str) {
    let Some(editor) = ctx.editor() else {
        return;
    };
    let range: TextRange = whitespace.text_range();
    let result = if replace_string.is_empty() {
        editor.delete_string(range)
    } else {
        editor.replace_string(range, replace_string)
    };
    if let Err(err) = result {
        tracing::error!("failed to join the list: {err}");
    }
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
        let body = context.syntax_node(db);
        body.struct_literal_field_list()
            .map(|field| SyntaxElement::Node(field.syntax().clone()))
            .chain(body.dotdot().map(SyntaxElement::Token))
            .collect()
    }

    fn get_end_element(
        &self,
        db: &RoverDb,
        ctx: &PsiNode<RsStructLiteralBody>,
        element: &SyntaxElement,
    ) -> SyntaxElement {
        let end_of =
            |element: &SyntaxElement| comma_after(element).unwrap_or_else(|| element.clone());
        if element.kind() == SyntaxKind::DOTDOT.raw() {
            return match ctx.syntax_node(db).expr() {
                Some(expr) => end_of(&SyntaxElement::Node(expr.syntax().clone())),
                None => element.clone(),
            };
        }
        end_of(element)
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
