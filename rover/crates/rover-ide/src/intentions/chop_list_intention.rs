//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/ChopListIntention.kt

use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::PsiElementSyntaxElementExt;
use rover_db::RoverDb;
use rover_db::edit::PsiTransactionError;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsBlockFields, RsEnumBody, RsEnumVariant, RsExpr, RsNamedFieldDecl, RsStructLiteralBody,
    RsStructLiteralField, RsValueArgumentList, RsValueParameter, RsValueParameterList,
};
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::text_edit::TextEdit;

use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use crate::framework::action::{ActionContext, InvokeInside, find_element_at};
use crate::framework::editor::Editor;
use crate::framework::{CommonCodeStyleSettings, format_ranges};
use crate::intentions::{ListIntentionBase, RsElementBaseIntentionAction};
use crate::utils::PsiModificationUtil;

/// Puts every element of a list on its own line.
pub trait ChopListIntentionBase: ListIntentionBase {
    fn find_applicable_context(
        &self,
        db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<PsiNode<Self::List>> {
        let list = self.list_context(db, element)?;
        let elements = self.get_elements(db, &list);
        let (_, init) = elements.split_last()?;
        if init.is_empty()
            || init
                .iter()
                .all(|it| self.has_line_break_after(db, &list, it))
        {
            return None;
        }
        if !PsiModificationUtil::can_replace(db, &SyntaxElement::Node(list.syntax(db))) {
            return None;
        }
        Some(list)
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: PsiNode<Self::List>) {
        let db = ctx.db;
        let Some(file_id) = applicable.file_id() else {
            return;
        };
        let start_offset = applicable.text_range().start();

        let elements = self.get_elements(db, &applicable);
        let Some(last) = elements.last() else {
            return;
        };
        let mut builder = TextEdit::builder();
        if !self.has_line_break_after(db, &applicable, last) {
            builder.insert(
                self.get_end_element(db, &applicable, last)
                    .text_range()
                    .end(),
                "\n",
            );
        }
        for element in &elements {
            if !self.has_line_break_before(element) {
                builder.insert(element.text_range().start(), "\n");
            }
        }
        let edit = match builder.finish() {
            Ok(edit) => edit,
            Err(error) => {
                tracing::error!("cannot put list elements on separate lines: {error}");
                return;
            }
        };
        let applied = match ctx.editor() {
            Some(editor) => editor.apply_edit(&edit).map_err(PsiTransactionError::from),
            None => ctx
                .transaction
                .add_file_edit(file_id, edit)
                .map_err(PsiTransactionError::from),
        };
        if let Err(error) = applied.and_then(|()| ctx.commit()) {
            tracing::error!("cannot put list elements on separate lines: {error}");
            return;
        }

        let Some(root) = db.rust_syntax(file_id) else {
            return;
        };
        let Some(list) =
            find_element_at(&root, start_offset).and_then(|token| self.list_context(db, &token))
        else {
            return;
        };
        if let Err(error) = adjust_line_indent(ctx, file_id, list.text_range()) {
            tracing::error!("cannot adjust the indent of the list: {error}");
        }
    }
}

/// Reformats the indentation of the lines inside `range`, leaving other whitespace alone.
fn adjust_line_indent(
    ctx: &mut ActionContext<'_>,
    file_id: FileId,
    range: TextRange,
) -> Result<(), PsiTransactionError> {
    let db = ctx.db;
    let (Some(root), Some(text)) = (db.rust_syntax(file_id), db.file_text(file_id)) else {
        return Ok(());
    };
    let settings = CodeStyleSettings::new(
        CommonCodeStyleSettings::default(),
        RsCodeStyleSettings::default(),
    );
    let model = RsFormattingModelBuilder.create_model(&root, &settings);
    let formatting = format_ranges(&*model, &text, &[range], settings.common_settings());
    let mut builder = TextEdit::builder();
    for indel in formatting.iter() {
        if !range.contains_range(indel.delete) {
            continue;
        }
        let old = &text[indel.delete];
        let (Some(old_break), Some(new_break)) = (old.rfind('\n'), indel.insert.rfind('\n')) else {
            continue;
        };
        let old_indent = &old[old_break + 1..];
        let new_indent = &indel.insert[new_break + 1..];
        if old_indent != new_indent {
            let start = indel.delete.end() - TextSize::of(old_indent);
            builder.replace(TextRange::new(start, indel.delete.end()), new_indent);
        }
    }
    ctx.transaction.add_file_edit(file_id, builder.finish()?)?;
    ctx.commit()
}

/// The comma following `element`, skipping comments, or `element` itself.
fn end_element(element: &SyntaxElement) -> SyntaxElement {
    element
        .get_next_non_comment_sibling()
        .filter(|next| next.kind() == SyntaxKind::COMMA.raw())
        .unwrap_or_else(|| element.clone())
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
        if element.kind() != SyntaxKind::DOTDOT.raw() {
            return end_element(element);
        }
        match ctx.syntax_node(db).expr() {
            Some(expr) => end_element(&SyntaxElement::Node(expr.syntax().clone())),
            None => element.clone(),
        }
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
