//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/template/postfix/PrintlnPostfixTemplate.kt

use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    PsiElementExt, PsiElementSyntaxElementExt, RsExprExt, RsGenericDeclarationExt,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::KnownItemsRsElementExt;
use rover_core::types::extensions::ExtensionsRsExprExt;
use rover_core::types::{BoundElement, ExtensionsRsElementExt, TraitRef};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsBinaryExpr, RsBlock, RsExpr, RsLetDecl, RsLitExpr, RsMatchArm, RsMatchBody, RsPat, RsStmt,
    RsTraitItem,
};
use rover_syntax::literal::{RsLitExprExt as _, RsLiteralKindKind};
use rover_syntax::parser::parse_file;
use rover_syntax::red::SyntaxElement;
use rover_syntax::text_edit::{Indel, TextEdit, TextEditError};

use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use crate::framework::{ActionContext, CommonCodeStyleSettings, Editor, format_ranges};
use crate::template::postfix::{
    PostfixTemplateExpressionSelector, PostfixTemplateWithExpressionSelector, RsExprParentsSelector,
};

/// `println!("{:?}", expr);` (or another printing macro) for expressions implementing `Debug`
/// or `Display` whose value is not ignored.
pub struct PrintlnPostfixTemplate {
    macro_name: String,
    example: String,
    selector: RsExprParentsSelector,
}

impl PrintlnPostfixTemplate {
    pub fn new(macro_name: &str) -> PrintlnPostfixTemplate {
        PrintlnPostfixTemplate {
            macro_name: macro_name.to_owned(),
            example: format!("{macro_name}!(\"{{:?}}\", expr);"),
            selector: RsExprParentsSelector::new(|db, expr| {
                is_not_ignored(db, expr) && (is_debug(db, expr) || is_display(db, expr))
            }),
        }
    }

    /// Adds the macro after the statement containing `element`, or surrounds `element` with a
    /// block if it is the body of a match arm.
    fn add_macro_next_to_element(
        &self,
        ctx: &mut ActionContext<'_>,
        macro_: &str,
        element: &PsiNode<RsNode>,
        psi_factory: &RsPsiFactory,
    ) {
        let db = ctx.db;
        let Some((child, container)) = closest_container_ancestor(db, element) else {
            return;
        };
        if RsMatchArm::can_cast(container.raw_kind()) {
            self.surround_with_block_expression(ctx, macro_, &child, psi_factory);
            return;
        }

        let next = SyntaxElement::Node(child.syntax(db)).get_next_non_comment_sibling();
        let offset = next
            .as_ref()
            .map_or(child.text_range().end(), |it| it.text_range().start());
        let format_start = next
            .and_then(|it| it.prev_sibling_or_token())
            .filter(|it| it.kind() == SyntaxKind::WHITE_SPACE.raw())
            .map_or(offset, |it| it.text_range().start());
        let Some(editor) = ctx.editor() else {
            return;
        };
        if let Err(error) = editor.insert_string(offset, &format!("{macro_}\n")) {
            tracing::error!("cannot add the `{}` macro: {error}", self.macro_name);
            return;
        }
        let macro_end = offset + TextSize::of(macro_);
        editor.move_caret_to_offset(macro_end);
        reformat(
            editor,
            TextRange::new(format_start, macro_end + TextSize::new(1)),
        );
    }

    /// Replaces `original_expression` with a block of the macro followed by the expression.
    fn surround_with_block_expression(
        &self,
        ctx: &mut ActionContext<'_>,
        macro_: &str,
        original_expression: &PsiNode<RsNode>,
        psi_factory: &RsPsiFactory,
    ) {
        let db = ctx.db;
        let new_block =
            psi_factory.create_block_expr(&format!("{macro_}\n{}", original_expression.text(db)));
        let block_text = new_block.syntax().text();
        let block_start = new_block.syntax().text_range().start();
        let first_child_end = new_block
            .block()
            .and_then(|block| block.syntax().first_child())
            .map(|child| child.text_range().end() - block_start);

        let range = original_expression.text_range();
        let Some(editor) = ctx.editor() else {
            return;
        };
        if let Err(error) = editor.replace_string(range, &block_text) {
            tracing::error!("cannot surround the expression with a block: {error}");
            return;
        }
        if let Some(first_child_end) = first_child_end {
            editor.move_caret_to_offset(range.start() + first_child_end);
        }
        reformat(
            editor,
            TextRange::at(range.start(), TextSize::of(&block_text)),
        );
    }
}

impl Default for PrintlnPostfixTemplate {
    fn default() -> PrintlnPostfixTemplate {
        PrintlnPostfixTemplate::new("println")
    }
}

impl PostfixTemplateWithExpressionSelector for PrintlnPostfixTemplate {
    fn presentable_name(&self) -> &str {
        &self.macro_name
    }

    fn example(&self) -> &str {
        &self.example
    }

    fn selector(&self) -> &dyn PostfixTemplateExpressionSelector {
        &self.selector
    }

    /// Prints the bound pattern after a `let`, the arm value in a match arm, the operand of a
    /// binary expression after its statement, or wraps the expression otherwise.
    fn expand_for_choose_expression(
        &self,
        ctx: &mut ActionContext<'_>,
        expression: &PsiNode<RsNode>,
    ) {
        let db = ctx.db;
        let Some(expression) = expression.cast::<RsExpr>() else {
            return;
        };

        let psi_factory = RsPsiFactory::new();
        let macro_creator = MacroCreator::new(&self.macro_name, Fmt::from_expr(db, &expression));
        let parent = expression.parent(db);
        match parent.as_ref().map(PsiElement::kind) {
            Some(SyntaxKind::LET_DECL) => {
                let Some(parent) = parent else {
                    return;
                };
                let Some(let_decl) = parent.cast::<RsLetDecl>().map(|it| it.syntax_node(db)) else {
                    return;
                };
                let Some(expression_text) = let_decl.pat().map(|pat| pat.syntax().text()) else {
                    return;
                };
                self.add_macro_next_to_element(
                    ctx,
                    &macro_creator.create_macro(&expression_text, true),
                    &parent,
                    &psi_factory,
                );
                if let_decl.semicolon().is_none()
                    && let Some(editor) = ctx.editor()
                    && let Err(error) = editor.insert_string(parent.text_range().end(), ";")
                {
                    tracing::error!("cannot add the semicolon to the `let` statement: {error}");
                }
            }
            Some(SyntaxKind::MATCH_ARM) => {
                let Some(parent) = parent else {
                    return;
                };
                let Some(match_body) = parent.ancestor_strict::<PsiNode<RsMatchBody>>(db) else {
                    return;
                };
                if contains_unit_arm(db, &match_body) {
                    let Some(macro_end) = macro_creator.replace_with_macro(ctx, &expression) else {
                        return;
                    };
                    let has_comma = parent
                        .cast::<RsMatchArm>()
                        .is_some_and(|arm| arm.syntax_node(db).comma().is_some());
                    let Some(editor) = ctx.editor() else {
                        return;
                    };
                    let mut caret_offset = macro_end;
                    if !has_comma {
                        if let Err(error) = editor.insert_string(macro_end, ",") {
                            tracing::error!("cannot add the comma to the match arm: {error}");
                            return;
                        }
                        caret_offset += TextSize::new(1);
                    }
                    editor.move_caret_to_offset(caret_offset);
                    reformat(
                        editor,
                        TextRange::new(expression.text_range().start(), caret_offset),
                    );
                } else {
                    self.surround_with_block_expression(
                        ctx,
                        &macro_creator.create_macro(&expression.text(db), true),
                        &expression.upcast(),
                        &psi_factory,
                    );
                }
            }
            Some(SyntaxKind::BINARY_EXPR) => {
                let Some(parent) = parent else {
                    return;
                };
                self.add_macro_next_to_element(
                    ctx,
                    &macro_creator.create_macro(&expression.text(db), true),
                    &parent,
                    &psi_factory,
                );
            }
            _ => {
                let Some(macro_end) = macro_creator.replace_with_macro(ctx, &expression) else {
                    return;
                };
                let Some(editor) = ctx.editor() else {
                    return;
                };
                editor.move_caret_to_offset(macro_end);
                reformat(
                    editor,
                    TextRange::new(expression.text_range().start(), macro_end),
                );
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Fmt {
    None,
    Display,
    Debug,
}

impl Fmt {
    fn text(self) -> &'static str {
        match self {
            Fmt::None => "",
            Fmt::Display => "{}",
            Fmt::Debug => "{:?}",
        }
    }

    /// No format string for non-byte string literals, `{}` for `Display` types, `{:?}` otherwise.
    fn from_expr(db: &RoverDb, expr: &PsiNode<RsExpr>) -> Fmt {
        let kind = expr
            .cast::<RsLitExpr>()
            .and_then(|literal| literal.syntax_node(db).kind());
        if matches!(
            kind.map(|it| it.kind),
            Some(RsLiteralKindKind::String { is_byte: false, .. })
        ) {
            Fmt::None
        } else if is_display(db, expr) {
            Fmt::Display
        } else {
            Fmt::Debug
        }
    }
}

struct MacroCreator {
    macro_start: String,
    fmt: Fmt,
}

impl MacroCreator {
    fn new(macro_name: &str, fmt: Fmt) -> MacroCreator {
        MacroCreator {
            macro_start: format!("{macro_name}!("),
            fmt,
        }
    }

    /// The text of the macro call, with the semicolon of the statement if requested.
    fn create_macro(&self, expression_text: &str, add_trailing_semicolon: bool) -> String {
        let mut text = if self.fmt == Fmt::None {
            format!("{}{expression_text})", self.macro_start)
        } else {
            format!(
                "{}\"{}\", {expression_text})",
                self.macro_start,
                self.fmt.text()
            )
        };
        if add_trailing_semicolon {
            text.push(';');
        }
        text
    }

    /// Replaces `expression` with the macro and returns the end offset of the inserted macro.
    fn replace_with_macro(
        &self,
        ctx: &mut ActionContext<'_>,
        expression: &PsiNode<RsExpr>,
    ) -> Option<TextSize> {
        let db = ctx.db;
        let text = self.create_macro(&expression.text(db), expression.is_tail_expr(db));
        let range = expression.text_range();
        let editor = ctx.editor()?;
        if let Err(error) = editor.replace_string(range, &text) {
            tracing::error!("cannot replace the expression with the macro: {error}");
            return None;
        }
        Some(range.start() + TextSize::of(&text))
    }
}

/// The nearest ancestor pair `(child, parent)` whose parent is a block or a match arm.
fn closest_container_ancestor(
    db: &RoverDb,
    element: &PsiNode<RsNode>,
) -> Option<(PsiNode<RsNode>, PsiNode<RsNode>)> {
    element.ancestor_pairs(db).find(|(_, parent)| {
        RsBlock::can_cast(parent.raw_kind()) || RsMatchArm::can_cast(parent.raw_kind())
    })
}

fn contains_unit_arm(db: &RoverDb, match_body: &PsiNode<RsMatchBody>) -> bool {
    match_body.syntax_node(db).match_arm_list().any(|arm| {
        arm.expr()
            .is_some_and(|expr| PsiNode::new(expr).type_(db).is_unit())
    })
}

/// Whether the value of `expr` is used: it is not bound to `_` and is a statement, a block
/// tail, a match arm body or an operand of a binary expression.
fn is_not_ignored(db: &RoverDb, expr: &PsiNode<RsExpr>) -> bool {
    let Some(parent) = expr.parent(db) else {
        return false;
    };
    if let Some(let_decl) = parent.cast::<RsLetDecl>() {
        return !matches!(let_decl.syntax_node(db).pat(), Some(RsPat::PatWild(_)));
    }
    let kind = parent.raw_kind();
    RsMatchArm::can_cast(kind)
        || RsStmt::can_cast(kind)
        || RsBlock::can_cast(kind)
        || RsBinaryExpr::can_cast(kind)
}

fn is_debug(db: &RoverDb, expr: &PsiNode<RsExpr>) -> bool {
    expr.known_items(db)
        .debug(db)
        .is_some_and(|debug| can_select_with_deref(db, expr, debug.with_subst(db, &[])))
}

fn is_display(db: &RoverDb, expr: &PsiNode<RsExpr>) -> bool {
    expr.known_items(db)
        .display(db)
        .is_some_and(|display| can_select_with_deref(db, expr, display.with_subst(db, &[])))
}

fn can_select_with_deref(
    db: &RoverDb,
    expr: &PsiNode<RsExpr>,
    trait_: BoundElement<PsiNode<RsTraitItem>>,
) -> bool {
    expr.impl_lookup(db)
        .can_select_with_deref(&TraitRef::new(expr.type_(db), trait_), 0)
}

/// Reformats the whitespace touching `range`, applying only the characters that change so that
/// the caret and the markers inside the whitespace survive.
pub(crate) fn reformat_editor_range(
    editor: &mut Editor,
    range: TextRange,
) -> Result<(), TextEditError> {
    let settings = CodeStyleSettings::new(
        CommonCodeStyleSettings::default(),
        RsCodeStyleSettings::default(),
    );
    let root = parse_file(editor.text(), editor.file_id()).syntax_node();
    let model = RsFormattingModelBuilder.create_model(&root, &settings);
    let edit = format_ranges(&*model, editor.text(), &[range], settings.common_settings());
    let text = editor.text();
    let mut builder = TextEdit::builder();
    for indel in edit.iter() {
        let (delete, insert) = minimize_indel(&text[indel.delete], indel);
        builder.replace(delete, insert);
    }
    editor.apply_edit(&builder.finish()?)
}

fn reformat(editor: &mut Editor, range: TextRange) {
    if let Err(error) = reformat_editor_range(editor, range) {
        tracing::error!("cannot reformat the expanded template: {error}");
    }
}

/// `indel` without the common prefix and suffix of the replaced and the inserted text.
fn minimize_indel(old: &str, indel: &Indel) -> (TextRange, String) {
    let new = indel.insert.as_str();
    let prefix = old
        .chars()
        .zip(new.chars())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum::<usize>();
    let suffix = old[prefix..]
        .chars()
        .rev()
        .zip(new[prefix..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum::<usize>();
    let start = indel.delete.start() + TextSize::of(&old[..prefix]);
    let deleted = TextRange::new(
        start,
        start + TextSize::of(&old[prefix..old.len() - suffix]),
    );
    (deleted, new[prefix..new.len() - suffix].to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_macro_text() {
        let creator = MacroCreator::new("println", Fmt::Display);
        assert_eq!(creator.create_macro("x", true), "println!(\"{}\", x);");
        let creator = MacroCreator::new("eprintln", Fmt::Debug);
        assert_eq!(creator.create_macro("x", false), "eprintln!(\"{:?}\", x)");
        let creator = MacroCreator::new("print", Fmt::None);
        assert_eq!(creator.create_macro("\"s\"", true), "print!(\"s\");");
    }

    #[test]
    fn minimal_indel() {
        let indel = Indel::replace(TextRange::new(3.into(), 9.into()), "\n    \n");
        let (range, text) = minimize_indel("\n     \n", &indel);
        assert_eq!(range, TextRange::new(8.into(), 9.into()));
        assert_eq!(text, "");
    }
}
