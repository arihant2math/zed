//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsCompletionContributor.kt

use std::sync::{Arc, LazyLock};

use rover_core::lang_core::{DbPsiPattern, RsPsiPattern};
use rover_db::RoverDb;
use rover_syntax::pattern::ProcessingContext;

use crate::completion::lint::{RsClippyLintCompletionProvider, RsRustcLintCompletionProvider};
use crate::completion::rs_attribute_completion_provider::RsAttributeCompletionProvider;
use crate::completion::rs_await_completion_provider::RsAwaitCompletionProvider;
use crate::completion::rs_bool_completion_provider::RsBoolCompletionProvider;
use crate::completion::rs_build_script_cargo_instruction_completion_provider::RsBuildScriptCargoInstructionCompletionProvider;
use crate::completion::rs_cfg_attribute_completion_provider::RsCfgAttributeCompletionProvider;
use crate::completion::rs_cfg_panic_completion_provider::RsCfgPanicCompletionProvider;
use crate::completion::rs_chrono_format_completion_provider::RsChronoFormatCompletionProvider;
use crate::completion::rs_common_completion_provider::RsCommonCompletionProvider;
use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::completion::rs_crate_type_attr_completion_provider::RsCrateTypeAttrCompletionProvider;
use crate::completion::rs_derive_completion_provider::RsDeriveCompletionProvider;
use crate::completion::rs_extern_abi_completion_provider::RsExternAbiCompletionProvider;
use crate::completion::rs_fn_main_completion_provider::RsFnMainCompletionProvider;
use crate::completion::rs_fragment_specifier_completion_provider::RsFragmentSpecifierCompletionProvider;
use crate::completion::rs_full_macro_argument_completion_provider::RsFullMacroArgumentCompletionProvider;
use crate::completion::rs_impl_trait_member_completion_provider::RsImplTraitMemberCompletionProvider;
use crate::completion::rs_lambda_expr_completion_provider::RsLambdaExprCompletionProvider;
use crate::completion::rs_literal_suffix_completion_provider::RsLiteralSuffixCompletionProvider;
use crate::completion::rs_macro_completion_provider::RsMacroCompletionProvider;
use crate::completion::rs_partial_macro_argument_completion_provider::RsPartialMacroArgumentCompletionProvider;
use crate::completion::rs_primitive_type_completion_provider::RsPrimitiveTypeCompletionProvider;
use crate::completion::rs_repr_completion_provider::RsReprCompletionProvider;
use crate::completion::rs_self_parameter_completion_provider::RsSelfParameterCompletionProvider;
use crate::completion::rs_static_lifetime_completion_provider::RsStaticLifetimeCompletionProvider;
use crate::completion::rs_struct_pat_rest_completion_provider::RsStructPatRestCompletionProvider;
use crate::completion::rs_tuple_field_completion_provider::RsTupleFieldCompletionProvider;
use crate::completion::rs_vis_restriction_completion_provider::RsVisRestrictionCompletionProvider;
use crate::completion::rs_visibility_completion_provider::RsVisibilityCompletionProvider;
use crate::completion::sort::RsCompletionWeigher;
use crate::framework::completion::{
    CompletionContributor, CompletionInitializationContext, CompletionParameters,
    CompletionProvider, CompletionProviders, CompletionResultSet, CompletionType, LookupElement,
    LookupElementWeigher,
};
use crate::framework::prefix_matcher::CamelHumpMatcher;

/// The contributor of all Rust completions except keywords.
pub struct RsCompletionContributor {
    providers: CompletionProviders,
}

impl RsCompletionContributor {
    pub fn new() -> RsCompletionContributor {
        let mut contributor = RsCompletionContributor {
            providers: CompletionProviders::new(),
        };
        let basic = Some(CompletionType::Basic);
        contributor.extend(basic, Arc::new(RsPrimitiveTypeCompletionProvider));
        contributor.extend(basic, Arc::new(RsLiteralSuffixCompletionProvider));
        contributor.extend(basic, Arc::new(RsBoolCompletionProvider));
        contributor.extend(basic, Arc::new(RsSelfParameterCompletionProvider));
        contributor.extend(basic, Arc::new(RsFragmentSpecifierCompletionProvider));
        contributor.extend(basic, Arc::new(RsCommonCompletionProvider));
        contributor.extend(basic, Arc::new(RsTupleFieldCompletionProvider));
        contributor.extend(basic, Arc::new(RsDeriveCompletionProvider));
        contributor.extend(basic, Arc::new(RsAttributeCompletionProvider));
        contributor.extend(basic, Arc::new(RsMacroCompletionProvider));
        contributor.extend(basic, Arc::new(RsPartialMacroArgumentCompletionProvider));
        contributor.extend(basic, Arc::new(RsFullMacroArgumentCompletionProvider));
        contributor.extend(basic, Arc::new(RsCfgAttributeCompletionProvider));
        contributor.extend(basic, Arc::new(RsCfgPanicCompletionProvider));
        contributor.extend(basic, Arc::new(RsAwaitCompletionProvider));
        contributor.extend(basic, Arc::new(RsStructPatRestCompletionProvider));
        contributor.extend(basic, Arc::new(RsClippyLintCompletionProvider));
        contributor.extend(basic, Arc::new(RsRustcLintCompletionProvider));
        contributor.extend(basic, Arc::new(RsImplTraitMemberCompletionProvider));
        contributor.extend(basic, Arc::new(RsFnMainCompletionProvider));
        contributor.extend(basic, Arc::new(RsVisRestrictionCompletionProvider));
        contributor.extend(basic, Arc::new(RsLambdaExprCompletionProvider));
        contributor.providers.extend(
            basic,
            RsPsiPattern::field_visibility(),
            Arc::new(RsVisibilityCompletionProvider),
        );
        contributor.providers.extend(
            basic,
            RsPsiPattern::declaration_pattern().or(RsPsiPattern::inherent_impl_declaration_pattern()),
            Arc::new(RsVisibilityCompletionProvider),
        );
        contributor.extend(basic, Arc::new(RsReprCompletionProvider));
        contributor.extend(basic, Arc::new(RsCrateTypeAttrCompletionProvider));
        contributor.extend(basic, Arc::new(RsExternAbiCompletionProvider));
        contributor.extend(basic, Arc::new(RsStaticLifetimeCompletionProvider));
        contributor.extend(basic, Arc::new(RsBuildScriptCargoInstructionCompletionProvider));
        contributor.extend(basic, Arc::new(RsChronoFormatCompletionProvider));
        contributor
    }

    /// Registers `provider` for the positions matching its pattern.
    pub fn extend(
        &mut self,
        completion_type: Option<CompletionType>,
        provider: Arc<dyn RsCompletionProvider>,
    ) {
        let pattern = provider.element_pattern();
        extend_with_db_pattern(&mut self.providers, completion_type, pattern, provider);
    }

    /// Applies the Rust completion weighers (`RS_COMPLETION_WEIGHERS`) to `result`.
    pub fn with_rust_sorter(
        parameters: &CompletionParameters,
        result: &CompletionResultSet,
    ) -> CompletionResultSet {
        todo!()
    }
}

impl Default for RsCompletionContributor {
    fn default() -> RsCompletionContributor {
        RsCompletionContributor::new()
    }
}

impl CompletionContributor for RsCompletionContributor {
    fn before_completion(&self, context: &mut CompletionInitializationContext) {
        todo!()
    }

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

/// Registers `provider` for the positions matching `pattern`, including its conditions that
/// query the database.
pub(crate) fn extend_with_db_pattern(
    providers: &mut CompletionProviders,
    completion_type: Option<CompletionType>,
    pattern: DbPsiPattern,
    provider: Arc<dyn CompletionProvider>,
) {
    let syntactic = pattern.pattern().clone();
    providers.extend(
        completion_type,
        syntactic,
        Arc::new(DbPatternCompletionProvider { pattern, provider }),
    );
}

/// Runs `provider` only if the database conditions of `pattern` accept the position.
struct DbPatternCompletionProvider {
    pattern: DbPsiPattern,
    provider: Arc<dyn CompletionProvider>,
}

impl CompletionProvider for DbPatternCompletionProvider {
    fn add_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        if self
            .pattern
            .accepts_in(db, &parameters.position_element(), context)
        {
            self.provider
                .add_completion_variants(db, parameters, context, result);
        }
    }
}

/// Runs all the completion contributors at the position of `parameters`, e.g. in a code
/// fragment or a macro expansion, adding their items to `result`.
pub fn rerun_completion(db: &RoverDb, parameters: &CompletionParameters, result: &mut CompletionResultSet) {
    todo!()
}

static RS_COMPLETION_WEIGHERS_GROUPED: LazyLock<Vec<AnchoredWeigherGroup>> =
    LazyLock::new(split_into_groups);

/// Splits `RS_COMPLETION_WEIGHERS` into the groups of weighers that follow the same anchor (the
/// id of a platform weigher).
fn split_into_groups() -> Vec<AnchoredWeigherGroup> {
    todo!()
}

struct AnchoredWeigherGroup {
    anchor: &'static str,
    weighers: Vec<Arc<dyn LookupElementWeigher>>,
}

struct RsCompletionWeigherAsLookupElementWeigher {
    weigher: Arc<dyn RsCompletionWeigher + Send + Sync>,
}

impl LookupElementWeigher for RsCompletionWeigherAsLookupElementWeigher {
    fn id(&self) -> &str {
        todo!()
    }

    fn weigh(&self, element: &LookupElement, matcher: &CamelHumpMatcher) -> f64 {
        todo!()
    }
}
