//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ConvertMalformedCfgNotPatternToCfgAllPatternFix.kt

use rover_base::bundle::RsBundle;
use rover_base::text::TextSize;
use rover_core::psi::element::PsiNode;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsMetaItem, RsMetaItemArgs};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Replaces `not(a, b)` in a `cfg` predicate with `all(not(a), not(b))`.
#[derive(Debug, Clone)]
pub struct ConvertMalformedCfgNotPatternToCfgAllPatternFix {
    element: PsiNode<RsMetaItem>,
    fix_text: String,
}

impl ConvertMalformedCfgNotPatternToCfgAllPatternFix {
    fn new(
        db: &RoverDb,
        element: PsiNode<RsMetaItem>,
    ) -> ConvertMalformedCfgNotPatternToCfgAllPatternFix {
        let fix_text = ConvertMalformedCfgNotPatternToCfgAllPatternFix::fix_text(db, &element);
        ConvertMalformedCfgNotPatternToCfgAllPatternFix { element, fix_text }
    }

    /// "Convert to `all(not(a), not(b))`", or nothing if `element` has no arguments.
    fn fix_text(db: &RoverDb, element: &PsiNode<RsMetaItem>) -> String {
        let Some(meta_item_list) = element.meta_item_args(db) else {
            return String::new();
        };
        let negated_arguments =
            ConvertMalformedCfgNotPatternToCfgAllPatternFix::convert_to_all_pattern_with_negated_arguments(
                db,
                &meta_item_list,
            );
        RsBundle::message("intention.name.convert.to", &[&negated_arguments])
    }

    /// `all(not(a), not(b))` for the arguments `a, b`.
    fn convert_to_all_pattern_with_negated_arguments(
        db: &RoverDb,
        meta_item_list: &PsiNode<RsMetaItemArgs>,
    ) -> String {
        let arguments: Vec<String> = meta_item_list
            .meta_item_list(db)
            .iter()
            .map(|it| format!("not({})", it.text(db)))
            .collect();
        format!("all({})", arguments.join(", "))
    }

    /// The fix for `element` if it is a meta item with more than one argument list.
    pub fn create_if_compatible(
        db: &RoverDb,
        element: &PsiNode<RsMetaItem>,
    ) -> Option<ConvertMalformedCfgNotPatternToCfgAllPatternFix> {
        let args_count = element
            .syntax(db)
            .children()
            .filter(|child| RsMetaItemArgs::can_cast(child.kind()))
            .count();
        (args_count > 1)
            .then(|| ConvertMalformedCfgNotPatternToCfgAllPatternFix::new(db, element.clone()))
    }
}

impl RsQuickFixBase for ConvertMalformedCfgNotPatternToCfgAllPatternFix {
    type Element = PsiNode<RsMetaItem>;

    fn element(&self) -> &PsiNode<RsMetaItem> {
        &self.element
    }

    fn family_name(&self) -> String {
        RsBundle::message(
            "intention.family.name.convert.not.b.cfg.pattern.to.all.not.not.b",
            &[],
        )
    }

    fn text(&self) -> String {
        self.fix_text.clone()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsMetaItem>) {
        let db = ctx.db;
        let Some(meta_item_list) = element.meta_item_args(db) else {
            return;
        };

        let factory = RsPsiFactory::new();
        let new_item = factory.create_meta_item(
            &ConvertMalformedCfgNotPatternToCfgAllPatternFix::convert_to_all_pattern_with_negated_arguments(
                db,
                &meta_item_list,
            ),
        );
        let old = element.syntax(db);
        let Some(file_id) = old.file_id() else {
            tracing::error!(
                "cannot convert the `cfg` pattern: the element does not belong to a file"
            );
            return;
        };
        let start = old.text_range().start();
        let mut editor = SyntaxEditor::new(old.clone());
        editor.replace(old, new_item.syntax().clone());
        if let Err(error) = ctx.add_syntax_edit(editor).and_then(|()| ctx.commit()) {
            tracing::error!("cannot convert the `cfg` pattern: {error}");
            return;
        }

        let Some(root) = db.rust_syntax(file_id) else {
            return;
        };
        let replaced = root
            .token_at_offset(start)
            .right_biased()
            .and_then(|token| token.parent())
            .and_then(|parent| {
                parent
                    .ancestors()
                    .filter_map(RsMetaItem::cast)
                    .find(|it| it.syntax().text_range().start() == start)
            });
        let Some(offset) = replaced
            .and_then(|it| it.meta_item_args())
            .and_then(|it| it.lparen())
            .map(|it| it.text_range().start())
        else {
            return;
        };
        if let Some(editor) = ctx.editor() {
            editor.move_caret_to_offset(offset + TextSize::new(1));
        }
    }
}
