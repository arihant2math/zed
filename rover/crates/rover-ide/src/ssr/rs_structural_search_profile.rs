//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/ssr/RsStructuralSearchProfile.kt

use std::any::TypeId;

use rover_base::bundle::RsBundle;
use rover_base::constants::{RsFileType, RsLanguage};
use rover_base::experiments::{Experiments, RsExperiments};
use rover_core::psi::rs_recursive_visitor::RsRecursiveVisitor;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::red::{SyntaxElement, SyntaxNode};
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

    fn check_search_pattern(&self, pattern: &dyn CompiledPattern)
    -> Result<(), MalformedPatternException>;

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
        db: &RoverDb,
        text: &str,
        context: PatternTreeContext,
        file_type: &str,
        language: &str,
        context_id: Option<&str>,
        physical: bool,
    ) -> Vec<SyntaxNode> {
        todo!()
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
        todo!()
    }

    fn check_search_pattern(
        &self,
        pattern: &dyn CompiledPattern,
    ) -> Result<(), MalformedPatternException> {
        todo!()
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
        todo!()
    }
}

impl Default for RustValidator {
    fn default() -> RustValidator {
        RustValidator::new()
    }
}

impl RsRecursiveVisitor for RustValidator {
    fn visit_element(&mut self, element: &SyntaxElement) {
        todo!()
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
        todo!()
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
        todo!()
    }

    fn set_handler(&mut self, element: &SyntaxElement, handler: MatchingHandler) {
        todo!()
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
        todo!()
    }
}
