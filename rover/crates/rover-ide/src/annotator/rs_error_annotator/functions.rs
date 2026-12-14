//! Errors of functions: parameters, arguments, return types, ABIs and `async`.

use std::sync::Arc;

use rover_base::bundle::RsBundle;
use rover_core::crate_::CrateRef;
use rover_core::lang_core::compiler_feature::{CompilerFeature, FeatureAvailability};
use rover_core::psi::element::{AnyRsInferenceContextOwner, FromPsiNode, PsiElement, PsiNode};
use rover_core::psi::ext::*;
use rover_core::psi::proc_macro_attribute::ProcMacroAttribute;
use rover_core::resolve::impl_lookup::ImplLookup;
use rover_core::stubs::common::{RsAttrProcMacroOwnerPsiOrStub, RsAttributeOwnerPsiOrStub};
use rover_core::stubs::stub_implementations::RsStubPayload;
use rover_core::types::bound_element::BoundElement;
use rover_core::types::extensions::{ExtensionsRsElementExt, ExtensionsRsTypeReferenceExt};
use rover_core::types::infer::FoldExt;
use rover_core::types::trait_ref::TraitRef;
use rover_core::types::ty::{Ty, TyInfer, TyKind};
use rover_core::utils::rs_diagnostic::{
    FixDescriptor, IdeFix, QuickFixWithRange, RsDiagnostic, RsDiagnosticKind,
    SUPPORTED_CALLING_CONVENTIONS, TypeError,
};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsBlockExpr, RsCallExpr, RsDotExpr, RsExpr, RsExternAbi, RsFieldLookup, RsFunction, RsMetaItem,
    RsPathExpr, RsRetExpr, RsValueArgumentList, RsValueParameterList,
};

use crate::fixes::add_async_attribute_fix::AddAsyncRecursionAttributeFix;
use crate::fixes::add_tokio_main_fix::AddTokioMainFix;
use crate::fixes::change_function_signature_fix::ChangeFunctionSignatureFix;
use crate::fixes::fill_function_arguments_fix::FillFunctionArgumentsFix;
use crate::fixes::make_async_fix::MakeAsyncFix;
use crate::fixes::remove_redundant_function_arguments_fix::RemoveRedundantFunctionArgumentsFix;
use crate::framework::action::LocalQuickFix;
use crate::framework::annotator::{
    HighlightSeverity, ProblemHighlightType, SharedFix, ide_fix, token_key,
};

use super::{
    Checker, FunctionCallContext, RsErrorAnnotatorRsValueArgumentListExt, boxed, node_element,
};

impl Checker<'_, '_> {
    pub(super) fn check_value_parameter_list(&mut self, args: &PsiNode<RsValueParameterList>) {
        self.check_redundant_colon_colon(&args.syntax(self.db));
    }

    pub(super) fn check_value_argument_list(&mut self, args: &PsiNode<RsValueArgumentList>) {
        let db = self.db;
        let Some(FunctionCallContext {
            expected_parameter_count: expected_count,
            function_type,
            function,
        }) = RsErrorAnnotatorRsValueArgumentListExt::get_function_call_context(args, db)
        else {
            return;
        };

        let node = args.syntax_node(db);
        let arguments = cfg_enabled_arguments(db, Some(&node));
        let all_arguments_enabled = arguments.len() == node.expr_list().count()
            && arguments.iter().all(|it| !it.cfg_unknown);
        // The arguments under unknown cfgs may or may not be passed
        let known_exprs: Vec<PsiNode<RsExpr>> = arguments
            .iter()
            .filter(|it| !it.cfg_unknown)
            .map(|it| it.element.clone())
            .collect();
        let max_count = arguments.len();
        let min_count = known_exprs.len();
        let fixes: Vec<Arc<dyn LocalQuickFix>> = match &function {
            Some(function) if all_arguments_enabled => {
                ChangeFunctionSignatureFix::create_if_compatible(db, args, function)
                    .into_iter()
                    .map(|it| Arc::new(it) as Arc<dyn LocalQuickFix>)
                    .collect()
            }
            _ => Vec::new(),
        };
        let with_range = |fix: Arc<dyn LocalQuickFix>| {
            QuickFixWithRange::new(
                FixDescriptor::Ide(IdeFix(Arc::new(SharedFix(fix)))),
                Some(args.text_range()),
            )
        };

        if max_count < expected_count {
            let fill_fix = all_arguments_enabled.then(|| {
                Arc::new(FillFunctionArgumentsFix::new(args.upcast())) as Arc<dyn LocalQuickFix>
            });
            let fixes_with_range = fill_fix
                .into_iter()
                .chain(fixes.iter().cloned())
                .map(with_range)
                .collect();
            let element = node
                .rparen()
                .map_or_else(|| args.node_key(), |it| token_key(&it));
            self.add(RsDiagnostic::new(
                element,
                RsDiagnosticKind::IncorrectFunctionArgumentCountError {
                    expected_count,
                    real_count: max_count,
                    function_type,
                    fixes: fixes_with_range,
                },
            ));
        } else if !function_type.variadic() && min_count > expected_count {
            let extra_args = &known_exprs[expected_count..];
            let remove_fix = all_arguments_enabled.then(|| {
                Arc::new(RemoveRedundantFunctionArgumentsFix::new(
                    args.clone(),
                    expected_count,
                )) as Arc<dyn LocalQuickFix>
            });
            let fixes_with_range = remove_fix
                .into_iter()
                .chain(fixes.iter().cloned())
                .map(with_range)
                .collect();
            let element = extra_args
                .first()
                .map_or_else(|| args.node_key(), |it| it.node_key());
            let end_element = if extra_args.len() <= 1 {
                None
            } else {
                extra_args.last().map(|it| it.node_key())
            };
            self.add(RsDiagnostic::with_end_element(
                element,
                end_element,
                RsDiagnosticKind::IncorrectFunctionArgumentCountError {
                    expected_count,
                    real_count: min_count,
                    function_type,
                    fixes: fixes_with_range,
                },
            ));
        }

        if max_count == expected_count && !fixes.is_empty() {
            let element = node_element(args, db);
            let range = element.text_range();
            let fixes = fixes.into_iter().map(|it| boxed(SharedFix(it))).collect();
            if let Some(builder) =
                self.annotate(&element, range, HighlightSeverity::Error, None, fixes)
            {
                builder
                    .highlight_type(ProblemHighlightType::Information)
                    .create();
            }
        }
    }

    pub(super) fn check_function(&mut self, function: &PsiNode<RsFunction>) {
        let db = self.db;
        if let Some(owner) = AnyRsInferenceContextOwner::from_psi_node(function.upcast()) {
            self.collect_diagnostics(&owner);
        }
        self.check_duplicates_in_context(function);
        self.check_types_are_sized(function);
        self.check_empty_function_return_type(function);
        self.check_recursive_async_function(function);

        for attr in function.inner_attr_list(db) {
            self.check_start_attribute(&AnyRsAttr::from(attr));
        }
        for attr in function.outer_attr_list(db) {
            self.check_start_attribute(&AnyRsAttr::from(attr));
        }
    }

    pub(super) fn check_ret_expr(&mut self, ret: &PsiNode<RsRetExpr>) {
        let db = self.db;
        if ret.expr(db).is_some() {
            return;
        }
        let owner = ret.ancestors(db).find(|it| {
            AnyRsFunctionOrLambda::can_cast(it.raw_kind())
                || it.cast::<RsBlockExpr>().is_some_and(|it| it.is_async(db))
        });
        let Some(function) = owner.and_then(|it| it.cast::<RsFunction>()) else {
            return;
        };
        let Some(ret_type) = function
            .ret_type(db)
            .and_then(|it| it.type_reference(db))
            .map(|it| it.norm_type(db))
        else {
            return;
        };
        if ret_type.is_unit() {
            return;
        }
        self.add(RsDiagnostic::new(
            ret.node_key(),
            RsDiagnosticKind::ReturnMustHaveValueError,
        ));
    }

    pub(super) fn check_extern_abi(&mut self, abi: &PsiNode<RsExternAbi>) {
        let db = self.db;
        let Some(lit_expr) = abi.syntax_node(db).lit_expr().map(PsiNode::new) else {
            return;
        };
        let Some(abi_name) = lit_expr.string_value(db) else {
            return;
        };
        match SUPPORTED_CALLING_CONVENTIONS.get(abi_name.as_str()) {
            Some(None) => {}
            Some(Some(feature))
                if feature.availability(db, &lit_expr) != FeatureAvailability::Removed =>
            {
                self.check_feature(
                    feature,
                    node_element(&lit_expr, db),
                    &RsBundle::message("0.abi", &[&abi_name]),
                )
            }
            _ => self.add(RsDiagnostic::new(
                lit_expr.node_key(),
                RsDiagnosticKind::InvalidAbi {
                    element: lit_expr.clone(),
                    abi_name: abi_name.into(),
                },
            )),
        }
    }

    pub(super) fn check_is_async_context(&mut self, element: &PsiNode<RsFieldLookup>) {
        let db = self.db;
        if element.is_in_async_context(db) {
            return;
        }
        let Some(function) = element.ancestor_strict::<AnyRsFunctionOrLambda>(db) else {
            return;
        };
        let fix = match &function {
            AnyRsFunctionOrLambda::Function(function)
                if !RsFunctionExt::is_async(function, db) && function.is_main(db) =>
            {
                Some(ide_fix(AddTokioMainFix::new(function.clone())))
            }
            _ if !returns_future(db, &function) => Some(ide_fix(MakeAsyncFix::new(function))),
            _ => None,
        };
        self.add(RsDiagnostic::new(
            element.node_key(),
            RsDiagnosticKind::AwaitOutsideAsyncContext { fix },
        ));
    }

    pub(super) fn check_param_attrs(&mut self, o: &AnyRsOuterAttributeOwner) {
        let db = self.db;
        let outer_attrs = o.outer_attr_list(db);
        let (Some(start_element), Some(end_element)) = (outer_attrs.first(), outer_attrs.last())
        else {
            return;
        };
        let message = RsBundle::message(
            "inspection.message.attributes.on.function.parameters.experimental",
            &[],
        );
        let feature = CompilerFeature::param_attrs();
        let fixes = match feature.availability(db, start_element) {
            FeatureAvailability::NotAvailable => Vec::new(),
            FeatureAvailability::CanBeAdded => {
                vec![feature.add_feature_fix(start_element.node_key())]
            }
            _ => return,
        };
        self.add(RsDiagnostic::with_end_element(
            start_element.node_key(),
            Some(end_element.node_key()),
            RsDiagnosticKind::ExperimentalFeature { message, fixes },
        ));
    }

    fn check_types_are_sized(&mut self, function: &PsiNode<RsFunction>) {
        let db = self.db;
        let arguments = function
            .value_parameter_list(db)
            .map(|it| it.value_parameter_list(db))
            .unwrap_or_default();
        let ret_type = function.ret_type(db);
        if arguments.is_empty() && ret_type.is_none() {
            return;
        }

        let in_abstract_trait_method =
            matches!(function.owner(db), RsAbstractableOwner::Trait(_)) && function.is_abstract(db);
        let lookup = ImplLookup::relative_to(db, function);
        // `?Sized` type parameter types in abstract trait methods are not an error
        let is_error = |ty: &Ty| !lookup.is_sized(ty) && !in_abstract_trait_method;

        let type_references = arguments
            .iter()
            .filter_map(|it| it.type_reference(db))
            .chain(ret_type.and_then(|it| it.type_reference(db)));
        for type_reference in type_references {
            let ty = type_reference.norm_type(db);
            if is_error(&ty) {
                self.add(RsDiagnostic::new(
                    type_reference.node_key(),
                    RsDiagnosticKind::SizedTraitIsNotImplemented {
                        element: type_reference.clone(),
                        ty,
                    },
                ));
            }
        }
    }

    fn check_empty_function_return_type(&mut self, function: &PsiNode<RsFunction>) {
        let db = self.db;
        let Some(block) = function.block(db) else {
            return;
        };
        let Some(rbrace) = block.syntax_node(db).rbrace() else {
            return;
        };
        let return_type = function.norm_return_type(db);
        if matches!(
            return_type.kind(),
            TyKind::Infer(TyInfer::TyVar(_)) | TyKind::Unit(_) | TyKind::Anon(_)
        ) || return_type.contains_ty_of_class(Ty::is_unknown)
        {
            return;
        }

        let stmts_and_tail = block.expanded_stmts_and_tail_expr(db);
        let (stmts, expr) = &*stmts_and_tail;
        if stmts.is_empty() && expr.is_none() {
            let error = TypeError::new(db, &block, return_type, Ty::unit());
            self.add(RsDiagnostic::new(
                token_key(&rbrace),
                RsDiagnosticKind::TypeError(error),
            ));
        }
    }

    fn check_recursive_async_function(&mut self, function: &PsiNode<RsFunction>) {
        let db = self.db;
        if !RsFunctionExt::is_async(function, db) {
            return;
        }
        let function_key = function.node_key();
        let recursive_calls: Vec<PsiNode<RsFieldLookup>> = function
            .descendants_of_type::<PsiNode<RsFieldLookup>>(db)
            .into_iter()
            .filter(|it| {
                if !it.is_async(db) {
                    return false;
                }
                let Some(dot_expr) = it.parent(db).and_then(|it| it.cast::<RsDotExpr>()) else {
                    return false;
                };
                let Some(path) = dot_expr
                    .expr(db)
                    .and_then(|it| it.cast::<RsCallExpr>())
                    .and_then(|it| it.expr(db))
                    .and_then(|it| it.cast::<RsPathExpr>())
                    .and_then(|it| it.path(db))
                else {
                    return false;
                };
                !path.has_colon_colon(db)
                    && path
                        .reference(db)
                        .and_then(|it| it.resolve(db))
                        .is_some_and(|it| it.node_key() == function_key)
                    && dot_expr
                        .ancestor_strict::<AnyRsFunctionOrLambda>(db)
                        .is_some_and(|it| it.node_key() == function_key)
            })
            .collect();
        if recursive_calls.is_empty() || has_async_recursion_proc_macro(db, function) {
            return;
        }
        let fix = AddAsyncRecursionAttributeFix::create_if_compatible(db, function).map(ide_fix);
        for recursive_call in recursive_calls {
            self.add(RsDiagnostic::new(
                recursive_call.node_key(),
                RsDiagnosticKind::RecursiveAsyncFunction { fix: fix.clone() },
            ));
        }
    }
}

/// The attributes of a function seen as a possible attribute procedural macro owner.
struct FunctionAttributes<'a>(&'a PsiNode<RsFunction>);

impl RsAttributeOwnerPsiOrStub<PsiNode<RsMetaItem>> for FunctionAttributes<'_> {
    fn raw_meta_items(&self, db: &RoverDb) -> impl Iterator<Item = PsiNode<RsMetaItem>> {
        RsDocAndAttributeOwner::raw_meta_items(self.0, db).into_iter()
    }

    fn raw_outer_meta_items(&self, db: &RoverDb) -> impl Iterator<Item = PsiNode<RsMetaItem>> {
        RsDocAndAttributeOwner::raw_outer_meta_items(self.0, db).into_iter()
    }

    fn containing_crate(&self, db: &RoverDb) -> CrateRef {
        RsElementExt::containing_crate(self.0, db)
    }
}

impl RsAttrProcMacroOwnerPsiOrStub<PsiNode<RsMetaItem>> for FunctionAttributes<'_> {}

fn has_async_recursion_proc_macro(db: &RoverDb, function: &PsiNode<RsFunction>) -> bool {
    let stub = function.attribute_stub(db);
    let attribute_stub = stub
        .as_ref()
        .and_then(|stub| stub.payload::<RsStubPayload>())
        .and_then(RsStubPayload::as_attribute_owner);
    ProcMacroAttribute::get_proc_macro_attribute_without_resolve(
        db,
        &FunctionAttributes(function),
        attribute_stub,
        None,
        false,
        None,
        true,
    )
    .into_iter()
    .any(|attr| match attr {
        ProcMacroAttribute::Attr { attr, .. } => {
            attr.path(db)
                .and_then(|path| path.reference_name(db))
                .as_deref()
                == Some("async_recursion")
        }
        ProcMacroAttribute::Derive { .. } => false,
    })
}

fn returns_future(db: &RoverDb, function: &AnyRsFunctionOrLambda) -> bool {
    let lookup = function.impl_lookup(db);
    let Some(return_type) = function
        .ret_type(db)
        .and_then(|it| it.type_reference(db))
        .map(|it| it.norm_type(db))
    else {
        return false;
    };
    let Some(future_trait) = lookup.items().future(db) else {
        return false;
    };
    lookup.can_select(
        &TraitRef::new(return_type, BoundElement::new(future_trait)),
        0,
    )
}
