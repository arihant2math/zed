//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/addFmtStringArgument/AddFmtStringArgumentIntention.kt

use parking_lot::Mutex;
use rover_base::bundle::RsBundle;
use rover_base::openapiext::is_unit_test_mode;
use rover_base::text::TextSize;
use rover_core::macros::MacroExpansionRsMacroCallExt;
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiNode};
use rover_core::psi::ext::{RsLitExprExt, RsMacroCallExt};
use rover_core::psi::rs_code_fragment::RsCodeFragment;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsLitExpr, RsMacroCall};
use rover_syntax::red::SyntaxToken;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::action::{
    ActionContext, InvokeInside, RsElementBaseIntentionAction, find_element_at,
};
use crate::framework::editor::Editor;
use crate::framework::editor_ext::EditorExt;
use crate::intentions::add_fmt_string_argument::RsAddFmtStringArgumentPopup;
use crate::intentions::util::macros::IntentionInMacroUtil;

const FORMAT_MACROS: &[&str] = &[
    "format",
    "write",
    "writeln",
    "print",
    "println",
    "eprint",
    "eprintln",
    "format_args",
];

/// The text of the expression code fragment the intention starts with; tests set it to the
/// argument they want to add, since they have no popup to type it into.
pub static CODE_FRAGMENT_TEXT: Mutex<String> = Mutex::new(String::new());

#[derive(Debug, Clone, Copy, Default)]
pub struct AddFmtStringArgumentIntention;

#[derive(Debug, Clone)]
pub struct Context {
    pub literal: PsiNode<RsLitExpr>,
    pub macro_call: PsiNode<RsMacroCall>,
}

impl RsElementBaseIntentionAction for AddFmtStringArgumentIntention {
    type Ctx = Context;

    fn text(&self) -> String {
        RsBundle::message("intention.name.add.format.string.argument", &[])
    }

    fn family_name(&self) -> String {
        RsElementBaseIntentionAction::text(self)
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroExpansion
    }

    fn function_like_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroExpansion
    }

    fn starts_in_write_action(&self) -> bool {
        false
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<Context> {
        if element.kind() != SyntaxKind::STRING_LITERAL.raw() {
            return None;
        }
        let literal = PsiNode::new(element.parent_ancestors().find_map(RsLitExpr::cast)?);

        // Caret must be inside a literal, not right before or right after it
        if !literal.contains_offset(db, editor.caret_offset()) {
            return None;
        }

        let macro_call = PsiNode::new(literal.syntax(db).ancestors().find_map(RsMacroCall::cast)?);
        if !macro_call.is_expr_or_stmt_context(db)
            || !FORMAT_MACROS.contains(&macro_call.macro_name(db).as_str())
        {
            return None;
        }

        Some(Context {
            literal,
            macro_call,
        })
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: Context) {
        let db = ctx.db;
        let Some(macro_call_expr) = applicable
            .macro_call
            .parent(db)
            .and_then(AnyRsElement::from_psi_node)
        else {
            return;
        };

        let Some(caret) = ctx.editor().map(|editor| editor.caret_offset()) else {
            return;
        };
        let literal = &applicable.literal;
        if !literal.contains_offset(db, caret) {
            return;
        }

        let Some(caret_offset_in_literal) = caret
            .raw()
            .checked_sub(literal.text_range().start().raw() + 1)
        else {
            return;
        };
        let caret_offset_in_literal = caret_offset_in_literal as usize;

        let literal_text = literal.text(db);
        let old_string = literal_text.trim_matches('"');
        let Some(old_string_until_caret) = old_string.get(..caret_offset_in_literal) else {
            return;
        };
        let placeholder_number = count_placeholders(old_string_until_caret);

        let code_fragment =
            RsCodeFragment::new_expression(&CODE_FRAGMENT_TEXT.lock(), macro_call_expr, None);

        let code_fragment = if is_unit_test_mode() {
            code_fragment
        } else if let (Some(editor), Some(ui)) = (ctx.editor.as_deref_mut(), ctx.ui.as_deref_mut())
        {
            match RsAddFmtStringArgumentPopup::show(db, editor, ui, &code_fragment) {
                Some(code_fragment) => code_fragment,
                None => return,
            }
        } else {
            code_fragment
        };
        self.add_fmt_string_argument(
            ctx,
            &applicable,
            &code_fragment,
            caret_offset_in_literal,
            placeholder_number,
        );
    }
}

impl AddFmtStringArgumentIntention {
    fn add_fmt_string_argument(
        &self,
        ctx: &mut ActionContext<'_>,
        context: &Context,
        code_fragment: &RsCodeFragment,
        caret_offset_in_literal: usize,
        placeholder_number: usize,
    ) {
        let db = ctx.db;
        let macro_call = &context.macro_call;
        let Some(argument) = macro_call.syntax_node(db).format_macro_argument() else {
            return;
        };
        let arguments: Vec<_> = argument.format_macro_arg_list().collect();

        let new_placeholder = "{}";
        let literal_text = context.literal.text(db);
        let old_string = literal_text.trim_matches('"');
        let (Some(prefix), Some(suffix)) = (
            old_string.get(..caret_offset_in_literal),
            old_string.get(caret_offset_in_literal..),
        ) else {
            return;
        };
        let new_string = format!("\"{prefix}{new_placeholder}{suffix}\"");
        let Some(new_argument) = code_fragment.expr().map(|expr| expr.text(db)) else {
            return;
        };

        let new_args = if arguments.len() == 1 {
            // e.g. `println!("x = <caret>")`
            vec![new_string, new_argument]
        } else {
            // e.g. `println!("x = {}, y = <caret>", x)` or `write!(f, "x = {}, y = <caret>", x)`
            let literal = context.literal.syntax(db);
            let Some(literal_position) = arguments.iter().position(|argument| {
                argument
                    .expr()
                    .is_some_and(|expr| *expr.syntax() == literal)
            }) else {
                return;
            };
            let text = |argument: &rover_syntax::generated::nodes::RsFormatMacroArg| {
                argument.syntax().text()
            };
            let mut new_args: Vec<String> =
                arguments[..literal_position].iter().map(text).collect();
            new_args.push(new_string);
            let args_after_literal = &arguments[literal_position + 1..];
            let split = placeholder_number.min(args_after_literal.len());
            new_args.extend(args_after_literal[..split].iter().map(text));
            new_args.push(new_argument);
            new_args.extend(args_after_literal[split..].iter().map(text));
            new_args
        };
        let Some(braces) = macro_call.braces_kind(db) else {
            return;
        };
        let new_macro_call = RsPsiFactory::new().create_macro_call_with_arguments(
            macro_call.expansion_context(db),
            braces,
            &macro_call.macro_name(db),
            &new_args.iter().map(String::as_str).collect::<Vec<_>>(),
        );

        let old_macro_call = macro_call.syntax(db);
        let start = old_macro_call.text_range().start();
        let mut syntax_editor = SyntaxEditor::new(old_macro_call.root());

        if let Some(editor) = ctx.editor() {
            IntentionInMacroUtil::finish_action_in_macro_expansion_copy_editor(db, editor);
        }
        syntax_editor.replace(old_macro_call, new_macro_call.syntax().clone());
        if let Err(error) = ctx
            .add_syntax_edit(syntax_editor)
            .and_then(|()| ctx.commit())
        {
            tracing::error!("cannot add a format string argument: {error}");
            return;
        }

        let Some(editor) = ctx.editor.as_deref_mut() else {
            return;
        };
        let caret = editor.caret_offset() + TextSize::of(new_placeholder);
        let inserted = db
            .rust_syntax(editor.file_id())
            .and_then(|root| find_element_at(&root, start))
            .and_then(|token| token.parent_ancestors().find_map(RsMacroCall::cast))
            .map(PsiNode::new);
        match inserted {
            Some(inserted) => editor.move_caret_to_offset_with_context(db, &inserted, caret),
            None => editor.move_caret_to_offset(caret),
        }
    }
}

/// The number of `{}` and `{:spec}` placeholders in `text`.
fn count_placeholders(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut count = 0;
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] != b'{' {
            index += 1;
            continue;
        }
        let mut end = index + 1;
        if bytes.get(end) == Some(&b':') {
            end += 1;
            while bytes.get(end).is_some_and(|byte| {
                byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b',' | b'?')
            }) {
                end += 1;
            }
        }
        if bytes.get(end) == Some(&b'}') {
            count += 1;
            index = end + 1;
        } else {
            index += 1;
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::count_placeholders;

    #[test]
    fn placeholders() {
        assert_eq!(count_placeholders(""), 0);
        assert_eq!(count_placeholders("a = {}, b = {:?}, c = {:.3}"), 3);
        assert_eq!(count_placeholders("{{}} {x} {:>5}"), 1);
        assert_eq!(count_placeholders("{:"), 0);
    }
}
