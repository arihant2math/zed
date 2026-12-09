//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/RsMoveLeftRightHandler.kt

use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsArrayExpr, RsFormatMacroArgument, RsLifetimeParamBounds, RsMetaItemArgs, RsTraitType,
    RsTupleExpr, RsTupleFields, RsTupleType, RsTypeParamBounds, RsTypeParameterList, RsUseGroup,
    RsValueArgumentList, RsValueParameterList, RsVecMacroArgument, RsWhereClause,
};
use rover_syntax::red::SyntaxNode;

/// Provides the elements that "Move Element Left/Right" swaps: arguments, parameters, tuple
/// elements, bounds, use group members and similar comma-separated lists.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsMoveLeftRightHandler;

impl RsMoveLeftRightHandler {
    /// The sub-elements of `element` that can be moved left or right, or an empty list if
    /// `element` has none.
    pub fn get_movable_sub_elements(&self, _db: &RoverDb, element: &SyntaxNode) -> Vec<SyntaxNode> {
        use SyntaxKind::*;

        let Some(kind) = SyntaxKind::from_raw(element.kind()) else {
            return Vec::new();
        };
        let element = element.clone();
        match kind {
            ARRAY_EXPR => movable(element, |it: RsArrayExpr| {
                if it.semicolon().is_some() {
                    Vec::new()
                } else {
                    nodes(it.expr_list())
                }
            }),
            FORMAT_MACRO_ARGUMENT => movable(element, |it: RsFormatMacroArgument| {
                nodes(it.format_macro_arg_list())
            }),
            LIFETIME_PARAM_BOUNDS => movable(element, |it: RsLifetimeParamBounds| {
                nodes(it.lifetime_list())
            }),
            META_ITEM_ARGS => movable(element, |it: RsMetaItemArgs| {
                let mut elements = nodes(it.meta_item_list());
                elements.extend(nodes(it.lit_expr_list()));
                elements
            }),
            TRAIT_TYPE => movable(element, |it: RsTraitType| nodes(it.polybound_list())),
            TUPLE_EXPR => movable(element, |it: RsTupleExpr| nodes(it.expr_list())),
            TUPLE_TYPE => movable(element, |it: RsTupleType| nodes(it.type_reference_list())),
            TUPLE_FIELDS => movable(element, |it: RsTupleFields| {
                nodes(it.tuple_field_decl_list())
            }),
            TYPE_PARAM_BOUNDS => {
                movable(element, |it: RsTypeParamBounds| nodes(it.polybound_list()))
            }
            TYPE_PARAMETER_LIST => movable(element, |it: RsTypeParameterList| {
                let parameters = [
                    LIFETIME_PARAMETER.raw(),
                    TYPE_PARAMETER.raw(),
                    CONST_PARAMETER.raw(),
                ];
                it.syntax()
                    .children()
                    .filter(|child| parameters.contains(&child.kind()))
                    .collect()
            }),
            USE_GROUP => movable(element, |it: RsUseGroup| nodes(it.use_speck_list())),
            VALUE_ARGUMENT_LIST => {
                movable(element, |it: RsValueArgumentList| nodes(it.expr_list()))
            }
            VALUE_PARAMETER_LIST => movable(element, |it: RsValueParameterList| {
                nodes(it.value_parameter_list())
            }),
            VEC_MACRO_ARGUMENT => movable(element, |it: RsVecMacroArgument| {
                if it.semicolon().is_none() {
                    nodes(it.expr_list())
                } else {
                    Vec::new()
                }
            }),
            WHERE_CLAUSE => movable(element, |it: RsWhereClause| nodes(it.where_pred_list())),
            _ => Vec::new(),
        }
    }
}

fn movable<N: AstNode>(
    element: SyntaxNode,
    sub_elements: impl FnOnce(N) -> Vec<SyntaxNode>,
) -> Vec<SyntaxNode> {
    N::cast(element).map(sub_elements).unwrap_or_default()
}

fn nodes<N: AstNode>(children: impl Iterator<Item = N>) -> Vec<SyntaxNode> {
    children.map(|it| it.syntax().clone()).collect()
}
