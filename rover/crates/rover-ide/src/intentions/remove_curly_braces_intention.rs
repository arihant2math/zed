//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/RemoveCurlyBracesIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsPath, RsUseGroup, RsUseSpeck};
use rover_syntax::red::SyntaxToken;

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Removes the curly braces around a group with a single item: `use std::{mem};` becomes
/// `use std::mem;`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RemoveCurlyBracesIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RemoveCurlyBracesIntentionContext {
    pub path: PsiNode<RsPath>,
    pub use_group: PsiNode<RsUseGroup>,
    pub name: String,
}

impl RsElementBaseIntentionAction for RemoveCurlyBracesIntention {
    type Ctx = RemoveCurlyBracesIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.remove.curly.braces", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<RemoveCurlyBracesIntentionContext> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: RemoveCurlyBracesIntentionContext) {
        todo!()
    }
}

impl RemoveCurlyBracesIntention {
    /// The context for `use_speck` if it has a path and a group with a single item.
    pub fn create_context_if_compatible(
        db: &RoverDb,
        use_speck: &PsiNode<RsUseSpeck>,
    ) -> Option<RemoveCurlyBracesIntentionContext> {
        todo!()
    }

    /// Splices the single item of the group into the path of the use speck, keeping its alias.
    pub fn remove_curly_braces_from_use_speck(
        ctx: &mut ActionContext<'_>,
        applicable: &RemoveCurlyBracesIntentionContext,
    ) {
        todo!()
    }
}
