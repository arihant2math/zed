//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/UnwrapToMatchIntention.kt

use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::text::TextRange;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{RsMethodOrFieldExt, RsReferenceElementBase};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::KnownItemsRsElementExt;
use rover_core::types::extensions::ExtensionsRsExprExt;
use rover_core::types::ty::{AnyRsStructOrEnumItemElement, TyKind};
use rover_db::RoverDb;
use rover_db::edit::PsiTransactionError;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsEnumItem, RsExpr, RsMethodCall};
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::framework::{CommonCodeStyleSettings, format_ranges};
use crate::intentions::RsElementBaseIntentionAction;
use crate::utils::PsiModificationUtil;

/// Replaces `x.unwrap()` on an `Option` or a `Result` with a `match` that keeps the value and
/// leaves a `todo` macro call in the other arm.
const TODO_CALL: &str = concat!("todo", "!()");

#[derive(Debug, Clone, Copy, Default)]
pub struct UnwrapToMatchIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UnwrapToMatchIntentionContext {
    pub method_call: PsiNode<RsMethodCall>,
    pub receiver_type: ReceiverType,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReceiverType {
    Option,
    Result,
}

impl ReceiverType {
    /// The arm extracting the value.
    pub fn value_branch(self) -> &'static str {
        match self {
            ReceiverType::Option => "Some(x) => x",
            ReceiverType::Result => "Ok(x) => x",
        }
    }

    /// The pattern of the arm without a value.
    pub fn non_value_matcher(self) -> &'static str {
        match self {
            ReceiverType::Option => "None",
            ReceiverType::Result => "Err(_)",
        }
    }
}

impl RsElementBaseIntentionAction for UnwrapToMatchIntention {
    type Ctx = UnwrapToMatchIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.replace.unwrap.with.match", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<UnwrapToMatchIntentionContext> {
        let method_call = PsiNode::new(element.parent_ancestors().find_map(RsMethodCall::cast)?);
        let receiver_type = method_call.receiver(db).type_(db);
        let TyKind::Adt(adt) = receiver_type.kind() else {
            return None;
        };
        let AnyRsStructOrEnumItemElement::EnumItem(item) = &adt.item else {
            return None;
        };
        let receiver_kind = Self::get_receiver_type(db, item)?;

        let syntax = method_call.syntax_node(db);
        let is_appropriate_method = method_call.reference_name(db).as_deref() == Some("unwrap")
            && syntax.type_argument_list().is_none()
            && syntax
                .value_argument_list()
                .is_none_or(|arguments| arguments.expr_list().next().is_none())
            && PsiModificationUtil::can_replace(
                db,
                &SyntaxElement::Node(method_call.parent_dot_expr(db).syntax(db)),
            );
        if !is_appropriate_method {
            return None;
        }

        Some(UnwrapToMatchIntentionContext {
            method_call,
            receiver_type: receiver_kind,
        })
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: UnwrapToMatchIntentionContext) {
        let db = ctx.db;
        let UnwrapToMatchIntentionContext {
            method_call,
            receiver_type,
        } = applicable;
        let generated_code = format!(
            "match {} {{{},{} => {TODO_CALL},}}",
            method_call.receiver(db).text(db),
            receiver_type.value_branch(),
            receiver_type.non_value_matcher(),
        );
        let Some(match_expression @ RsExpr::MatchExpr(_)) =
            RsPsiFactory::new().try_create_expression(&generated_code)
        else {
            tracing::error!("cannot create a match expression from `{generated_code}`");
            return;
        };

        let dot_expr = method_call.parent_dot_expr(db);
        let old = dot_expr.syntax(db);
        let start = old.text_range().start();
        let range = TextRange::at(start, match_expression.syntax().text_range().len());
        let mut editor = SyntaxEditor::new(old.clone());
        editor.replace(old, match_expression.syntax().clone());
        if let Err(error) = ctx.add_syntax_edit(editor).and_then(|()| ctx.commit()) {
            tracing::error!("cannot replace `unwrap` with `match`: {error}");
            return;
        }
        let Some(file_id) = dot_expr.file_id() else {
            return;
        };
        if let Err(error) = reformat(ctx, file_id, range) {
            tracing::error!("cannot reformat the `match` expression: {error}");
        }
    }
}

impl UnwrapToMatchIntention {
    /// `Option` or `Result` if `item` is the respective lang item of the standard library.
    fn get_receiver_type(db: &RoverDb, item: &PsiNode<RsEnumItem>) -> Option<ReceiverType> {
        let known_items = item.known_items(db);
        let is_item = |known: Option<AnyRsStructOrEnumItemElement>| {
            known.is_some_and(|known| known.node_key() == item.node_key())
        };
        if is_item(known_items.option(db)) {
            Some(ReceiverType::Option)
        } else if is_item(known_items.result(db)) {
            Some(ReceiverType::Result)
        } else {
            None
        }
    }
}

fn reformat(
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
    let edit = format_ranges(&*model, &text, &[range], settings.common_settings());
    ctx.transaction.add_file_edit(file_id, edit)?;
    ctx.commit()
}
