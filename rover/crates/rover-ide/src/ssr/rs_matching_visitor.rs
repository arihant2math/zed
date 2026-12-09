//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/ssr/RsMatchingVisitor.kt

use std::sync::Arc;

use rover_syntax::ast_traits::{AstNode, support};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsBlockFields, RsBound, RsConstParameter, RsConstant, RsInnerAttr, RsLifetime,
    RsLifetimeParameter, RsLitExpr, RsMetaItem, RsMetaItemArgs, RsNamedFieldDecl, RsOuterAttr,
    RsPath, RsPathType, RsPolybound, RsRefLikeType, RsStructItem, RsTraitRef, RsTupleFieldDecl,
    RsTupleFields, RsTypeArgumentList, RsTypeParamBounds, RsTypeParameter, RsTypeParameterList,
    RsTypeReference, RsVis, RsWhereClause, RsWherePred,
};
use rover_syntax::literal::{RsLitExprExt, RsLiteralKindKind};
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};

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

/// The values of a literal expression that take part in matching.
#[derive(PartialEq)]
struct LiteralValues {
    boolean: Option<bool>,
    integer: Option<i64>,
    float: Option<f64>,
    char: Option<String>,
    string: Option<String>,
}

impl LiteralValues {
    fn of(lit_expr: &RsLitExpr) -> LiteralValues {
        let mut values = LiteralValues {
            boolean: None,
            integer: None,
            float: None,
            char: None,
            string: None,
        };
        let Some(kind) = lit_expr.kind() else {
            return values;
        };
        match kind.kind {
            RsLiteralKindKind::Boolean => values.boolean = kind.boolean_value(),
            RsLiteralKindKind::Integer => values.integer = kind.integer_value(),
            RsLiteralKindKind::Float => values.float = kind.float_value(),
            RsLiteralKindKind::Char { .. } => values.char = kind.text_value(),
            RsLiteralKindKind::String { .. } => values.string = kind.text_value(),
        }
        values
    }
}

fn node<N: AstNode>(node: Option<N>) -> Option<SyntaxElement> {
    node.map(|node| node.syntax().clone().into())
}

fn token(token: Option<SyntaxToken>) -> Option<SyntaxElement> {
    token.map(SyntaxElement::from)
}

fn nodes<N: AstNode>(nodes: impl Iterator<Item = N>) -> Vec<Option<SyntaxElement>> {
    nodes
        .map(|node| Some(node.syntax().clone().into()))
        .collect()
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
        let Some(kind) = SyntaxKind::from_raw(o.kind()) else {
            return;
        };
        let o = o.clone();
        match kind {
            SyntaxKind::STRUCT_ITEM => self.visit_cast(o, Self::visit_struct_item),
            SyntaxKind::TYPE_PARAMETER_LIST => self.visit_cast(o, Self::visit_type_parameter_list),
            SyntaxKind::WHERE_CLAUSE => self.visit_cast(o, Self::visit_where_clause),
            SyntaxKind::WHERE_PRED => self.visit_cast(o, Self::visit_where_pred),
            SyntaxKind::TYPE_PARAMETER => self.visit_cast(o, Self::visit_type_parameter),
            SyntaxKind::TYPE_ARGUMENT_LIST => self.visit_cast(o, Self::visit_type_argument_list),
            SyntaxKind::TYPE_PARAM_BOUNDS => self.visit_cast(o, Self::visit_type_param_bounds),
            SyntaxKind::POLYBOUND => self.visit_cast(o, Self::visit_polybound),
            SyntaxKind::BOUND => self.visit_cast(o, Self::visit_bound),
            SyntaxKind::TRAIT_REF => self.visit_cast(o, Self::visit_trait_ref),
            SyntaxKind::LIFETIME_PARAMETER => self.visit_cast(o, Self::visit_lifetime_parameter),
            SyntaxKind::CONST_PARAMETER => self.visit_cast(o, Self::visit_const_parameter),
            SyntaxKind::CONSTANT => self.visit_cast(o, Self::visit_constant),
            SyntaxKind::BLOCK_FIELDS => self.visit_cast(o, Self::visit_block_fields),
            SyntaxKind::NAMED_FIELD_DECL => self.visit_cast(o, Self::visit_named_field_decl),
            SyntaxKind::TUPLE_FIELDS => self.visit_cast(o, Self::visit_tuple_fields),
            SyntaxKind::TUPLE_FIELD_DECL => self.visit_cast(o, Self::visit_tuple_field_decl),
            SyntaxKind::REF_LIKE_TYPE => self.visit_cast(o, Self::visit_ref_like_type),
            SyntaxKind::PATH_TYPE => self.visit_cast(o, Self::visit_path_type),
            SyntaxKind::LIFETIME => self.visit_cast(o, Self::visit_lifetime),
            SyntaxKind::VIS => self.visit_cast(o, Self::visit_vis),
            SyntaxKind::INNER_ATTR => self.visit_cast(o, Self::visit_inner_attr),
            SyntaxKind::OUTER_ATTR => self.visit_cast(o, Self::visit_outer_attr),
            SyntaxKind::META_ITEM => self.visit_cast(o, Self::visit_meta_item),
            SyntaxKind::META_ITEM_ARGS => self.visit_cast(o, Self::visit_meta_item_args),
            SyntaxKind::PATH => self.visit_cast(o, Self::visit_path),
            SyntaxKind::LIT_EXPR => self.visit_cast(o, Self::visit_lit_expr),
            _ => {
                if let Some(type_reference) = RsTypeReference::cast(o) {
                    self.visit_type_reference(&type_reference);
                }
            }
        }
    }

    fn visit_cast<N: AstNode>(&mut self, o: SyntaxNode, visit: fn(&mut Self, &N)) {
        if let Some(o) = N::cast(o) {
            visit(self, &o);
        }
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
        let Some(template_element) = template_element else {
            return true;
        };
        let Some(tree_element) = tree_element else {
            return false;
        };
        match self.get_handler(template_element) {
            MatchingHandler::Substitution(handler) => {
                handler.validate(tree_element, self.matching_visitor.match_context())
            }
            _ => self
                .matching_visitor
                .match_text(template_element, tree_element),
        }
    }

    fn get_element<T: AstNode>(&mut self) -> Option<T> {
        let element = self
            .matching_visitor
            .element()
            .into_node()
            .and_then(T::cast);
        if element.is_none() {
            self.matching_visitor.set_result(false);
        }
        element
    }

    fn match_(&mut self, e1: Option<&SyntaxElement>, e2: Option<&SyntaxElement>) -> bool {
        self.matching_visitor.match_(e1, e2)
    }

    fn match_node<N: AstNode>(&mut self, e1: Option<N>, e2: Option<N>) -> bool {
        let (e1, e2) = (node(e1), node(e2));
        self.match_(e1.as_ref(), e2.as_ref())
    }

    fn match_sequentially(
        &mut self,
        elements: Vec<Option<SyntaxElement>>,
        elements2: Vec<Option<SyntaxElement>>,
    ) -> bool {
        self.matching_visitor
            .match_sequentially(&elements, &elements2)
    }

    fn match_in_any_order(
        &mut self,
        elements: Vec<Option<SyntaxElement>>,
        elements2: Vec<Option<SyntaxElement>>,
    ) -> bool {
        self.matching_visitor
            .match_in_any_order(&elements, &elements2)
    }

    pub fn visit_struct_item(&mut self, o: &RsStructItem) {
        let Some(struct_) = self.get_element::<RsStructItem>() else {
            return;
        };
        let result = self.match_outer_attr_list(o, &struct_)
            && self.match_node(vis(o), vis(&struct_))
            && self.match_identifier(
                token(o.identifier()).as_ref(),
                token(struct_.identifier()).as_ref(),
            )
            && self.match_node(o.type_parameter_list(), struct_.type_parameter_list())
            && self.match_node(o.where_clause(), struct_.where_clause())
            && self.match_node(o.block_fields(), struct_.block_fields())
            && self.match_node(o.tuple_fields(), struct_.tuple_fields())
            && self.match_leaf(union(o).as_ref(), union(&struct_).as_ref());
        self.matching_visitor.set_result(result);
    }

    pub fn visit_type_parameter_list(&mut self, o: &RsTypeParameterList) {
        let Some(parameters) = self.get_element::<RsTypeParameterList>() else {
            return;
        };
        let result = self.match_in_any_order(
            nodes(o.type_parameter_list()),
            nodes(parameters.type_parameter_list()),
        ) && self.match_in_any_order(
            nodes(o.lifetime_parameter_list()),
            nodes(parameters.lifetime_parameter_list()),
        ) && self.match_in_any_order(
            nodes(o.const_parameter_list()),
            nodes(parameters.const_parameter_list()),
        );
        self.matching_visitor.set_result(result);
    }

    pub fn visit_where_clause(&mut self, o: &RsWhereClause) {
        let Some(where_) = self.get_element::<RsWhereClause>() else {
            return;
        };
        let result =
            self.match_in_any_order(nodes(o.where_pred_list()), nodes(where_.where_pred_list()));
        self.matching_visitor.set_result(result);
    }

    pub fn visit_where_pred(&mut self, o: &RsWherePred) {
        let Some(where_) = self.get_element::<RsWherePred>() else {
            return;
        };
        let result = self.match_node(o.type_reference(), where_.type_reference())
            && self.match_node(o.type_param_bounds(), where_.type_param_bounds());
        self.matching_visitor.set_result(result);
    }

    pub fn visit_type_parameter(&mut self, o: &RsTypeParameter) {
        let Some(parameter) = self.get_element::<RsTypeParameter>() else {
            return;
        };
        let result = self.match_outer_attr_list(o, &parameter)
            && self.match_node(o.type_param_bounds(), parameter.type_param_bounds())
            && self.match_node(o.type_reference(), parameter.type_reference())
            && self.match_identifier(
                token(o.identifier()).as_ref(),
                token(parameter.identifier()).as_ref(),
            );
        self.matching_visitor.set_result(result);
    }

    pub fn visit_type_argument_list(&mut self, o: &RsTypeArgumentList) {
        let Some(list) = self.get_element::<RsTypeArgumentList>() else {
            return;
        };
        let result = self.match_sequentially(
            nodes(o.type_reference_list()),
            nodes(list.type_reference_list()),
        );
        self.matching_visitor.set_result(result);
    }

    pub fn visit_type_param_bounds(&mut self, o: &RsTypeParamBounds) {
        let Some(bounds) = self.get_element::<RsTypeParamBounds>() else {
            return;
        };
        let result =
            self.match_in_any_order(nodes(o.polybound_list()), nodes(bounds.polybound_list()));
        self.matching_visitor.set_result(result);
    }

    pub fn visit_polybound(&mut self, o: &RsPolybound) {
        let Some(polybound) = self.get_element::<RsPolybound>() else {
            return;
        };
        let result = self.match_node(o.bound(), polybound.bound())
            && self.match_node(o.for_lifetimes(), polybound.for_lifetimes());
        self.matching_visitor.set_result(result);
    }

    pub fn visit_bound(&mut self, o: &RsBound) {
        let Some(bound) = self.get_element::<RsBound>() else {
            return;
        };
        let result = self.match_node(o.lifetime(), bound.lifetime())
            && self.match_node(o.trait_ref(), bound.trait_ref());
        self.matching_visitor.set_result(result);
    }

    pub fn visit_trait_ref(&mut self, o: &RsTraitRef) {
        let Some(trait_) = self.get_element::<RsTraitRef>() else {
            return;
        };
        let result = self.match_node(o.path(), trait_.path());
        self.matching_visitor.set_result(result);
    }

    pub fn visit_lifetime_parameter(&mut self, o: &RsLifetimeParameter) {
        let Some(lifetime) = self.get_element::<RsLifetimeParameter>() else {
            return;
        };
        let result = self.match_identifier(
            token(o.quote_identifier()).as_ref(),
            token(lifetime.quote_identifier()).as_ref(),
        );
        self.matching_visitor.set_result(result);
    }

    pub fn visit_const_parameter(&mut self, o: &RsConstParameter) {
        let Some(const_) = self.get_element::<RsConstParameter>() else {
            return;
        };
        let result = self.match_node(o.type_reference(), const_.type_reference())
            && self.match_identifier(
                token(o.identifier()).as_ref(),
                token(const_.identifier()).as_ref(),
            );
        self.matching_visitor.set_result(result);
    }

    pub fn visit_constant(&mut self, o: &RsConstant) {
        let Some(constant) = self.get_element::<RsConstant>() else {
            return;
        };
        let result = self.match_identifier(
            token(o.identifier()).as_ref(),
            token(constant.identifier()).as_ref(),
        ) && self.match_node(vis(o), vis(&constant))
            && self.match_node(o.type_reference(), constant.type_reference())
            && self.match_node(o.expr(), constant.expr())
            && self.match_outer_attr_list(o, &constant)
            && self.match_leaf(
                token(o.static_()).as_ref(),
                token(constant.static_()).as_ref(),
            )
            && self.match_leaf(
                token(o.underscore()).as_ref(),
                token(constant.underscore()).as_ref(),
            )
            && self.match_leaf(token(o.mut_()).as_ref(), token(constant.mut_()).as_ref());
        self.matching_visitor.set_result(result);
    }

    pub fn visit_block_fields(&mut self, o: &RsBlockFields) {
        let Some(fields) = self.get_element::<RsBlockFields>() else {
            return;
        };
        let result = self.match_sequentially(
            nodes(o.named_field_decl_list()),
            nodes(fields.named_field_decl_list()),
        );
        self.matching_visitor.set_result(result);
    }

    pub fn visit_named_field_decl(&mut self, o: &RsNamedFieldDecl) {
        let Some(field) = self.get_element::<RsNamedFieldDecl>() else {
            return;
        };
        let result = self.match_outer_attr_list(o, &field)
            && self.match_node(o.vis(), field.vis())
            && self.match_identifier(
                token(o.identifier()).as_ref(),
                token(field.identifier()).as_ref(),
            )
            && self.match_node(o.type_reference(), field.type_reference());
        self.matching_visitor.set_result(result);
    }

    pub fn visit_tuple_fields(&mut self, o: &RsTupleFields) {
        let Some(fields) = self.get_element::<RsTupleFields>() else {
            return;
        };
        let result = self.match_sequentially(
            nodes(o.tuple_field_decl_list()),
            nodes(fields.tuple_field_decl_list()),
        );
        self.matching_visitor.set_result(result);
    }

    pub fn visit_tuple_field_decl(&mut self, o: &RsTupleFieldDecl) {
        let Some(field) = self.get_element::<RsTupleFieldDecl>() else {
            return;
        };
        let result = self.match_outer_attr_list(o, &field)
            && self.match_node(o.vis(), field.vis())
            && self.match_node(o.type_reference(), field.type_reference());
        self.matching_visitor.set_result(result);
    }

    pub fn visit_type_reference(&mut self, o: &RsTypeReference) {
        let Some(type_reference) = self.get_element::<RsTypeReference>() else {
            return;
        };
        let result = self.match_text_or_variable(
            Some(&o.syntax().clone().into()),
            Some(&type_reference.syntax().clone().into()),
        );
        self.matching_visitor.set_result(result);
    }

    pub fn visit_ref_like_type(&mut self, o: &RsRefLikeType) {
        let Some(ref_type) = self.get_element::<RsRefLikeType>() else {
            return;
        };
        let result = self.match_node(o.type_reference(), ref_type.type_reference())
            && self.match_node(o.lifetime(), ref_type.lifetime())
            && self.match_leaf(token(o.mut_()).as_ref(), token(ref_type.mut_()).as_ref())
            && self.match_leaf(
                token(o.const_()).as_ref(),
                token(ref_type.const_()).as_ref(),
            )
            && self.match_leaf(token(o.mul()).as_ref(), token(ref_type.mul()).as_ref())
            && self.match_leaf(token(o.and()).as_ref(), token(ref_type.and()).as_ref());
        self.matching_visitor.set_result(result);
    }

    pub fn visit_lifetime(&mut self, o: &RsLifetime) {
        let Some(lifetime) = self.get_element::<RsLifetime>() else {
            return;
        };
        let result = self.match_text_or_variable(
            Some(&o.syntax().clone().into()),
            Some(&lifetime.syntax().clone().into()),
        );
        self.matching_visitor.set_result(result);
    }

    pub fn visit_vis(&mut self, o: &RsVis) {
        let Some(vis) = self.get_element::<RsVis>() else {
            return;
        };
        let result = self.match_text_or_variable(
            Some(&o.syntax().clone().into()),
            Some(&vis.syntax().clone().into()),
        );
        self.matching_visitor.set_result(result);
    }

    pub fn visit_inner_attr(&mut self, o: &RsInnerAttr) {
        let Some(attr) = self.get_element::<RsInnerAttr>() else {
            return;
        };
        let result = self.match_node(o.meta_item(), attr.meta_item());
        self.matching_visitor.set_result(result);
    }

    pub fn visit_outer_attr(&mut self, o: &RsOuterAttr) {
        let Some(attr) = self.get_element::<RsOuterAttr>() else {
            return;
        };
        let result = self.match_node(o.meta_item(), attr.meta_item());
        self.matching_visitor.set_result(result);
    }

    pub fn visit_meta_item(&mut self, o: &RsMetaItem) {
        let Some(meta_item) = self.get_element::<RsMetaItem>() else {
            return;
        };
        let result = self.match_node(o.compact_tt(), meta_item.compact_tt())
            && self.match_node(o.lit_expr(), meta_item.lit_expr())
            && self.match_node(o.meta_item_args(), meta_item.meta_item_args())
            && self.match_node(o.path(), meta_item.path());
        self.matching_visitor.set_result(result);
    }

    pub fn visit_meta_item_args(&mut self, o: &RsMetaItemArgs) {
        let Some(meta_item_args) = self.get_element::<RsMetaItemArgs>() else {
            return;
        };
        let result = self.match_in_any_order(
            nodes(o.meta_item_list()),
            nodes(meta_item_args.meta_item_list()),
        );
        self.matching_visitor.set_result(result);
    }

    pub fn visit_path_type(&mut self, o: &RsPathType) {
        let Some(path) = self.get_element::<RsPathType>() else {
            return;
        };
        let result = self.match_node(o.path(), path.path());
        self.matching_visitor.set_result(result);
    }

    pub fn visit_path(&mut self, o: &RsPath) {
        let Some(path) = self.get_element::<RsPath>() else {
            return;
        };
        let result = self.match_identifier(
            token(o.identifier()).as_ref(),
            token(path.identifier()).as_ref(),
        ) && self.match_node(o.type_argument_list(), path.type_argument_list())
            && self.match_node(o.value_parameter_list(), path.value_parameter_list())
            && self.match_node(o.path(), path.path());
        self.matching_visitor.set_result(result);
    }

    pub fn visit_lit_expr(&mut self, o: &RsLitExpr) {
        let Some(lit_expr) = self.get_element::<RsLitExpr>() else {
            return;
        };
        let result = LiteralValues::of(o) == LiteralValues::of(&lit_expr);
        self.matching_visitor.set_result(result);
    }

    fn match_outer_attr_list(&mut self, e1: &impl AstNode, e2: &impl AstNode) -> bool {
        self.match_in_any_order(
            nodes(support::children::<RsOuterAttr>(e1.syntax())),
            nodes(support::children::<RsOuterAttr>(e2.syntax())),
        )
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

fn vis(owner: &impl AstNode) -> Option<RsVis> {
    support::child(owner.syntax())
}

fn union(struct_item: &RsStructItem) -> Option<SyntaxElement> {
    token(support::token(
        struct_item.syntax(),
        SyntaxKind::UNION.raw(),
    ))
}

#[cfg(test)]
mod tests {
    use rover_base::ids::FileId;
    use rover_syntax::parser::parse_file;

    use super::*;

    fn literal(text: &str) -> LiteralValues {
        let parse = parse_file(&format!("const X: u8 = {text};"), FileId(0));
        let lit_expr = parse
            .syntax_node()
            .descendants()
            .find_map(RsLitExpr::cast)
            .expect("invariant: the source has a literal");
        LiteralValues::of(&lit_expr)
    }

    #[test]
    fn literal_values_ignore_suffix_and_radix() {
        assert!(literal("0x10") == literal("16u8"));
        assert!(literal("1_0") != literal("11"));
        assert!(literal("true") != literal("false"));
    }

    #[test]
    fn literal_kinds_are_distinguished() {
        assert!(literal("'a'") != literal("\"a\""));
        assert!(literal("\"a\"") == literal("\"\\u{61}\""));
        assert!(literal("1.5") != literal("1"));
    }
}
