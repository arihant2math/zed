//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/JoinWildcardsIntention.kt

use rover_base::bundle::RsBundle;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsPat, RsPatWild};
use rover_syntax::red::{SyntaxElement, SyntaxToken};

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;
use crate::utils::PsiModificationUtil;

/// Replaces successive `_` patterns in a tuple, tuple struct or slice pattern with `..`.
#[derive(Debug, Clone, Copy, Default)]
pub struct JoinWildcardsIntention;

impl RsElementBaseIntentionAction for JoinWildcardsIntention {
    type Ctx = Vec<PsiNode<RsPatWild>>;

    fn text(&self) -> String {
        self.family_name()
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.replace.successive.with", &[])
    }

    fn text_for(&self, ctx: &Vec<PsiNode<RsPatWild>>) -> String {
        if ctx.len() == 1 {
            RsBundle::message("intention.name.replace.with", &[])
        } else {
            self.family_name()
        }
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<Vec<PsiNode<RsPatWild>>> {
        let mut pat_under_caret = element.parent_ancestors().find_map(RsPat::cast)?;
        if let RsPat::PatWild(wild) = &pat_under_caret {
            pat_under_caret = wild.syntax().ancestors().skip(1).find_map(RsPat::cast)?;
        }
        let pat_list: Vec<RsPat> = match &pat_under_caret {
            RsPat::PatTup(pat) => pat.pat_list().collect(),
            RsPat::PatTupleStruct(pat) => pat.pat_list().collect(),
            RsPat::PatSlice(pat) => pat.pat_list().collect(),
            // `RsOrPat` also allows multiple `_` wildcards, but not `..`
            _ => return None,
        };

        if pat_list.iter().any(|pat| matches!(pat, RsPat::PatRest(_))) {
            return None;
        }

        let mut wildcards: Vec<RsPatWild> = Vec::new();
        for pat in pat_list.into_iter().map(Some).chain([None]) {
            if let Some(RsPat::PatWild(wild)) = pat {
                wildcards.push(wild);
                continue;
            }
            if let (Some(first), Some(last)) = (wildcards.first(), wildcards.last()) {
                let range = TextRange::new(
                    first.syntax().text_range().start(),
                    last.syntax().text_range().end(),
                );
                if range.contains(element.text_range().start()) {
                    let elements: Vec<_> = wildcards
                        .iter()
                        .map(|wild| SyntaxElement::Node(wild.syntax().clone()))
                        .collect();
                    if !PsiModificationUtil::can_replace_all(db, &elements) {
                        return None;
                    }
                    return Some(wildcards.into_iter().map(PsiNode::new).collect());
                }
            }
            wildcards.clear();
        }
        None
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: Vec<PsiNode<RsPatWild>>) {
        let (Some(first), Some(last)) = (applicable.first(), applicable.last()) else {
            return;
        };
        let start_offset = first.text_range().start();
        let end_offset = last.text_range().end();
        let Some(editor) = ctx.editor() else {
            return;
        };
        if let Err(err) = editor.replace_string(TextRange::new(start_offset, end_offset), "..") {
            tracing::error!("failed to replace wildcards: {err}");
            return;
        }
        editor.move_caret_to_offset(start_offset + TextSize::new(2));
    }
}
