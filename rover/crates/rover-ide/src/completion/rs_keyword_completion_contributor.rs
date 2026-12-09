//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsKeywordCompletionContributor.kt

use std::sync::Arc;

use rover_core::lang_core::{DbPsiPattern, RsPsiPattern};
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::pattern::{ProcessingContext, PsiPattern};
use rover_syntax::token_set::TokenSet;
use rover_syntax::token_type::RS_COMMENTS;

use crate::completion::rs_completion_contributor::{RsCompletionContributor, extend_with_db_pattern};
use crate::completion::rs_keyword_completion_provider::RsKeywordCompletionProvider;
use crate::framework::completion::{
    CompletionContributor, CompletionParameters, CompletionProvider, CompletionProviders,
    CompletionResultSet, CompletionType, InsertionContext, LookupElement,
};

/// Completes Rust keywords.
pub struct RsKeywordCompletionContributor {
    providers: CompletionProviders,
}

impl RsKeywordCompletionContributor {
    pub const CONDITION_KEYWORDS: &'static [&'static str] = &["if", "match"];

    /// The tokens that can be a part of a visibility modifier.
    pub const RS_VIS_ALLOWED_TOKENS: TokenSet = TokenSet::new(&[
        SyntaxKind::PUB.raw(),
        SyntaxKind::LPAREN.raw(),
        SyntaxKind::SUPER.raw(),
        SyntaxKind::CRATE.raw(),
        SyntaxKind::SELF.raw(),
        SyntaxKind::COLONCOLON.raw(),
        SyntaxKind::IN.raw(),
        SyntaxKind::PATH.raw(),
        SyntaxKind::IDENTIFIER.raw(),
        SyntaxKind::RPAREN.raw(),
        SyntaxKind::WHITE_SPACE.raw(),
        SyntaxKind::ERROR.raw(),
    ])
    .union(RS_COMMENTS);

    pub fn new() -> RsKeywordCompletionContributor {
        let mut providers = CompletionProviders::new();
        let basic = Some(CompletionType::Basic);
        let mut extend = |pattern: PsiPattern, provider: Arc<dyn CompletionProvider>| {
            providers.extend(basic, pattern, provider);
        };
        let keywords = |keywords: &[&str]| Arc::new(RsKeywordCompletionProvider::new(keywords));

        extend(
            RsPsiPattern::declaration_pattern(),
            keywords(&[
                "const", "async", "enum", "extern", "fn", "impl", "mod", "static", "struct",
                "trait", "type", "union", "unsafe", "use",
            ]),
        );
        extend(
            Self::after_vis_declaration_pattern(),
            keywords(&[
                "const", "async", "enum", "extern", "fn", "mod", "static", "struct", "trait",
                "type", "union", "unsafe", "use",
            ]),
        );
        extend(Self::extern_declaration_pattern(), keywords(&["crate", "fn"]));
        extend(
            Self::unsafe_declaration_pattern(),
            keywords(&["fn", "impl", "trait", "extern"]),
        );
        extend(Self::new_code_statement_pattern(), keywords(&["return", "let"]));
        extend(Self::let_pattern(), keywords(&["mut"]));
        extend(Self::loop_flow_command_pattern(), keywords(&["break", "continue"]));
        extend(Self::where_pattern(), keywords(&["where"]));
        extend(Self::const_parameter_beginning_pattern(), keywords(&["const"]));
        extend(Self::inherent_impl_declaration_pattern(), keywords(&["async"]));
        extend(Self::struct_literal_path_pattern(), keywords(&["async"]));
        extend(
            Self::trait_or_impl_declaration_pattern(),
            keywords(&["const", "fn", "type", "unsafe"]),
        );
        extend(Self::unsafe_trait_or_impl_declaration_pattern(), keywords(&["fn"]));
        extend(Self::async_declaration_pattern(), keywords(&["fn"]));
        extend(
            Self::after_vis_inherent_impl_declaration_pattern(),
            keywords(&["const", "fn", "type", "unsafe"]),
        );
        extend(Self::as_pattern(), keywords(&["as"]));

        extend(Self::if_else_pattern(), Arc::new(ElseCompletionProvider));
        extend(Self::after_let_decl(), Arc::new(LetElseCompletionProvider));
        extend(
            Self::path_expression_pattern(),
            Arc::new(ConditionKeywordsCompletionProvider),
        );
        extend(
            Self::path_expression_pattern(),
            Arc::new(AsyncBlockCompletionProvider),
        );

        extend(Self::path_type_pattern(), Arc::new(FnTypeCompletionProvider));

        extend(Self::after_if_or_while_pattern(), keywords(&["let"]));
        extend_with_db_pattern(
            &mut providers,
            basic,
            Self::after_impl_trait_pattern(),
            keywords(&["for"]),
        );

        RsKeywordCompletionContributor { providers }
    }

    /// An `if`/`match`/`else if` keyword followed by ` f {  }`, where `f` is replaced by a
    /// template.
    fn condition_lookup_element(keyword: &str) -> LookupElement {
        todo!()
    }

    fn condition_lookup_element_handle_insert(context: &mut InsertionContext<'_>, keyword: &str) {
        todo!()
    }

    /// A keyword followed by a block, like `async {  }`.
    fn lambda_lookup_element(lookup_string: &str) -> LookupElement {
        todo!()
    }

    fn else_lookup_element() -> LookupElement {
        todo!()
    }

    fn after_use_item_without_grouping_without_wildcard() -> PsiPattern {
        todo!()
    }

    fn inside_use_group_after_identifier_without_wildcard() -> PsiPattern {
        todo!()
    }

    fn after_vis_declaration_pattern() -> PsiPattern {
        RsPsiPattern::base_declaration_pattern().and(Self::after_vis())
    }

    fn extern_declaration_pattern() -> PsiPattern {
        RsPsiPattern::base_declaration_pattern().and(Self::statement_beginning_pattern(&["extern"]))
    }

    fn unsafe_declaration_pattern() -> PsiPattern {
        RsPsiPattern::base_declaration_pattern().and(Self::statement_beginning_pattern(&["unsafe"]))
    }

    fn new_code_statement_pattern() -> PsiPattern {
        Self::base_code_statement_pattern().and(Self::statement_beginning_pattern(&[]))
    }

    fn let_pattern() -> PsiPattern {
        Self::base_code_statement_pattern().and(Self::statement_beginning_pattern(&["let"]))
    }

    fn loop_flow_command_pattern() -> PsiPattern {
        RsPsiPattern::in_any_loop()
            .and(Self::new_code_statement_pattern().or(Self::path_expression_pattern()))
    }

    fn base_code_statement_pattern() -> PsiPattern {
        todo!()
    }

    fn statement_beginning_pattern(start_words: &[&str]) -> PsiPattern {
        todo!()
    }

    fn if_else_pattern() -> PsiPattern {
        todo!()
    }

    fn as_pattern() -> PsiPattern {
        todo!()
    }

    fn after_let_decl() -> PsiPattern {
        todo!()
    }

    fn where_pattern() -> PsiPattern {
        todo!()
    }

    fn path_expression_pattern() -> PsiPattern {
        todo!()
    }

    fn path_type_pattern() -> PsiPattern {
        todo!()
    }

    fn const_parameter_beginning_pattern() -> PsiPattern {
        todo!()
    }

    fn trait_or_impl_declaration_pattern() -> PsiPattern {
        RsPsiPattern::base_trait_or_impl_declaration().and(Self::statement_beginning_pattern(&[]))
    }

    fn inherent_impl_declaration_pattern() -> PsiPattern {
        RsPsiPattern::base_inherent_impl_declaration_pattern()
            .and(Self::statement_beginning_pattern(&[]))
    }

    fn struct_literal_path_pattern() -> PsiPattern {
        todo!()
    }

    fn async_declaration_pattern() -> PsiPattern {
        RsPsiPattern::base_declaration_pattern()
            .or(RsPsiPattern::base_inherent_impl_declaration_pattern())
            .and(Self::statement_beginning_pattern(&["async"]))
    }

    fn unsafe_trait_or_impl_declaration_pattern() -> PsiPattern {
        RsPsiPattern::base_trait_or_impl_declaration()
            .and(Self::statement_beginning_pattern(&["unsafe"]))
    }

    fn after_vis_inherent_impl_declaration_pattern() -> PsiPattern {
        RsPsiPattern::base_inherent_impl_declaration_pattern().and(Self::after_vis())
    }

    fn after_if_or_while_pattern() -> PsiPattern {
        Self::after_if_pattern().or(Self::after_while_pattern())
    }

    fn after_if_pattern() -> PsiPattern {
        todo!()
    }

    fn after_while_pattern() -> PsiPattern {
        todo!()
    }

    /// After `impl Trait` in an impl header; in dumb mode the path is assumed to be a trait.
    fn after_impl_trait_pattern() -> DbPsiPattern {
        todo!()
    }

    /// After a `pub` visibility modifier.
    fn after_vis() -> PsiPattern {
        todo!()
    }

    /// After a leaf that ends an expression.
    fn after_expr() -> PsiPattern {
        todo!()
    }
}

impl Default for RsKeywordCompletionContributor {
    fn default() -> RsKeywordCompletionContributor {
        RsKeywordCompletionContributor::new()
    }
}

impl CompletionContributor for RsKeywordCompletionContributor {
    fn fill_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        result: &mut CompletionResultSet,
    ) {
        let mut result = RsCompletionContributor::with_rust_sorter(parameters, result);
        self.providers
            .fill_completion_variants(db, parameters, &mut result);
    }
}

/// Completes `else` (preferred) and `else if` after the block of an `if`.
struct ElseCompletionProvider;

impl CompletionProvider for ElseCompletionProvider {
    fn add_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        todo!()
    }
}

/// Completes `else` after the initializer of a `let` declaration.
struct LetElseCompletionProvider;

impl CompletionProvider for LetElseCompletionProvider {
    fn add_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        todo!()
    }
}

/// Completes the [`RsKeywordCompletionContributor::CONDITION_KEYWORDS`] in path expressions.
struct ConditionKeywordsCompletionProvider;

impl CompletionProvider for ConditionKeywordsCompletionProvider {
    fn add_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        todo!()
    }
}

/// Completes `async {  }` in path expressions.
struct AsyncBlockCompletionProvider;

impl CompletionProvider for AsyncBlockCompletionProvider {
    fn add_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        todo!()
    }
}

/// Completes the function pointer type `fn()` in type paths.
struct FnTypeCompletionProvider;

impl CompletionProvider for FnTypeCompletionProvider {
    fn add_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        todo!()
    }
}
