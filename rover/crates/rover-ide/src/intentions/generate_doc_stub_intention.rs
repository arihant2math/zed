//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/GenerateDocStubIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsFunction, RsValueParameter};
use rover_syntax::red::SyntaxToken;

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Inserts a documentation comment listing the parameters and the return type before a function.
#[derive(Debug, Clone, Copy, Default)]
pub struct GenerateDocStubIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GenerateDocStubIntentionContext {
    pub func: PsiNode<RsFunction>,
    pub params: Vec<PsiNode<RsValueParameter>>,
    pub return_type: Ty,
}

impl RsElementBaseIntentionAction for GenerateDocStubIntention {
    type Ctx = GenerateDocStubIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.generate.documentation.stub", &[])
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
    ) -> Option<GenerateDocStubIntentionContext> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: GenerateDocStubIntentionContext) {
        todo!()
    }
}

fn generate_document_stub(
    db: &RoverDb,
    indentation: &str,
    params: &[PsiNode<RsValueParameter>],
    return_type: &Ty,
) -> String {
    todo!()
}
