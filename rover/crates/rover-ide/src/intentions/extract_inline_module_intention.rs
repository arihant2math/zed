//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/ExtractInlineModuleIntention.kt

use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::openapiext::Testmark;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{RsModDeclItemExt, RsNamedElement};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsModDeclItem, RsModItem, RsVis};
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::text_edit::TextEdit;

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;
use crate::utils::PsiModificationUtil;

/// Moves the contents of an inline module `mod foo { ... }` into the file of the module and
/// replaces it with the declaration `mod foo;`.
#[derive(Debug, Clone, Copy, Default)]
pub struct ExtractInlineModuleIntention;

impl RsElementBaseIntentionAction for ExtractInlineModuleIntention {
    type Ctx = PsiNode<RsModItem>;

    fn text(&self) -> String {
        RsBundle::message("intention.name.extract.inline.module", &[])
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.extract.inline.module.structure", &[])
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<PsiNode<RsModItem>> {
        let mod_ = element.parent_ancestors().find_map(RsModItem::cast)?;
        let in_vis = mod_.syntax().children().filter_map(RsVis::cast).any(|vis| {
            element
                .parent_ancestors()
                .any(|ancestor| ancestor == *vis.syntax())
        });
        if mod_.mod_().as_ref() != Some(element)
            && mod_.identifier().as_ref() != Some(element)
            && !in_vis
        {
            return None;
        }
        if !PsiModificationUtil::can_replace(db, &SyntaxElement::Node(mod_.syntax().clone())) {
            return None;
        }
        Some(PsiNode::new(mod_))
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: PsiNode<RsModItem>) {
        let db = ctx.db;
        let Some(mod_name) = applicable.name(db) else {
            return;
        };
        let Some(file_id) = applicable.file_id() else {
            return;
        };
        let mod_item = applicable.syntax_node(db);
        let (Some(mod_keyword), Some(lbrace), Some(rbrace)) =
            (mod_item.mod_(), mod_item.lbrace(), mod_item.rbrace())
        else {
            return;
        };
        let mod_range = mod_item.syntax().text_range();
        let mod_text = mod_item.syntax().text().to_string();
        let slice = |range: TextRange| {
            let start = usize::from(range.start() - mod_range.start());
            let end = usize::from(range.end() - mod_range.start());
            &mod_text[start..end]
        };

        let prefix = slice(TextRange::new(
            mod_range.start(),
            mod_keyword.text_range().start(),
        ));
        if !prefix.is_empty() {
            Testmarks::COPY_ATTRS.hit();
        }
        let decl = RsPsiFactory::new().create_mod_decl_item(&mod_name);
        let decl_text = format!("{prefix}{}", decl.syntax().text());
        let body = slice(TextRange::new(
            lbrace.text_range().end(),
            rbrace.text_range().start(),
        ));
        let body = dedent(body);

        if let Err(error) = ctx
            .transaction
            .add_file_edit(
                file_id,
                TextEdit::insert(mod_range.start(), decl_text.as_str()),
            )
            .map_err(Into::into)
            .and_then(|()| ctx.commit())
        {
            tracing::error!("cannot add the module declaration: {error}");
            return;
        }

        let decl_offset = mod_range.start() + TextSize::of(prefix);
        let Some(decl) = find_mod_decl(db, file_id, decl_offset) else {
            return;
        };
        let Some(mod_file) = decl.get_or_create_module_file(db) else {
            return;
        };

        if !body.is_empty() {
            let existing = db.file_text(mod_file).unwrap_or_default();
            let edit = if existing.is_empty() {
                TextEdit::insert(TextSize::ZERO, body)
            } else {
                let separator = if existing.ends_with('\n') {
                    "\n"
                } else {
                    "\n\n"
                };
                TextEdit::insert(TextSize::of(&*existing), format!("{separator}{body}"))
            };
            if let Err(error) = ctx.transaction.add_file_edit(mod_file, edit) {
                tracing::error!("cannot move the module contents: {error}");
                return;
            }
        }

        let shift = TextSize::of(decl_text.as_str());
        let inline_mod = TextRange::new(mod_range.start() + shift, mod_range.end() + shift);
        if let Err(error) = ctx
            .transaction
            .add_file_edit(file_id, TextEdit::delete(inline_mod))
        {
            tracing::error!("cannot remove the inline module: {error}");
        }
    }
}

fn find_mod_decl(
    db: &RoverDb,
    file_id: FileId,
    offset: TextSize,
) -> Option<PsiNode<RsModDeclItem>> {
    let token = db
        .rust_syntax(file_id)?
        .token_at_offset(offset)
        .right_biased()?;
    let decl = RsModDeclItem::cast(token.parent()?)?;
    Some(PsiNode::new(decl))
}

/// The module body as the contents of a file: without the surrounding blank lines and the
/// indentation of the module.
fn dedent(body: &str) -> String {
    let lines: Vec<&str> = body.lines().collect();
    let is_blank = |line: &&str| line.trim().is_empty();
    let Some(first) = lines.iter().position(|line| !is_blank(line)) else {
        return String::new();
    };
    let last = lines
        .iter()
        .rposition(|line| !is_blank(line))
        .expect("invariant: there is a non-blank line");
    let lines = &lines[first..=last];
    let indent = lines
        .iter()
        .filter(|line| !is_blank(line))
        .map(|line| line.len() - line.trim_start_matches([' ', '\t']).len())
        .min()
        .unwrap_or(0);
    let mut result = String::new();
    for line in lines {
        if !is_blank(line) {
            result.push_str(&line[indent..]);
        }
        result.push('\n');
    }
    result
}

#[derive(Debug, Clone, Copy)]
pub struct Testmarks;

impl Testmarks {
    pub const COPY_ATTRS: Testmark = Testmark::new("ExtractInlineModuleIntention.CopyAttrs");
}

#[cfg(test)]
mod tests {
    use super::dedent;

    #[test]
    fn dedent_strips_surrounding_blank_lines_and_indentation() {
        assert_eq!(
            dedent("\n    // function\n    fn a() {}\n\n    fn b() {\n        1\n    }\n"),
            "// function\nfn a() {}\n\nfn b() {\n    1\n}\n"
        );
    }

    #[test]
    fn dedent_of_blank_body_is_empty() {
        assert_eq!(dedent("\n  \n"), "");
    }
}
