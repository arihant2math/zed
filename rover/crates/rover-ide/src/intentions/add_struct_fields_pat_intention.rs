//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/AddStructFieldsPatIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsPat, RsPatRest};
use rover_syntax::red::SyntaxToken;

use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;
use crate::utils::PsiModificationUtil;
use crate::utils::struct_fields_expander::{expand_struct_fields, expand_tuple_struct_fields};

/// Replaces `..` in a struct or tuple struct pattern with the remaining fields.
#[derive(Debug, Clone, Copy, Default)]
pub struct AddStructFieldsPatIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AddStructFieldsPatIntentionContext {
    pub struct_pat: PsiNode<RsPat>,
}

impl RsElementBaseIntentionAction for AddStructFieldsPatIntention {
    type Ctx = AddStructFieldsPatIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.replace.with.actual.fields", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<AddStructFieldsPatIntentionContext> {
        if element.kind() != SyntaxKind::DOTDOT.raw() {
            return None;
        }
        let rest_pat = element.parent().and_then(RsPatRest::cast)?;
        let pat = rest_pat.syntax().parent().and_then(RsPat::cast)?;
        if !matches!(pat, RsPat::PatStruct(_) | RsPat::PatTupleStruct(_)) {
            return None;
        }
        if !PsiModificationUtil::can_replace(db, &pat.syntax().clone().into()) {
            return None;
        }
        Some(AddStructFieldsPatIntentionContext {
            struct_pat: PsiNode::new(pat),
        })
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: AddStructFieldsPatIntentionContext) {
        let factory = RsPsiFactory::new();
        match applicable.struct_pat.syntax_node(ctx.db) {
            RsPat::PatStruct(pat_struct) => {
                expand_struct_fields(ctx, &factory, &PsiNode::new(pat_struct));
            }
            RsPat::PatTupleStruct(pat_tuple) => {
                expand_tuple_struct_fields(ctx, &factory, &PsiNode::new(pat_tuple));
            }
            _ => {}
        }
    }
}
