//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddFormatStringFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsMacroCall;
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::action::{ActionContext, LocalQuickFix};

/// Adds a format string `"{} {}"` with a placeholder for each argument at
/// `format_string_position` of a format macro call.
#[derive(Debug, Clone)]
pub struct AddFormatStringFix {
    call: PsiNode<RsMacroCall>,
    format_string_position: usize,
}

impl AddFormatStringFix {
    pub fn new(call: PsiNode<RsMacroCall>, format_string_position: usize) -> AddFormatStringFix {
        AddFormatStringFix {
            call,
            format_string_position,
        }
    }
}

impl LocalQuickFix for AddFormatStringFix {
    fn name(&self) -> String {
        RsBundle::message("intention.name.add.format.string", &[])
    }

    fn family_name(&self) -> String {
        self.name()
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        let Some(call) = self.call.try_syntax_node(ctx.db) else {
            return;
        };
        let Some(format_macro_argument) = call.format_macro_argument() else {
            return;
        };
        let arguments: Vec<_> = format_macro_argument.format_macro_arg_list().collect();
        let existing_argument = arguments.get(self.format_string_position);
        let anchor: SyntaxElement = match existing_argument {
            Some(argument) => argument.syntax().clone().into(),
            None => {
                let closing = format_macro_argument
                    .rbrace()
                    .or_else(|| format_macro_argument.rbrack())
                    .or_else(|| format_macro_argument.rparen());
                match closing {
                    Some(closing) => closing.into(),
                    None => return,
                }
            }
        };

        let factory = RsPsiFactory::new();
        let placeholders = vec!["{}"; arguments.len().saturating_sub(self.format_string_position)];
        let format_string = format!("\"{}\"", placeholders.join(" "));
        let format_string_argument: SyntaxElement = factory
            .create_format_macro_arg(&format_string)
            .syntax()
            .clone()
            .into();
        let separator = || -> Vec<SyntaxElement> {
            vec![
                factory.create_comma().into(),
                factory.create_whitespace(" ").into(),
            ]
        };

        let mut new_elements = Vec::new();
        if self.format_string_position != 0 && existing_argument.is_none() {
            new_elements.extend(separator());
        }
        new_elements.push(format_string_argument);
        if existing_argument.is_some() {
            new_elements.extend(separator());
        }

        let mut editor = SyntaxEditor::new(call.syntax().clone());
        editor.insert_all_before(anchor, new_elements);
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot add a format string: {error}");
        }
    }
}
