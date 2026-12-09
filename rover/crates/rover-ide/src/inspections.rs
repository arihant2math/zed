pub mod cargo_command_line_inspection_project_configurator;
pub use self::cargo_command_line_inspection_project_configurator::*;
pub mod check_match;
pub mod import;
pub mod lints;
pub mod rs_approx_constant_inspection;
pub use self::rs_approx_constant_inspection::*;
pub mod rs_assert_equal_inspection;
pub use self::rs_assert_equal_inspection::*;
pub mod rs_assign_to_immutable_inspection;
pub use self::rs_assign_to_immutable_inspection::*;
pub mod rs_async_main_function_inspection;
pub use self::rs_async_main_function_inspection::*;
pub mod rs_attr_without_parentheses_inspection;
pub use self::rs_attr_without_parentheses_inspection::*;
pub mod rs_borrow_checker_inspection;
pub use self::rs_borrow_checker_inspection::*;
pub mod rs_c_string_pointer_inspection;
pub use self::rs_c_string_pointer_inspection::*;
pub mod rs_cast_to_bool_inspection;
pub use self::rs_cast_to_bool_inspection::*;
pub mod rs_compile_error_macro_inspection;
pub use self::rs_compile_error_macro_inspection::*;
pub mod rs_const_refer_static_inspection;
pub use self::rs_const_refer_static_inspection::*;
pub mod rs_constant_condition_if_inspection;
pub use self::rs_constant_condition_if_inspection::*;
pub mod rs_dangling_else_inspection;
pub use self::rs_dangling_else_inspection::*;
pub mod rs_dbg_usage_inspection;
pub use self::rs_dbg_usage_inspection::*;
pub mod rs_detached_file_inspection;
pub use self::rs_detached_file_inspection::*;
pub mod rs_diagnostic_based_inspection;
pub use self::rs_diagnostic_based_inspection::*;
pub mod rs_double_neg_inspection;
pub use self::rs_double_neg_inspection::*;
pub mod rs_drop_ref_inspection;
pub use self::rs_drop_ref_inspection::*;
pub mod rs_duplicated_trait_method_binding_inspection;
pub use self::rs_duplicated_trait_method_binding_inspection::*;
pub mod rs_external_linter_inspection;
pub use self::rs_external_linter_inspection::*;
pub mod rs_extra_semicolon_inspection;
pub use self::rs_extra_semicolon_inspection::*;
pub mod rs_field_init_shorthand_inspection;
pub use self::rs_field_init_shorthand_inspection::*;
pub mod rs_inspection_suppressor;
pub use self::rs_inspection_suppressor::*;
pub mod rs_lift_inspection;
pub use self::rs_lift_inspection::*;
pub mod rs_literal_out_of_range_inspection;
pub use self::rs_literal_out_of_range_inspection::*;
pub mod rs_local_inspection_tool;
pub use self::rs_local_inspection_tool::*;
pub mod rs_main_function_not_found_inspection;
pub use self::rs_main_function_not_found_inspection::*;
pub mod rs_missing_else_inspection;
pub use self::rs_missing_else_inspection::*;
pub mod rs_reassign_immutable_inspection;
pub use self::rs_reassign_immutable_inspection::*;
pub mod rs_redundant_else_inspection;
pub use self::rs_redundant_else_inspection::*;
pub mod rs_simplify_boolean_expression_inspection;
pub use self::rs_simplify_boolean_expression_inspection::*;
pub mod rs_simplify_print_inspection;
pub use self::rs_simplify_print_inspection::*;
pub mod rs_sort_impl_trait_members_inspection;
pub use self::rs_sort_impl_trait_members_inspection::*;
pub mod rs_suspicious_assignment_inspection;
pub use self::rs_suspicious_assignment_inspection::*;
pub mod rs_thread_rng_gen_inspection;
pub use self::rs_thread_rng_gen_inspection::*;
pub mod rs_trait_implementation_inspection;
pub use self::rs_trait_implementation_inspection::*;
pub mod rs_try_macro_inspection;
pub use self::rs_try_macro_inspection::*;
pub mod rs_unresolved_reference_inspection;
pub use self::rs_unresolved_reference_inspection::*;
pub mod rs_with_macros_inspection_visitor;
pub use self::rs_with_macros_inspection_visitor::*;
pub mod rs_wrong_assoc_type_arguments_inspection;
pub use self::rs_wrong_assoc_type_arguments_inspection::*;
pub mod rs_wrong_generic_arguments_number_inspection;
pub use self::rs_wrong_generic_arguments_number_inspection::*;
pub mod rs_wrong_generic_arguments_order_inspection;
pub use self::rs_wrong_generic_arguments_order_inspection::*;
pub mod rs_wrong_generic_parameters_number_inspection;
pub use self::rs_wrong_generic_parameters_number_inspection::*;
pub mod rs_wrong_lifetime_parameters_number_inspection;
pub use self::rs_wrong_lifetime_parameters_number_inspection::*;

use crate::framework::annotator::LocalInspection;

use self::check_match::{RsNonExhaustiveMatchInspection, RsUnreachablePatternsInspection};
use self::lints::{
    RsArgumentNamingInspection, RsAssocTypeNamingInspection, RsBareTraitObjectsInspection,
    RsConstNamingInspection, RsDeprecationInspection, RsDoubleMustUseInspection,
    RsEnumNamingInspection, RsEnumVariantNamingInspection, RsFieldNamingInspection,
    RsFunctionNamingInspection, RsLifetimeNamingInspection, RsLivenessInspection,
    RsMacroNamingInspection, RsMethodNamingInspection, RsModuleNamingInspection,
    RsNeedlessLifetimesInspection, RsNonShorthandFieldPatternsInspection,
    RsPathStatementsInspection, RsRedundantSemicolonsInspection, RsReplaceCastWithSuffixInspection,
    RsSelfConventionInspection, RsStaticConstNamingInspection, RsStructNamingInspection,
    RsTraitNamingInspection, RsTypeAliasNamingInspection, RsTypeParameterNamingInspection,
    RsUnknownCrateTypesInspection, RsUnnecessaryCastInspection,
    RsUnnecessaryQualificationsInspection, RsUnreachableCodeInspection, RsUnusedImportInspection,
    RsUnusedLabelsInspection, RsUnusedMustUseInspection, RsUnusedMutInspection,
    RsVariableNamingInspection, RsWhileTrueLoopInspection,
};

/// All local inspections of Rust files, in the order of their registration in
/// `META-INF/rust-core.xml`.
pub static ALL_INSPECTIONS: &[&dyn LocalInspection] = &[
    &RsBareTraitObjectsInspection,
    &RsDeprecationInspection,
    &RsApproxConstantInspection,
    &RsCStringPointerInspection,
    &RsUnresolvedReferenceInspection {
        ignore_without_quick_fix: true,
    },
    &RsDoubleNegInspection,
    &RsSuspiciousAssignmentInspection,
    &RsDanglingElseInspection,
    &RsMissingElseInspection,
    &RsRedundantElseInspection,
    &RsDropRefInspection,
    &RsDbgUsageInspection,
    &RsArgumentNamingInspection,
    &RsAssocTypeNamingInspection,
    &RsConstNamingInspection,
    &RsEnumNamingInspection,
    &RsEnumVariantNamingInspection,
    &RsFunctionNamingInspection,
    &RsLifetimeNamingInspection,
    &RsMacroNamingInspection,
    &RsMethodNamingInspection,
    &RsModuleNamingInspection,
    &RsStaticConstNamingInspection,
    &RsSelfConventionInspection,
    &RsStructNamingInspection,
    &RsFieldNamingInspection,
    &RsTraitNamingInspection,
    &RsTypeAliasNamingInspection,
    &RsTypeParameterNamingInspection,
    &RsVariableNamingInspection,
    &RsExtraSemicolonInspection,
    &RsTryMacroInspection,
    &RsUnnecessaryCastInspection,
    &RsReplaceCastWithSuffixInspection,
    &RsWhileTrueLoopInspection,
    &RsSimplifyPrintInspection,
    &RsSimplifyBooleanExpressionInspection,
    &RsConstantConditionIfInspection,
    &RsUnusedMutInspection,
    &RsWrongGenericArgumentsNumberInspection,
    &RsWrongGenericArgumentsOrderInspection,
    &RsWrongLifetimeParametersNumberInspection,
    &RsWrongGenericParametersNumberInspection,
    &RsReassignImmutableInspection,
    &RsBorrowCheckerInspection,
    &RsFieldInitShorthandInspection,
    &RsNonShorthandFieldPatternsInspection,
    &RsUnusedMustUseInspection,
    &RsDoubleMustUseInspection,
    &RsRedundantSemicolonsInspection,
    &RsPathStatementsInspection,
    &RsAssertEqualInspection,
    &RsExperimentalChecksInspection,
    &RsTypeCheckInspection,
    &RsSortImplTraitMembersInspection,
    &RsNeedlessLifetimesInspection,
    &RsAssignToImmutableInspection,
    &RsTraitImplementationInspection,
    &RsCastToBoolInspection,
    &RsConstReferStaticInspection,
    &RsLiteralOutOfRangeInspection,
    &RsAttrWithoutParenthesesInspection,
    &RsUnreachablePatternsInspection,
    &RsNonExhaustiveMatchInspection,
    &RsLiftInspection,
    &RsLivenessInspection,
    &RsMainFunctionNotFoundInspection,
    &RsDetachedFileInspection,
    &RsDuplicatedTraitMethodBindingInspection,
    &RsUnreachableCodeInspection,
    &RsUnknownCrateTypesInspection,
    &RsUnusedImportInspection {
        ignore_doctest: true,
        enable_only_if_proc_macros_enabled: true,
    },
    &RsUnnecessaryQualificationsInspection,
    &RsWrongAssocTypeArgumentsInspection,
    &RsUnusedLabelsInspection,
    &RsCompileErrorMacroInspection,
    &RsThreadRngGenInspection,
    &RsAsyncMainFunctionInspection,
];
