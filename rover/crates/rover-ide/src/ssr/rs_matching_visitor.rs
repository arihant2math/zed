//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/ssr/RsMatchingVisitor.kt

use std::sync::Arc;

use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsBlockFields, RsBound, RsConstParameter, RsConstant, RsInnerAttr, RsLifetime,
    RsLifetimeParameter, RsLitExpr, RsMetaItem, RsMetaItemArgs, RsNamedFieldDecl,
    RsOuterAttr, RsOuterAttributeOwner, RsPath, RsPathType, RsPolybound, RsRefLikeType,
    RsStructItem, RsTraitRef, RsTupleFieldDecl, RsTupleFields, RsTypeArgumentList,
    RsTypeParamBounds, RsTypeParameter, RsTypeParameterList, RsTypeReference, RsVis,
    RsWhereClause, RsWherePred,
};
use rover_syntax::red::{SyntaxElement, SyntaxNode};

use crate::ssr::CompiledPattern;

/// The platform side of matching: it owns the pattern, the tree element currently being matched
/// and the result of the match.
pub trait GlobalMatchingVisitor {
    fn match_context(&self) -> &dyn MatchContext;

    /// The tree element the template element is currently matched with.
    fn element(&self) -> SyntaxElement;

    fn set_result(&mut self, result: bool);

    fn match_text(&self, template_element: &SyntaxElement, tree_element: &SyntaxElement) -> bool;

    fn match_(
        &mut self,
        template_element: Option<&SyntaxElement>,
        tree_element: Option<&SyntaxElement>,
    ) -> bool;

    fn match_sequentially(
        &mut self,
        template_elements: &[Option<SyntaxElement>],
        tree_elements: &[Option<SyntaxElement>],
    ) -> bool;

    fn match_in_any_order(
        &mut self,
        template_elements: &[Option<SyntaxElement>],
        tree_elements: &[Option<SyntaxElement>],
    ) -> bool;
}

pub trait MatchContext {
    fn pattern(&self) -> &dyn CompiledPattern;
}

/// The handler of a typed variable of a search pattern, such as `'_name`.
pub trait SubstitutionHandler {
    fn validate(&self, element: &SyntaxElement, match_context: &dyn MatchContext) -> bool;
}

#[derive(Clone)]
pub enum MatchingHandler {
    Simple,
    Substitution(Arc<dyn SubstitutionHandler>),
    /// The handler of a root of the pattern, which delegates to the handler of that root.
    TopLevel(Box<MatchingHandler>),
}

pub struct RsMatchingVisitor<'a> {
    matching_visitor: &'a mut dyn GlobalMatchingVisitor,
}

impl<'a> RsMatchingVisitor<'a> {
    pub fn new(matching_visitor: &'a mut dyn GlobalMatchingVisitor) -> RsMatchingVisitor<'a> {
        RsMatchingVisitor { matching_visitor }
    }

    /// Matches the template element `o` with the tree element of the global visitor, dispatching
    /// on the type of `o`.
    pub fn visit_element(&mut self, o: &SyntaxNode) {
        todo!()
    }

    fn get_handler(&self, element: &SyntaxElement) -> MatchingHandler {
        self.matching_visitor
            .match_context()
            .pattern()
            .handler(element)
    }

    fn match_text_or_variable(
        &self,
        template_element: Option<&SyntaxElement>,
        tree_element: Option<&SyntaxElement>,
    ) -> bool {
        todo!()
    }

    fn get_element<T: AstNode>(&mut self) -> Option<T> {
        todo!()
    }

    fn match_(&mut self, e1: Option<&SyntaxElement>, e2: Option<&SyntaxElement>) -> bool {
        self.matching_visitor.match_(e1, e2)
    }

    pub fn visit_struct_item(&mut self, o: &RsStructItem) {
        todo!()
    }

    pub fn visit_type_parameter_list(&mut self, o: &RsTypeParameterList) {
        todo!()
    }

    pub fn visit_where_clause(&mut self, o: &RsWhereClause) {
        todo!()
    }

    pub fn visit_where_pred(&mut self, o: &RsWherePred) {
        todo!()
    }

    pub fn visit_type_parameter(&mut self, o: &RsTypeParameter) {
        todo!()
    }

    pub fn visit_type_argument_list(&mut self, o: &RsTypeArgumentList) {
        todo!()
    }

    pub fn visit_type_param_bounds(&mut self, o: &RsTypeParamBounds) {
        todo!()
    }

    pub fn visit_polybound(&mut self, o: &RsPolybound) {
        todo!()
    }

    pub fn visit_bound(&mut self, o: &RsBound) {
        todo!()
    }

    pub fn visit_trait_ref(&mut self, o: &RsTraitRef) {
        todo!()
    }

    pub fn visit_lifetime_parameter(&mut self, o: &RsLifetimeParameter) {
        todo!()
    }

    pub fn visit_const_parameter(&mut self, o: &RsConstParameter) {
        todo!()
    }

    pub fn visit_constant(&mut self, o: &RsConstant) {
        todo!()
    }

    pub fn visit_block_fields(&mut self, o: &RsBlockFields) {
        todo!()
    }

    pub fn visit_named_field_decl(&mut self, o: &RsNamedFieldDecl) {
        todo!()
    }

    pub fn visit_tuple_fields(&mut self, o: &RsTupleFields) {
        todo!()
    }

    pub fn visit_tuple_field_decl(&mut self, o: &RsTupleFieldDecl) {
        todo!()
    }

    pub fn visit_type_reference(&mut self, o: &RsTypeReference) {
        todo!()
    }

    pub fn visit_ref_like_type(&mut self, o: &RsRefLikeType) {
        todo!()
    }

    pub fn visit_lifetime(&mut self, o: &RsLifetime) {
        todo!()
    }

    pub fn visit_vis(&mut self, o: &RsVis) {
        todo!()
    }

    pub fn visit_inner_attr(&mut self, o: &RsInnerAttr) {
        todo!()
    }

    pub fn visit_outer_attr(&mut self, o: &RsOuterAttr) {
        todo!()
    }

    pub fn visit_meta_item(&mut self, o: &RsMetaItem) {
        todo!()
    }

    pub fn visit_meta_item_args(&mut self, o: &RsMetaItemArgs) {
        todo!()
    }

    pub fn visit_path_type(&mut self, o: &RsPathType) {
        todo!()
    }

    pub fn visit_path(&mut self, o: &RsPath) {
        todo!()
    }

    pub fn visit_lit_expr(&mut self, o: &RsLitExpr) {
        todo!()
    }

    fn match_outer_attr_list(
        &mut self,
        e1: &impl RsOuterAttributeOwner,
        e2: &impl RsOuterAttributeOwner,
    ) -> bool {
        todo!()
    }

    fn match_identifier(
        &self,
        template_identifier: Option<&SyntaxElement>,
        tree_identifier: Option<&SyntaxElement>,
    ) -> bool {
        self.match_text_or_variable(template_identifier, tree_identifier)
    }

    fn match_leaf(
        &self,
        template_element: Option<&SyntaxElement>,
        tree_element: Option<&SyntaxElement>,
    ) -> bool {
        template_element.map(SyntaxElement::kind) == tree_element.map(SyntaxElement::kind)
    }
}
