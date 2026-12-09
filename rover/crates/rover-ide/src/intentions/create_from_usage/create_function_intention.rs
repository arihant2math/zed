//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/createFromUsage/CreateFunctionIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{AnyRsMod, PsiNode, RsNode};
use rover_core::types::ty::{AnyRsStructOrEnumItemElement, Ty};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsCallExpr, RsExpr, RsFunction, RsMethodCall, RsValueArgumentList,
};
use rover_syntax::red::SyntaxToken;
use smol_str::SmolStr;

use crate::framework::{ActionContext, Editor, RsElementBaseIntentionAction};
use crate::utils::{GenericConstraints, PsiInsertionPlace};

#[derive(Debug, Clone, Copy, Default)]
pub struct CreateFunctionIntention;

/// What [`CreateFunctionIntention`] is applied to. `text` is the name of the intention shown
/// for this context.
pub struct CreateFunctionIntentionContext {
    pub name: SmolStr,
    pub place: FunctionInsertionPlace,
    pub text: String,
    pub kind: CreateFunctionIntentionContextKind,
}

pub enum CreateFunctionIntentionContextKind {
    Function {
        call_element: PsiNode<RsCallExpr>,
        module: AnyRsMod,
    },
    Method {
        call_element: PsiNode<RsMethodCall>,
        item: AnyRsStructOrEnumItemElement,
    },
}

impl CreateFunctionIntentionContext {
    pub fn call_element(&self) -> PsiNode<RsNode> {
        match &self.kind {
            CreateFunctionIntentionContextKind::Function { call_element, .. } => {
                call_element.upcast()
            }
            CreateFunctionIntentionContextKind::Method { call_element, .. } => {
                call_element.upcast()
            }
        }
    }

    pub fn is_method(&self) -> bool {
        matches!(self.kind, CreateFunctionIntentionContextKind::Method { .. })
    }

    pub fn arguments(&self, db: &RoverDb) -> Option<PsiNode<RsValueArgumentList>> {
        todo!()
    }

    pub fn return_type(&self, db: &RoverDb) -> ReturnType {
        todo!()
    }

    pub fn visibility(&self, db: &RoverDb) -> String {
        todo!()
    }

    pub fn is_async(&self, db: &RoverDb) -> bool {
        todo!()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReturnType {
    pub type_: Ty,
    pub needs_template: bool,
}

impl ReturnType {
    pub fn create(db: &RoverDb, expr: &PsiNode<RsExpr>) -> ReturnType {
        todo!()
    }
}

pub enum FunctionInsertionPlace {
    In(PsiInsertionPlace),
    InNewImplIn {
        place_for_impl: PsiInsertionPlace,
        item_name: SmolStr,
        item: AnyRsStructOrEnumItemElement,
    },
}

impl RsElementBaseIntentionAction for CreateFunctionIntention {
    type Ctx = CreateFunctionIntentionContext;

    fn text(&self) -> String {
        self.family_name()
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.create.function", &[])
    }

    fn text_for(&self, ctx: &CreateFunctionIntentionContext) -> String {
        ctx.text.clone()
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<CreateFunctionIntentionContext> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: CreateFunctionIntentionContext) {
        todo!()
    }
}

struct CallableConfig {
    parameters: Vec<String>,
    return_type: Ty,
    generic_constraints: GenericConstraints,
}

impl CreateFunctionIntention {
    fn build_callable(db: &RoverDb, ctx: &CreateFunctionIntentionContext) -> PsiNode<RsFunction> {
        todo!()
    }

    fn get_callable_config(db: &RoverDb, ctx: &CreateFunctionIntentionContext) -> CallableConfig {
        todo!()
    }

    fn insert_callable(
        db: &RoverDb,
        ctx: &CreateFunctionIntentionContext,
        function: PsiNode<RsFunction>,
    ) -> PsiNode<RsFunction> {
        todo!()
    }
}
