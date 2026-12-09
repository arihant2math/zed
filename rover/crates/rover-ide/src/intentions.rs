use crate::framework::action::IntentionAction;

pub mod add_curly_braces_intention;
pub use self::add_curly_braces_intention::*;
pub mod add_derive_intention;
pub use self::add_derive_intention::*;
pub mod add_else_intention;
pub use self::add_else_intention::*;
pub mod add_fmt_string_argument;
pub mod add_impl_intention;
pub use self::add_impl_intention::*;
pub mod add_impl_trait_intention;
pub use self::add_impl_trait_intention::*;
pub mod add_import_for_pattern_intention;
pub use self::add_import_for_pattern_intention::*;
pub mod add_import_intention;
pub use self::add_import_intention::*;
pub mod add_remaining_arms_intention;
pub use self::add_remaining_arms_intention::*;
pub mod add_struct_fields_literal_intention;
pub use self::add_struct_fields_literal_intention::*;
pub mod add_struct_fields_literal_recursive_intention;
pub use self::add_struct_fields_literal_recursive_intention::*;
pub mod add_struct_fields_pat_intention;
pub use self::add_struct_fields_pat_intention::*;
pub mod add_wildcard_arm_intention;
pub use self::add_wildcard_arm_intention::*;
pub mod change_reference_mutability_intention;
pub use self::change_reference_mutability_intention::*;
pub mod chop_list_intention;
pub use self::chop_list_intention::*;
pub mod convert_closure_to_function_intention;
pub use self::convert_closure_to_function_intention::*;
pub mod convert_function_to_closure_intention;
pub use self::convert_function_to_closure_intention::*;
pub mod convert_method_call_to_ufcs_intention;
pub use self::convert_method_call_to_ufcs_intention::*;
pub mod convert_struct_intentions;
pub use self::convert_struct_intentions::*;
pub mod convert_ufcs_to_method_call_intention;
pub use self::convert_ufcs_to_method_call_intention::*;
pub mod create_from_usage;
pub mod demorgans_law_intention;
pub use self::demorgans_law_intention::*;
pub mod destructure_intention;
pub use self::destructure_intention::*;
pub mod extract_enum_variant_intention;
pub use self::extract_enum_variant_intention::*;
pub mod extract_inline_module_intention;
pub use self::extract_inline_module_intention::*;
pub mod extract_struct_fields_intention;
pub use self::extract_struct_fields_intention::*;
pub mod flatten_use_statements_intention;
pub use self::flatten_use_statements_intention::*;
pub mod flip_binary_expression_intention;
pub use self::flip_binary_expression_intention::*;
pub mod generate_doc_stub_intention;
pub use self::generate_doc_stub_intention::*;
pub mod if_let_to_match_intention;
pub use self::if_let_to_match_intention::*;
pub mod impl_trait_to_type_param_intention;
pub use self::impl_trait_to_type_param_intention::*;
pub mod introduce_local_variable_intention;
pub use self::introduce_local_variable_intention::*;
pub mod invert_if_intention;
pub use self::invert_if_intention::*;
pub mod join_list_intention;
pub use self::join_list_intention::*;
pub mod join_wildcards_intention;
pub use self::join_wildcards_intention::*;
pub mod list_intention_base;
pub use self::list_intention_base::*;
pub mod match_to_if_let_intention;
pub use self::match_to_if_let_intention::*;
pub mod merge_ifs_intention;
pub use self::merge_ifs_intention::*;
pub mod move_guard_to_match_arm_intention;
pub use self::move_guard_to_match_arm_intention::*;
pub mod move_type_constraint_to_parameter_list_intention;
pub use self::move_type_constraint_to_parameter_list_intention::*;
pub mod move_type_constraint_to_where_clause_intention;
pub use self::move_type_constraint_to_where_clause_intention::*;
pub mod nest_use_statements_intention;
pub use self::nest_use_statements_intention::*;
pub mod remove_curly_braces_intention;
pub use self::remove_curly_braces_intention::*;
pub mod replace_block_comment_with_line_comment_intention;
pub use self::replace_block_comment_with_line_comment_intention::*;
pub mod replace_line_comment_with_block_comment_intention;
pub use self::replace_line_comment_with_block_comment_intention::*;
pub mod rs_element_base_intention_action;
pub use self::rs_element_base_intention_action::*;
pub mod rs_refactoring_adaptor_intention;
pub use self::rs_refactoring_adaptor_intention::*;
pub mod rs_show_macro_expansion_intentions;
pub use self::rs_show_macro_expansion_intentions::*;
pub mod run_cargo_expand_intention;
pub use self::run_cargo_expand_intention::*;
pub mod share_in_playground_intention;
pub use self::share_in_playground_intention::*;
pub mod simplify_boolean_expression_intention;
pub use self::simplify_boolean_expression_intention::*;
pub mod specify_type_explicitly_intention;
pub use self::specify_type_explicitly_intention::*;
pub mod split_if_intention;
pub use self::split_if_intention::*;
pub mod substitute_type_alias_intention;
pub use self::substitute_type_alias_intention::*;
pub mod toggle_feature_intention;
pub use self::toggle_feature_intention::*;
pub mod toggle_ignore_test_intention;
pub use self::toggle_ignore_test_intention::*;
pub mod un_elide_lifetimes_intention;
pub use self::un_elide_lifetimes_intention::*;
pub mod unwrap_constructor_intention;
pub use self::unwrap_constructor_intention::*;
pub mod unwrap_single_expr_intention;
pub use self::unwrap_single_expr_intention::*;
pub mod unwrap_to_match_intention;
pub use self::unwrap_to_match_intention::*;
pub mod unwrap_to_try_intention;
pub use self::unwrap_to_try_intention::*;
pub mod util;
pub mod visibility;
pub mod wrap_lambda_expr_intention;
pub use self::wrap_lambda_expr_intention::*;

/// Every Rust intention, in the order of their registration in IntelliJ-Rust's
/// `META-INF/rust-core.xml`.
pub static ALL_INTENTIONS: &[&dyn IntentionAction] = &[
    &ImplTraitToTypeParamIntention,
    &ExtractInlineModuleIntention,
    &AddDeriveIntention,
    &RemoveCurlyBracesIntention,
    &ReplaceLineCommentWithBlockCommentIntention,
    &ReplaceBlockCommentWithLineCommentIntention,
    &AddCurlyBracesIntention,
    &WrapLambdaExprIntention,
    &UnwrapSingleExprIntention,
    &DemorgansLawIntention,
    &SimplifyBooleanExpressionIntention,
    &UnwrapToMatchIntention,
    &UnwrapToTryIntention,
    &AddElseIntention,
    &MoveTypeConstraintToWhereClauseIntention,
    &MatchToIfLetIntention,
    &MoveGuardToMatchArmIntention,
    &SetMutableIntention,
    &SetImmutableIntention,
    &AddImplIntention,
    &UnElideLifetimesIntention,
    &IfLetToMatchIntention,
    &SpecifyTypeExplicitlyIntention,
    &JoinWildcardsIntention,
    &ToggleIgnoreTestIntention,
    &MoveTypeConstraintToParameterListIntention,
    &FlipBinaryExpressionIntention,
    &SplitIfIntention,
    &MergeIfsIntention,
    &RsShowRecursiveMacroExpansionIntention,
    &RsShowSingleStepMacroExpansionIntention,
    &RunCargoExpandIntention,
    &GenerateDocStubIntention,
    &NestUseStatementsIntention,
    &FlattenUseStatementsIntention,
    &ChopParameterListIntention,
    &JoinParameterListIntention,
    &ChopArgumentListIntention,
    &JoinArgumentListIntention,
    &ChopFieldListIntention,
    &JoinFieldListIntention,
    &ChopLiteralFieldListIntention,
    &JoinLiteralFieldListIntention,
    &ChopVariantListIntention,
    &JoinVariantListIntention,
    &InvertIfIntention,
    &DestructureIntention,
    &add_fmt_string_argument::AddFmtStringArgumentIntention,
    &ConvertToStructIntention,
    &ConvertToTupleIntention,
    &AddStructFieldsPatIntention,
    &AddStructFieldsLiteralIntention,
    &AddStructFieldsLiteralRecursiveIntention,
    &ExtractEnumVariantIntention,
    &IntroduceLocalVariableIntention,
    &ConvertUFCSToMethodCallIntention,
    &ConvertMethodCallToUFCSIntention,
    &AddImportIntention,
    &AddImportForPatternIntention,
    &SubstituteTypeAliasIntention,
    &create_from_usage::CreateFunctionIntention,
    &ConvertClosureToFunctionIntention,
    &ConvertFunctionToClosureIntention,
    &AddRemainingArmsIntention,
    &AddWildcardArmIntention,
    &visibility::MakePubIntention,
    &visibility::MakePubCrateIntention,
    &visibility::MakePrivateIntention,
    &ShareInPlaygroundIntention,
    &ToggleFeatureIntention,
    &create_from_usage::CreateStructIntention,
    &create_from_usage::CreateTupleStructIntention,
    &create_from_usage::CreateEnumVariantIntention,
    &AddImplTraitIntention,
    &ExtractStructFieldsIntention,
    &UnwrapConstructorIntention,
];
