//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/search/RsUsageTypeProvider.kt

use rover_core::macros::{RsExpandedElementPsiElementExt, RsExpandedElementSyntaxTokenExt};
use rover_core::psi::attr_cache::AttrCache;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsCallExpr, RsDotExpr, RsExpr, RsFieldLookup, RsFormatMacroArg, RsImplItem, RsMacroCall,
    RsMetaItem, RsMethodCall, RsModDeclItem, RsPatBinding, RsPath, RsPathExpr, RsPathType,
    RsStructLiteral, RsStructLiteralField, RsTraitRef, RsUseSpeck, RsValueArgumentList,
};
use rover_syntax::red::SyntaxElement;

use crate::framework::UsageType;

/// Classifies usages found by find usages into groups such as "function call" or "type
/// reference".
#[derive(Debug, Clone, Copy, Default)]
pub struct RsUsageTypeProvider;

impl RsUsageTypeProvider {
    const IMPL: UsageType = UsageType::new("impl");

    const TYPE_REFERENCE: UsageType = UsageType::new("type reference");
    const TRAIT_REFERENCE: UsageType = UsageType::new("trait reference");

    const EXPR: UsageType = UsageType::new("expr");
    const DOT_EXPR: UsageType = UsageType::new("dot expr");

    const FUNCTION_CALL: UsageType = UsageType::new("function call");
    const METHOD_CALL: UsageType = UsageType::new("method call");
    const ARGUMENT: UsageType = UsageType::new("argument");

    const MACRO_CALL: UsageType = UsageType::new("macro call");
    const MACRO_ARGUMENT: UsageType = UsageType::new("macro argument");

    const INIT_STRUCT: UsageType = UsageType::new("init struct");
    const INIT_FIELD: UsageType = UsageType::new("init field");

    const PAT_BINDING: UsageType = UsageType::new("variable binding");

    const FIELD: UsageType = UsageType::new("field");

    const META_ITEM: UsageType = UsageType::new("meta item");

    const USE: UsageType = UsageType::new("use");
    const MOD: UsageType = UsageType::new("mod");

    pub fn get_usage_type(&self, db: &RoverDb, element: &SyntaxElement) -> Option<UsageType> {
        let expansion = match element {
            SyntaxElement::Token(token) => token.find_expansion_elements(db, &AttrCache::NoCache),
            SyntaxElement::Node(node) => PsiNode::new(RsNode::from(node.clone()))
                .find_expansion_elements(db, &AttrCache::NoCache),
        };
        let refined = expansion
            .and_then(|tokens| tokens.into_iter().next())
            .and_then(|token| token.parent())
            .map_or_else(|| element.clone(), SyntaxElement::Node);
        let parent = go_up::<RsPath>(refined)?;

        if is::<RsPathType>(&parent) {
            let in_impl = parent
                .parent()
                .is_some_and(|it| RsImplItem::can_cast(it.kind()));
            Some(if in_impl {
                Self::IMPL
            } else {
                Self::TYPE_REFERENCE
            })
        } else if is::<RsPathExpr>(&parent) {
            let outer = go_up::<RsPathExpr>(parent)?;
            if is::<RsDotExpr>(&outer) {
                Some(Self::DOT_EXPR)
            } else if is::<RsCallExpr>(&outer) {
                Some(Self::FUNCTION_CALL)
            } else if is::<RsValueArgumentList>(&outer) {
                Some(Self::ARGUMENT)
            } else if is::<RsFormatMacroArg>(&outer) {
                Some(Self::MACRO_ARGUMENT)
            } else if is::<RsExpr>(&outer) {
                Some(Self::EXPR)
            } else {
                None
            }
        } else if is::<RsUseSpeck>(&parent) {
            Some(Self::USE)
        } else if is::<RsStructLiteral>(&parent) {
            Some(Self::INIT_STRUCT)
        } else if is::<RsStructLiteralField>(&parent) {
            Some(Self::INIT_FIELD)
        } else if is::<RsTraitRef>(&parent) {
            Some(Self::TRAIT_REFERENCE)
        } else if is::<RsMethodCall>(&parent) {
            Some(Self::METHOD_CALL)
        } else if is::<RsMetaItem>(&parent) {
            Some(Self::META_ITEM)
        } else if is::<RsFieldLookup>(&parent) {
            Some(Self::FIELD)
        } else if is::<RsMacroCall>(&parent) {
            Some(Self::MACRO_CALL)
        } else if is::<RsPatBinding>(&parent) {
            Some(Self::PAT_BINDING)
        } else if parent
            .parent()
            .is_some_and(|it| RsModDeclItem::can_cast(it.kind()))
        {
            Some(Self::MOD)
        } else {
            None
        }
    }
}

fn is<N: AstNode>(element: &SyntaxElement) -> bool {
    N::can_cast(element.kind())
}

fn go_up<N: AstNode>(mut context: SyntaxElement) -> Option<SyntaxElement> {
    while is::<N>(&context) {
        context = SyntaxElement::Node(context.parent()?);
    }
    Some(context)
}
