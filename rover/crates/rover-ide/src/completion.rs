//! Code completion for Rust files: the completion contributors and their providers.

use std::sync::{Arc, LazyLock};

use crate::framework::completion::CompletionContributor;
use crate::framework::legacy_completion::LegacyCompletionContributor;

pub mod lint;
pub mod lookup_elements;
pub use self::lookup_elements::*;
pub mod rs_attribute_completion_provider;
pub use self::rs_attribute_completion_provider::*;
pub mod rs_await_completion_provider;
pub use self::rs_await_completion_provider::*;
pub mod rs_bool_completion_provider;
pub use self::rs_bool_completion_provider::*;
pub mod rs_build_script_cargo_instruction_completion_provider;
pub use self::rs_build_script_cargo_instruction_completion_provider::*;
pub mod rs_cfg_attribute_completion_provider;
pub use self::rs_cfg_attribute_completion_provider::*;
pub mod rs_cfg_panic_completion_provider;
pub use self::rs_cfg_panic_completion_provider::*;
pub mod rs_chrono_format_completion_provider;
pub use self::rs_chrono_format_completion_provider::*;
pub mod rs_common_completion_provider;
pub use self::rs_common_completion_provider::*;
pub mod rs_completion_confidence;
pub use self::rs_completion_confidence::*;
pub mod rs_completion_contributor;
pub use self::rs_completion_contributor::*;
pub mod rs_completion_provider;
pub use self::rs_completion_provider::*;
pub mod rs_crate_type_attr_completion_provider;
pub use self::rs_crate_type_attr_completion_provider::*;
pub mod rs_derive_completion_provider;
pub use self::rs_derive_completion_provider::*;
pub mod rs_doctest_injection_completion_contributor;
pub use self::rs_doctest_injection_completion_contributor::*;
pub mod rs_extern_abi_completion_provider;
pub use self::rs_extern_abi_completion_provider::*;
pub mod rs_fn_main_completion_provider;
pub use self::rs_fn_main_completion_provider::*;
pub mod rs_fragment_specifier_completion_provider;
pub use self::rs_fragment_specifier_completion_provider::*;
pub mod rs_full_macro_argument_completion_provider;
pub use self::rs_full_macro_argument_completion_provider::*;
pub mod rs_impl_trait_member_completion_provider;
pub use self::rs_impl_trait_member_completion_provider::*;
pub mod rs_keyword_completion_contributor;
pub use self::rs_keyword_completion_contributor::*;
pub mod rs_keyword_completion_provider;
pub use self::rs_keyword_completion_provider::*;
pub mod rs_lambda_expr_completion_provider;
pub use self::rs_lambda_expr_completion_provider::*;
pub mod rs_literal_suffix_completion_provider;
pub use self::rs_literal_suffix_completion_provider::*;
pub mod rs_lookup_element;
pub use self::rs_lookup_element::*;
pub mod rs_macro_completion_provider;
pub use self::rs_macro_completion_provider::*;
pub mod rs_partial_macro_argument_completion_provider;
pub use self::rs_partial_macro_argument_completion_provider::*;
pub mod rs_primitive_type_completion_provider;
pub use self::rs_primitive_type_completion_provider::*;
pub mod rs_repr_completion_provider;
pub use self::rs_repr_completion_provider::*;
pub mod rs_self_parameter_completion_provider;
pub use self::rs_self_parameter_completion_provider::*;
pub mod rs_static_lifetime_completion_provider;
pub use self::rs_static_lifetime_completion_provider::*;
pub mod rs_struct_pat_rest_completion_provider;
pub use self::rs_struct_pat_rest_completion_provider::*;
pub mod rs_tuple_field_completion_provider;
pub use self::rs_tuple_field_completion_provider::*;
pub mod rs_vis_restriction_completion_provider;
pub use self::rs_vis_restriction_completion_provider::*;
pub mod rs_visibility_completion_provider;
pub use self::rs_visibility_completion_provider::*;
pub mod sort;

pub use rover_core::psi::completion_utils::*;

/// Helpers shared with the completion of other languages.
pub mod utils {
    pub use super::rs_cfg_panic_completion_provider::RustStringLiteralInsertionHandler;
}

/// Turning name resolution results into completion items.
pub mod variants_collector {
    pub use super::rs_common_completion_provider::{
        CompletionVariantsCollector, collect_completion_variants,
    };
}

/// The completion contributors for Rust files, in the order they run.
pub static ALL_COMPLETION_PROVIDERS: LazyLock<Vec<Arc<dyn CompletionContributor>>> =
    LazyLock::new(|| {
        let contributors: Vec<Arc<dyn CompletionContributor>> = vec![
            Arc::new(RsKeywordCompletionContributor::new()),
            Arc::new(RsCompletionContributor::new()),
            Arc::new(LegacyCompletionContributor),
        ];
        let mut all: Vec<Arc<dyn CompletionContributor>> = vec![Arc::new(
            RsDoctestInjectionCompletionContributor::new(contributors.clone()),
        )];
        all.extend(contributors);
        all
    });
