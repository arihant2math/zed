//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/SubstituteTypeAliasIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::types::Substitution;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsPath, RsTypeAlias, RsTypeReference};
use rover_syntax::red::SyntaxToken;

use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Replaces a path to a type alias with the aliased type, substituting its type arguments.
#[derive(Debug, Clone, Copy, Default)]
pub struct SubstituteTypeAliasIntention;

#[derive(Debug, Clone)]
pub struct SubstituteTypeAliasIntentionContext {
    pub path: PsiNode<RsPath>,
    pub type_alias: PsiNode<RsTypeAlias>,
    pub type_alias_reference: PsiNode<RsTypeReference>,
    pub substitution: Substitution,
}

impl RsElementBaseIntentionAction for SubstituteTypeAliasIntention {
    type Ctx = SubstituteTypeAliasIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.substitute.type.alias", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<SubstituteTypeAliasIntentionContext> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: SubstituteTypeAliasIntentionContext) {
        todo!()
    }
}
