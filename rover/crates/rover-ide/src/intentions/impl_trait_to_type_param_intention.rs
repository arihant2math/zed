//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/ImplTraitToTypeParamIntention.kt

use rover_base::bundle::RsBundle;
use rover_base::openapiext::Testmark;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::PsiElementSyntaxElementExt;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsFunction, RsTraitType, RsTypeReference, RsValueParameterList,
};
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::{Editor, HintPosition};
use crate::framework::editor_ext::EditorExt;
use crate::intentions::RsElementBaseIntentionAction;
use crate::utils::template::EditorExtExt;

const TYPE_PARAMETER_NAME: &str = "T";

/// Replaces an `impl Trait` parameter type with a new type parameter `T: Trait`.
#[derive(Debug, Clone, Copy, Default)]
pub struct ImplTraitToTypeParamIntention;

impl ImplTraitToTypeParamIntention {
    pub const OUTER_IMPL_TEST_MARK: Testmark =
        Testmark::new("ImplTraitToTypeParamIntention.OuterImplTestMark");
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ImplTraitToTypeParamIntentionContext {
    pub arg_type: PsiNode<RsTraitType>,
    pub fn_signature: PsiNode<RsFunction>,
}

impl RsElementBaseIntentionAction for ImplTraitToTypeParamIntention {
    type Ctx = ImplTraitToTypeParamIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.convert.impl.trait.to.type.parameter", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn find_applicable_context(
        &self,
        _db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<ImplTraitToTypeParamIntentionContext> {
        let trait_type = element.parent_ancestors().find_map(RsTraitType::cast)?;
        trait_type.impl_()?;
        let fn_parent = element
            .parent_ancestors()
            .find_map(RsValueParameterList::cast)?
            .syntax()
            .parent()
            .and_then(RsFunction::cast)?;
        Some(ImplTraitToTypeParamIntentionContext {
            arg_type: PsiNode::new(trait_type),
            fn_signature: PsiNode::new(fn_parent),
        })
    }

    fn invoke(
        &self,
        ctx: &mut ActionContext<'_>,
        applicable: ImplTraitToTypeParamIntentionContext,
    ) {
        let db = ctx.db;
        let (Some(arg_type), Some(fn_signature)) = (
            applicable.arg_type.try_syntax_node(db),
            applicable.fn_signature.try_syntax_node(db),
        ) else {
            return;
        };

        // can't convert outer `impl Trait` because inner one
        // will appear in type parameter constrains which is invalid
        if arg_type
            .syntax()
            .descendants()
            .skip(1)
            .filter_map(RsTraitType::cast)
            .any(|it| it.impl_().is_some())
        {
            Self::OUTER_IMPL_TEST_MARK.hit();
            if let Some(editor) = ctx.editor() {
                editor.show_error_hint_with_position(
                    RsBundle::message("hint.text.please.convert.innermost.impl.trait.first", &[]),
                    HintPosition::Under,
                );
            }
            return;
        }

        let factory = RsPsiFactory::new();
        let bounds = arg_type
            .polybound_list()
            .map(|bound| bound.syntax().text())
            .collect::<Vec<_>>()
            .join(" + ");
        let parameter_text = format!("{TYPE_PARAMETER_NAME}: {bounds}");
        let new_parameter_list = factory.create_type_parameter_list_string(&parameter_text);

        let mut syntax_editor = SyntaxEditor::new(fn_signature.syntax().clone());
        let mut inserted_len = TextSize::new(0);
        let parameter_offset;
        match fn_signature.type_parameter_list() {
            None => {
                let Some(identifier) = fn_signature.identifier() else {
                    return;
                };
                parameter_offset = identifier.text_range().end() + TextSize::new(1);
                inserted_len += new_parameter_list.syntax().text_range().len();
                syntax_editor.insert_after(identifier, new_parameter_list.syntax().clone());
            }
            Some(type_parameter_list) => {
                let const_parameter = type_parameter_list.const_parameter_list().next();
                let anchor = match &const_parameter {
                    Some(parameter) => SyntaxElement::Node(parameter.syntax().clone()),
                    None => match type_parameter_list.gt() {
                        Some(gt) => SyntaxElement::Token(gt),
                        None => return,
                    },
                };
                let Some(new_parameter) = new_parameter_list.type_parameter_list().next() else {
                    return;
                };
                let prev = anchor.get_prev_non_whitespace_sibling();
                let has_whitespace_before = anchor
                    .prev_sibling_or_token()
                    .is_some_and(|it| it.kind() == SyntaxKind::WHITE_SPACE.raw());

                let mut before_parameter = Vec::new();
                let mut offset_shift = TextSize::new(0);
                let after_lt = prev
                    .as_ref()
                    .is_none_or(|prev| prev.kind() == SyntaxKind::LT.raw());
                if !after_lt {
                    let after_comma = prev
                        .as_ref()
                        .is_some_and(|prev| prev.kind() == SyntaxKind::COMMA.raw());
                    if !after_comma {
                        let comma = SyntaxElement::Token(factory.create_comma());
                        offset_shift += comma.text_range().len();
                        match prev {
                            Some(prev) if has_whitespace_before => {
                                syntax_editor.insert_after(prev, comma)
                            }
                            _ => before_parameter.push(comma),
                        }
                    }
                    if !has_whitespace_before {
                        before_parameter.push(SyntaxElement::Token(factory.create_whitespace(" ")));
                    }
                }
                for element in &before_parameter {
                    offset_shift += element.text_range().len();
                }
                inserted_len += offset_shift;
                parameter_offset = anchor.text_range().start() + offset_shift;

                let new_parameter = SyntaxElement::Node(new_parameter.syntax().clone());
                inserted_len += new_parameter.text_range().len();
                before_parameter.push(new_parameter);
                if const_parameter.is_some() {
                    let comma = SyntaxElement::Token(factory.create_comma());
                    let whitespace = SyntaxElement::Token(factory.create_whitespace(" "));
                    inserted_len += comma.text_range().len() + whitespace.text_range().len();
                    before_parameter.push(comma);
                    before_parameter.push(whitespace);
                }
                syntax_editor.insert_all_before(anchor, before_parameter);
            }
        }

        let new_arg_start = arg_type.syntax().text_range().start() + inserted_len;
        let new_arg_type = factory.create_type(TYPE_PARAMETER_NAME);
        syntax_editor.replace(arg_type.syntax().clone(), new_arg_type.syntax().clone());
        let fn_start = fn_signature.syntax().text_range().start();

        if let Err(err) = ctx.add_syntax_edit(syntax_editor) {
            tracing::error!("failed to convert `impl Trait` to a type parameter: {err}");
            return;
        }
        let Some(file_id) = ctx.editor().map(|editor| editor.file_id()) else {
            return;
        };
        if let Err(err) = ctx.commit() {
            tracing::error!("failed to convert `impl Trait` to a type parameter: {err}");
            return;
        }

        let Some(root) = db.rust_syntax(file_id) else {
            return;
        };
        let Some(new_fn) = root
            .descendants()
            .filter_map(RsFunction::cast)
            .find(|function| function.syntax().text_range().start() == fn_start)
        else {
            return;
        };
        let Some(identifier) = new_fn
            .type_parameter_list()
            .into_iter()
            .flat_map(|list| list.type_parameter_list())
            .find(|parameter| parameter.syntax().text_range().start() == parameter_offset)
            .and_then(|parameter| parameter.identifier())
        else {
            return;
        };
        let new_arg_range = TextRange::at(new_arg_start, TextSize::of(TYPE_PARAMETER_NAME));
        let Some(new_arg_type) = new_fn
            .syntax()
            .descendants()
            .filter_map(RsTypeReference::cast)
            .find(|it| it.syntax().text_range() == new_arg_range)
        else {
            return;
        };

        let Some(editor) = ctx.editor() else {
            return;
        };
        let Some(mut template) = editor.new_template_builder(db, &PsiNode::new(new_fn)) else {
            return;
        };
        let variable =
            template.introduce_variable(db, &TokenElement(identifier), Some(TYPE_PARAMETER_NAME));
        variable.replace_element_with_variable(db, &mut template, &PsiNode::new(new_arg_type));
        template.with_expressions_highlighting();
        template.run_inline(db);
    }
}

/// A leaf standing for itself in a template: it is addressed by its parent node and its own range.
struct TokenElement(SyntaxToken);

impl PsiElement for TokenElement {
    fn psi(&self) -> PsiNode<RsNode> {
        let parent = self
            .0
            .parent()
            .expect("invariant: a token of a syntax tree has a parent");
        PsiNode::new(RsNode::from(parent))
    }

    fn text_range(&self) -> TextRange {
        self.0.text_range()
    }
}
