//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/ssr/RsStructuralSearchProfile.kt

use std::any::TypeId;

use rover_base::bundle::RsBundle;
use rover_base::constants::{RsFileType, RsLanguage};
use rover_base::experiments::{Experiments, RsExperiments};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::psi::rs_recursive_visitor::RsRecursiveVisitor;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsExpr, RsPat, RsStmt};
use rover_syntax::parser::parse_file_with_origin;
use rover_syntax::red::{SyntaxElement, SyntaxNode, TreeOrigin};
use thiserror::Error;

use crate::ssr::rs_compiling_visitor::{GlobalCompilingVisitor, RsCompilingVisitor};
use crate::ssr::rs_matching_visitor::{GlobalMatchingVisitor, MatchingHandler, RsMatchingVisitor};
use crate::ssr::rs_predefined_configurations::RsPredefinedConfigurations;
use crate::template::rs_context_type::RsContextType;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct MalformedPatternException(pub String);

/// The context a pattern text is parsed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PatternTreeContext {
    Block,
    Class,
    Generic,
}

/// A search template, which is what the platform shows in its list of templates.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Configuration {
    pub name: String,
    pub ref_name: String,
    pub pattern: String,
    pub category: String,
    pub file_type: String,
}

impl Configuration {
    pub fn new(
        name: String,
        ref_name: &str,
        pattern: &str,
        category: &str,
        file_type: &str,
    ) -> Configuration {
        Configuration {
            name,
            ref_name: ref_name.to_owned(),
            pattern: pattern.to_owned(),
            category: category.to_owned(),
            file_type: file_type.to_owned(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct ReplaceOptions {
    pub replacement: String,
}

/// Decides which parts of the tree take part in matching.
pub trait MatchingStrategy {
    fn continue_matching(&self, start: Option<&SyntaxElement>) -> bool;

    fn should_skip(
        &self,
        element: Option<&SyntaxElement>,
        element_to_match_with: Option<&SyntaxElement>,
    ) -> bool;
}

#[derive(Debug, Clone, Copy)]
pub struct NodeFilter(pub fn(&SyntaxElement) -> bool);

impl NodeFilter {
    pub fn accepts(&self, element: &SyntaxElement) -> bool {
        (self.0)(element)
    }
}

/// A compiled search pattern: the pattern tree with a matching handler per element.
pub trait CompiledPattern {
    fn strategy(&self) -> &dyn MatchingStrategy;

    /// The roots of the pattern tree.
    fn nodes(&self) -> &[SyntaxNode];

    fn handler(&self, element: &SyntaxElement) -> MatchingHandler;

    fn set_handler(&mut self, element: &SyntaxElement, handler: MatchingHandler);

    fn typed_var_prefixes(&self) -> &'static [&'static str];

    fn is_typed_var(&self, str: &str) -> bool;

    fn typed_var_string(&self, element: &SyntaxElement) -> String {
        element.text()
    }
}

/// The language support of the structural search and replace platform.
pub trait StructuralSearchProfile {
    fn is_my_language(&self, language: &str) -> bool;

    fn default_file_type<'a>(&self, file_type: Option<&'a str>) -> Option<&'a str>;

    fn template_context_type_class(&self) -> TypeId;

    fn compile(&self, elements: &[SyntaxNode], global_visitor: &mut dyn GlobalCompilingVisitor);

    fn create_matching_visitor<'a>(
        &self,
        global_visitor: &'a mut dyn GlobalMatchingVisitor,
    ) -> RsMatchingVisitor<'a>;

    fn predefined_templates(&self) -> Vec<Configuration>;

    fn is_identifier(&self, element: Option<&SyntaxElement>) -> bool;

    fn create_compiled_pattern(&self) -> RsCompiledPattern;

    #[allow(clippy::too_many_arguments)]
    fn create_pattern_tree(
        &self,
        db: &RoverDb,
        text: &str,
        context: PatternTreeContext,
        file_type: &str,
        language: &str,
        context_id: Option<&str>,
        physical: bool,
    ) -> Vec<SyntaxNode>;

    fn check_search_pattern(
        &self,
        pattern: &dyn CompiledPattern,
    ) -> Result<(), MalformedPatternException>;

    fn check_replacement_pattern(
        &self,
        db: &RoverDb,
        options: &ReplaceOptions,
    ) -> Result<(), MalformedPatternException>;
}

pub struct RsStructuralSearchProfile;

impl RsStructuralSearchProfile {
    pub const TYPED_VAR_PREFIX: &'static str = "_____";

    /// The pattern tree the platform's default parser builds for `text`.
    fn parse_pattern_tree(
        _db: &RoverDb,
        text: &str,
        _context: PatternTreeContext,
        _file_type: &str,
        _language: &str,
        _context_id: Option<&str>,
        _physical: bool,
    ) -> Vec<SyntaxElement> {
        let file = parse_file_with_origin(text, TreeOrigin::synthetic()).syntax_node();
        file.children_with_tokens()
            .filter(|child| child.kind() != SyntaxKind::WHITE_SPACE.raw())
            .collect()
    }
}

impl StructuralSearchProfile for RsStructuralSearchProfile {
    fn is_my_language(&self, language: &str) -> bool {
        if !Experiments::is_feature_enabled(RsExperiments::SSR) {
            return false;
        }
        language == RsLanguage::ID
    }

    fn default_file_type<'a>(&self, file_type: Option<&'a str>) -> Option<&'a str> {
        if !Experiments::is_feature_enabled(RsExperiments::SSR) {
            return None;
        }
        Some(file_type.unwrap_or(RsFileType::NAME))
    }

    fn template_context_type_class(&self) -> TypeId {
        TypeId::of::<RsContextType>()
    }

    fn compile(&self, elements: &[SyntaxNode], global_visitor: &mut dyn GlobalCompilingVisitor) {
        RsCompilingVisitor::new(global_visitor).compile(Some(elements));
    }

    fn create_matching_visitor<'a>(
        &self,
        global_visitor: &'a mut dyn GlobalMatchingVisitor,
    ) -> RsMatchingVisitor<'a> {
        RsMatchingVisitor::new(global_visitor)
    }

    fn predefined_templates(&self) -> Vec<Configuration> {
        if !Experiments::is_feature_enabled(RsExperiments::SSR) {
            return Vec::new();
        }
        RsPredefinedConfigurations::create_predefined_templates()
    }

    fn is_identifier(&self, element: Option<&SyntaxElement>) -> bool {
        element.is_some_and(|element| element.kind() == SyntaxKind::IDENTIFIER.raw())
    }

    fn create_compiled_pattern(&self) -> RsCompiledPattern {
        RsCompiledPattern::new()
    }

    fn create_pattern_tree(
        &self,
        db: &RoverDb,
        text: &str,
        context: PatternTreeContext,
        file_type: &str,
        language: &str,
        context_id: Option<&str>,
        physical: bool,
    ) -> Vec<SyntaxNode> {
        let mut pattern_tree =
            Self::parse_pattern_tree(db, text, context, file_type, language, context_id, physical);
        let starts_with_error = |tree: &[SyntaxElement]| {
            tree.first()
                .is_some_and(|element| element.kind() == SyntaxKind::ERROR.raw())
        };
        let is_leaf_before_error = pattern_tree.len() > 1
            && matches!(pattern_tree[0], SyntaxElement::Token(_))
            && pattern_tree[1].kind() == SyntaxKind::ERROR.raw();
        let starts_with_dummy_block = pattern_tree
            .first()
            .is_some_and(|element| element.kind() == SyntaxKind::DUMMY_BLOCK.raw());
        if starts_with_error(&pattern_tree) || is_leaf_before_error || starts_with_dummy_block {
            pattern_tree = RsPsiFactory::new()
                .create_block_expr(text)
                .syntax()
                .first_child_or_token()
                .and_then(SyntaxElement::into_node)
                .map(|block| block.children().map(SyntaxElement::Node).collect())
                .unwrap_or_default();
        }
        pattern_tree
            .into_iter()
            .filter_map(SyntaxElement::into_node)
            .collect()
    }

    fn check_search_pattern(
        &self,
        pattern: &dyn CompiledPattern,
    ) -> Result<(), MalformedPatternException> {
        let mut visitor = RustValidator::new();
        for node in pattern.nodes() {
            visitor.visit_element(&SyntaxElement::Node(node.clone()));
        }
        visitor.into_result()
    }

    fn check_replacement_pattern(
        &self,
        _db: &RoverDb,
        _options: &ReplaceOptions,
    ) -> Result<(), MalformedPatternException> {
        Err(MalformedPatternException(RsBundle::message(
            "ssr.unsupported.replace.template",
            &[],
        )))
    }
}

/// Rejects the elements that a search pattern cannot contain.
pub struct RustValidator {
    pub invalid: NodeFilter,
    error: Option<MalformedPatternException>,
}

impl RustValidator {
    pub fn new() -> RustValidator {
        RustValidator {
            invalid: NodeFilter(RustValidator::is_invalid),
            error: None,
        }
    }

    /// The error of the first unsupported element visited, if any.
    pub fn into_result(self) -> Result<(), MalformedPatternException> {
        self.error.map_or(Ok(()), Err)
    }

    fn is_invalid(element: &SyntaxElement) -> bool {
        use SyntaxKind::*;

        let kind = element.kind();
        let is_generic_declaration = [
            FUNCTION,
            ENUM_ITEM,
            TRAIT_ITEM,
            IMPL_ITEM,
            TRAIT_ALIAS,
            TYPE_ALIAS,
        ]
        .iter()
        .any(|declaration| kind == declaration.raw());
        is_generic_declaration
            || kind == MACRO.raw()
            || kind == ALIAS.raw()
            || RsStmt::can_cast(kind)
            || (RsExpr::can_cast(kind) && kind != LIT_EXPR.raw())
            || kind == BLOCK.raw()
            || RsPat::can_cast(kind)
    }
}

impl Default for RustValidator {
    fn default() -> RustValidator {
        RustValidator::new()
    }
}

impl RsRecursiveVisitor for RustValidator {
    fn visit_element(&mut self, element: &SyntaxElement) {
        if self.error.is_some() {
            return;
        }
        if self.invalid.accepts(element) {
            self.error = Some(MalformedPatternException(RsBundle::message(
                "ssr.unsupported.search.template",
                &[],
            )));
            return;
        }
        self.visit_children(element);
    }
}

pub struct RsCompiledPattern {
    nodes: Vec<SyntaxNode>,
    handlers: rustc_hash::FxHashMap<SyntaxElement, MatchingHandler>,
    strategy: RsMatchingStrategy,
}

struct RsMatchingStrategy;

impl MatchingStrategy for RsMatchingStrategy {
    fn continue_matching(&self, start: Option<&SyntaxElement>) -> bool {
        start.is_some_and(|start| SyntaxKind::from_raw(start.kind()).is_some())
    }

    fn should_skip(
        &self,
        _element: Option<&SyntaxElement>,
        _element_to_match_with: Option<&SyntaxElement>,
    ) -> bool {
        false
    }
}

impl RsCompiledPattern {
    pub fn new() -> RsCompiledPattern {
        RsCompiledPattern {
            nodes: Vec::new(),
            handlers: Default::default(),
            strategy: RsMatchingStrategy,
        }
    }
}

impl Default for RsCompiledPattern {
    fn default() -> RsCompiledPattern {
        RsCompiledPattern::new()
    }
}

impl CompiledPattern for RsCompiledPattern {
    fn strategy(&self) -> &dyn MatchingStrategy {
        &self.strategy
    }

    fn nodes(&self) -> &[SyntaxNode] {
        &self.nodes
    }

    fn handler(&self, element: &SyntaxElement) -> MatchingHandler {
        self.handlers
            .get(element)
            .cloned()
            .unwrap_or(MatchingHandler::Simple)
    }

    fn set_handler(&mut self, element: &SyntaxElement, handler: MatchingHandler) {
        self.handlers.insert(element.clone(), handler);
    }

    fn typed_var_prefixes(&self) -> &'static [&'static str] {
        &[RsStructuralSearchProfile::TYPED_VAR_PREFIX]
    }

    fn is_typed_var(&self, str: &str) -> bool {
        match str.strip_prefix('@') {
            _ if str.is_empty() => false,
            Some(rest) => rest.starts_with(RsStructuralSearchProfile::TYPED_VAR_PREFIX),
            None => str.starts_with(RsStructuralSearchProfile::TYPED_VAR_PREFIX),
        }
    }

    fn typed_var_string(&self, element: &SyntaxElement) -> String {
        let text = element.text();
        let text = if element.kind() == SyntaxKind::LIFETIME.raw() {
            text.chars().skip(1).collect()
        } else {
            text
        };
        text.strip_prefix('@')
            .map_or_else(|| text.clone(), str::to_owned)
    }
}
