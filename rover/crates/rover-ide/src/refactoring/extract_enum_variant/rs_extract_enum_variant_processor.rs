//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/extractEnumVariant/RsExtractEnumVariantProcessor.kt

use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsBlockFields, RsEnumVariant, RsPatStruct, RsPatTupleStruct, RsStructItem, RsStructLiteral,
    RsTupleFields, RsTypeReference,
};
use rover_syntax::red::SyntaxNode;

use crate::framework::hints::UsageInfo;
use crate::framework::refactoring::RefactoringContext;

pub struct RsExtractEnumVariantProcessor {
    pub ctx: PsiNode<RsEnumVariant>,
}

impl RsExtractEnumVariantProcessor {
    pub const TRANSITIVE_ATTRIBUTES: &'static [&'static str] = &["derive", "repr"];

    pub fn new(ctx: PsiNode<RsEnumVariant>) -> RsExtractEnumVariantProcessor {
        RsExtractEnumVariantProcessor { ctx }
    }

    pub fn find_usages(&self, db: &RoverDb) -> Vec<UsageInfo> {
        todo!()
    }

    pub fn perform_refactoring(&self, ctx: &mut RefactoringContext<'_>, usages: &[UsageInfo]) {
        todo!()
    }

    /// Finds the usages of the variant and performs the refactoring without a preview.
    pub fn run(&self, ctx: &mut RefactoringContext<'_>) {
        let usages = self.find_usages(ctx.db);
        self.perform_refactoring(ctx, &usages);
    }

    pub fn command_name(&self, db: &RoverDb) -> String {
        todo!()
    }

    pub fn refactoring_id(&self) -> &'static str {
        "refactoring.extractEnumVariant"
    }
}

struct VariantElement {
    to_be_replaced: SyntaxNode,
    factory: RsPsiFactory,
    kind: VariantElementKind,
}

enum VariantElementKind {
    Tuple(RsTupleFields),
    Struct(RsBlockFields),
}

impl VariantElement {
    fn new(fields: VariantElementKind, factory: RsPsiFactory) -> VariantElement {
        todo!()
    }

    fn type_references(&self, db: &RoverDb) -> Vec<RsTypeReference> {
        todo!()
    }

    fn create_struct(
        &self,
        vis: Option<&str>,
        name: &str,
        type_parameters: &str,
        where_clause: &str,
        attributes: &[String],
    ) -> RsStructItem {
        todo!()
    }

    fn replace_usage(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsNode>,
        name: &str,
    ) -> Option<PsiNode<RsNode>> {
        todo!()
    }

    fn add_pub_to_fields(fields: &SyntaxNode, factory: &RsPsiFactory) -> SyntaxNode {
        todo!()
    }
}

impl VariantElement {
    fn replace_tuple_constructor(
        &self,
        element: &PsiNode<RsNode>,
        name: &str,
    ) -> PsiNode<RsNode> {
        todo!()
    }

    fn replace_tuple_pattern(&self, element: &RsPatTupleStruct, name: &str) -> RsPatTupleStruct {
        todo!()
    }

    fn replace_tuple_call(&self, element: &PsiNode<RsNode>, name: &str) -> PsiNode<RsNode> {
        todo!()
    }

    fn replace_struct_pattern(&self, element: &RsPatStruct, name: &str) -> RsPatTupleStruct {
        todo!()
    }

    fn replace_struct_literal(&self, element: &RsStructLiteral, name: &str) -> PsiNode<RsNode> {
        todo!()
    }
}

fn offer_struct_rename(
    ctx: &mut RefactoringContext<'_>,
    inserted: &PsiNode<RsStructItem>,
    additional_elements_to_rename: &[PsiNode<RsNode>],
) {
    todo!()
}

fn create_element(variant: &PsiNode<RsEnumVariant>, factory: RsPsiFactory) -> VariantElement {
    todo!()
}
