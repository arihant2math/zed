//! Errors of types: trait objects, inferred types, generic arguments and const generics.

use rover_base::bundle::RsBundle;
use rover_core::lang_core::compiler_feature::{CompilerFeature, FeatureAvailability};
use rover_core::macros::proc::proc_macro_application_service::ProcMacroApplicationService;
use rover_core::presentation::type_rendering::TypeRenderingExt;
use rover_core::psi::element::{
    AnyRsInferenceContextOwner, AnyRsItemElement, FromPsiNode, PsiElement, PsiNode, RsNode,
};
use rover_core::psi::ext::*;
use rover_core::resolve::impl_lookup::ImplLookup;
use rover_core::types::extensions::{ExtensionsRsExprExt, ExtensionsRsTypeReferenceExt};
use rover_core::types::ty::TyKind;
use rover_core::utils::rs_diagnostic::{RsDiagnostic, RsDiagnosticKind};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsArrayType, RsConstParameter, RsExpr, RsInferType, RsPathExpr, RsPolybound, RsTildeConst,
    RsTraitRef, RsTraitType, RsTypeArgumentList, RsTypeQual, RsTypeReference, RsUnaryExpr,
};
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};

use crate::fixes::remove_element_fix::RemoveElementFix;
use crate::framework::annotator::{HighlightSeverity, ProblemHighlightType};

use super::{Checker, boxed, has_kind, is_fn_like_trait, is_kind, node_element};

impl Checker<'_, '_> {
    pub(super) fn check_trait_type(&mut self, trait_type: &PsiNode<RsTraitType>) {
        let db = self.db;
        self.check_trait_object_bounds(trait_type);

        if !trait_type.is_impl(db) {
            return;
        }

        let invalid_context = trait_type
            .ancestors(db)
            .take_while(|it| {
                !(has_kind(it, SyntaxKind::ASSOC_TYPE_BINDING)
                    && it.ancestor_strict::<PsiNode<RsTypeQual>>(db).is_none())
            })
            .find(|it| {
                let parent = it.parent(db);
                (!has_kind(it, SyntaxKind::TYPE_ARGUMENT_LIST)
                    && is_kind(parent.as_ref(), SyntaxKind::PATH))
                    || (!has_kind(it, SyntaxKind::MEMBERS)
                        && is_kind(parent.as_ref(), SyntaxKind::IMPL_ITEM))
                    || has_kind(it, SyntaxKind::FN_POINTER_TYPE)
                    || has_kind(it, SyntaxKind::WHERE_CLAUSE)
                    || has_kind(it, SyntaxKind::TYPE_PARAMETER_LIST)
                    || AnyRsFieldsOwner::can_cast(it.raw_kind())
                    || has_kind(it, SyntaxKind::FOREIGN_MOD_ITEM)
                    || is_feature_gated(db, it)
                // Type aliases and let expressions are not included because they are planned
                // to be allowed soon
            });

        if let Some(invalid_context) = invalid_context {
            if has_kind(&invalid_context, SyntaxKind::TYPE_QUAL) {
                self.add(RsDiagnostic::new(
                    trait_type.node_key(),
                    RsDiagnosticKind::ImplTraitNotAllowedInPathParams {
                        trait_type: trait_type.clone(),
                    },
                ));
            } else if is_feature_gated(db, &invalid_context) {
                let feature = CompilerFeature::return_position_impl_trait_in_trait();
                let fixes = match feature.availability(db, trait_type) {
                    FeatureAvailability::NotAvailable => Some(Vec::new()),
                    FeatureAvailability::CanBeAdded => {
                        Some(vec![feature.add_feature_fix(trait_type.node_key())])
                    }
                    _ => None,
                };
                if let Some(fixes) = fixes {
                    self.add(RsDiagnostic::new(
                        trait_type.node_key(),
                        RsDiagnosticKind::ImplTraitNotAllowedHere {
                            trait_type: trait_type.clone(),
                            fixes,
                        },
                    ));
                }
            } else {
                self.add(RsDiagnostic::new(
                    trait_type.node_key(),
                    RsDiagnosticKind::ImplTraitNotAllowedHere {
                        trait_type: trait_type.clone(),
                        fixes: Vec::new(),
                    },
                ));
            }
        }

        let outer_impl_or_stop = trait_type.ancestors(db).skip(1).find(|it| {
            it.cast::<RsTraitType>().is_some_and(|it| it.is_impl(db))
                || has_kind(it, SyntaxKind::ASSOC_TYPE_BINDING)
                || RsExpr::can_cast(it.raw_kind())
        });
        if is_kind(outer_impl_or_stop.as_ref(), SyntaxKind::TRAIT_TYPE) {
            self.add(RsDiagnostic::new(
                trait_type.node_key(),
                RsDiagnosticKind::NestedImplTraitNotAllowed {
                    trait_type: trait_type.clone(),
                },
            ));
        }
    }

    fn check_trait_object_bounds(&mut self, trait_type: &PsiNode<RsTraitType>) {
        let db = self.db;
        if trait_type.is_impl(db) {
            return;
        }
        let regular_traits: Vec<PsiNode<RsPolybound>> = trait_type
            .polybound_list(db)
            .into_iter()
            .filter(|it| {
                it.bound(db)
                    .and_then(|bound| bound.trait_ref(db))
                    .and_then(|trait_ref| trait_ref.resolve_to_trait(db))
                    .is_some_and(|trait_| !trait_.is_auto(db))
            })
            .collect();

        if regular_traits.len() > 1 {
            self.add(RsDiagnostic::new(
                regular_traits[1].node_key(),
                RsDiagnosticKind::OnlyAutoTraitsInTraitObjectError,
            ));
        }
    }

    pub(super) fn check_trait_ref(&mut self, trait_ref: &PsiNode<RsTraitRef>) {
        let db = self.db;
        let Some(item) = trait_ref
            .path(db)
            .and_then(|it| it.reference(db))
            .and_then(|it| it.resolve(db))
            .and_then(|it| it.cast::<AnyRsItemElement>())
        else {
            return;
        };
        if !matches!(
            item,
            AnyRsItemElement::TraitItem(_) | AnyRsItemElement::TraitAlias(_)
        ) {
            self.add(RsDiagnostic::new(
                trait_ref.node_key(),
                RsDiagnosticKind::NotTraitError {
                    found: item.clone(),
                },
            ));
        }

        let is_fn_like = is_fn_like_trait(db, &item);
        let parenthesized = trait_ref.parenthesized(db);
        let message = if is_fn_like && !parenthesized {
            Some(RsBundle::message(
                "inspection.message.precise.format.fn.family.traits.type.parameters.subject.to.change",
                &[],
            ))
        } else if !is_fn_like && parenthesized {
            Some(RsBundle::message(
                "inspection.message.parenthetical.notation.only.stable.when.used.with.fn.family.traits",
                &[],
            ))
        } else {
            None
        };
        if let Some(message) = message {
            let feature = CompilerFeature::unboxed_closures();
            let element = node_element(trait_ref, db);
            self.check_feature_range(
                feature,
                element.clone(),
                Some(element),
                message,
                vec![feature.add_feature_fix(trait_ref.node_key())],
            );
        }
    }

    pub(super) fn check_infer_type(&mut self, type_: &PsiNode<RsInferType>) {
        let db = self.db;
        let Some(type_reference) = type_.cast::<RsTypeReference>() else {
            return;
        };
        let Some(owner) = type_reference.owner(db).parent(db) else {
            return;
        };
        let owner_parent = owner.parent(db);
        let owner_grand_parent = owner_parent.as_ref().and_then(|it| it.parent(db));
        let forbidden = (has_kind(&owner, SyntaxKind::VALUE_PARAMETER)
            && is_kind(owner_grand_parent.as_ref(), SyntaxKind::FUNCTION))
            || (has_kind(&owner, SyntaxKind::RET_TYPE)
                && is_kind(owner_parent.as_ref(), SyntaxKind::FUNCTION))
            || has_kind(&owner, SyntaxKind::CONSTANT)
            || (AnyRsFieldDecl::can_cast(owner.raw_kind())
                && (is_kind(owner_grand_parent.as_ref(), SyntaxKind::STRUCT_ITEM)
                    || is_kind(owner_grand_parent.as_ref(), SyntaxKind::ENUM_VARIANT)));
        if forbidden {
            self.add(RsDiagnostic::new(
                type_.node_key(),
                RsDiagnosticKind::TypePlaceholderForbiddenError,
            ));
        }
    }

    pub(super) fn check_const_parameter(&mut self, const_parameter: &PsiNode<RsConstParameter>) {
        if let Some(owner) = AnyRsInferenceContextOwner::from_psi_node(const_parameter.upcast()) {
            self.collect_diagnostics(&owner);
        }
        self.check_const_generics(const_parameter);
        self.check_duplicates_in_context(const_parameter);
    }

    pub(super) fn check_type_argument_list(&mut self, args: &PsiNode<RsTypeArgumentList>) {
        let db = self.db;
        self.check_redundant_colon_colon(&args.syntax(db));
        let exprs: Vec<PsiNode<RsExpr>> =
            args.syntax_node(db).expr_list().map(PsiNode::new).collect();
        self.check_const_arguments(&exprs);
    }

    /// `::` of `Fn::(i32) -> i32` and `Vec::<i32>` is redundant in types. The former is an
    /// `RsValueParameterList`, the latter an `RsTypeArgumentList`.
    pub(super) fn check_redundant_colon_colon(&mut self, args: &SyntaxNode) {
        let Some(coloncolon) = child_token(args, SyntaxKind::COLONCOLON) else {
            return;
        };
        if !is_type_part(args) {
            return;
        }
        let element = SyntaxElement::Token(coloncolon);
        let fix = boxed(RemoveElementFix::with_element_text(element.clone()));
        let range = element.text_range();
        if let Some(builder) = self.annotate(
            &element,
            range,
            HighlightSeverity::WeakWarning,
            Some(RsBundle::message("inspection.message.redundant", &[])),
            vec![fix],
        ) {
            builder
                .highlight_type(ProblemHighlightType::LikeUnusedSymbol)
                .create();
        }
    }

    pub(super) fn check_polybound(&mut self, o: &PsiNode<RsPolybound>) {
        let db = self.db;
        let has_lifetime_bound = o
            .bound(db)
            .is_some_and(|bound| bound.syntax_node(db).lifetime().is_some());
        if o.syntax_node(db).lparen().is_some() && has_lifetime_bound {
            self.create_error_annotation(
                &node_element(o, db),
                RsBundle::message(
                    "inspection.message.parenthesized.lifetime.bounds.are.not.supported",
                    &[],
                ),
                Vec::new(),
            );
        }
    }

    pub(super) fn check_tilde_const(&mut self, o: &PsiNode<RsTildeConst>) {
        let db = self.db;
        self.check_feature(
            CompilerFeature::const_trait_impl(),
            node_element(o, db),
            &RsBundle::message("const.trait.impls", &[]),
        );
        self.check_feature(
            CompilerFeature::const_fn_trait_bound(),
            node_element(o, db),
            &RsBundle::message("const.fn.trait.bound", &[]),
        );
    }

    pub(super) fn check_array_type(&mut self, o: &PsiNode<RsArrayType>) {
        let db = self.db;
        if let Some(owner) = AnyRsInferenceContextOwner::from_psi_node(o.upcast()) {
            self.collect_diagnostics(&owner);
        }
        if let Some(size_expr) = o.expr(db)
            && o.array_size(db).is_none()
        {
            self.check_array_size_expr(&size_expr);
        }
    }

    fn check_const_generics(&mut self, const_parameter: &PsiNode<RsConstParameter>) {
        let db = self.db;
        self.check_feature(
            CompilerFeature::min_const_generics(),
            node_element(const_parameter, db),
            &RsBundle::message("min.const.generics", &[]),
        );
        let default = const_parameter.expr(db);
        self.check_const_generics_defaults(default.as_ref());
        self.check_const_arguments(default.as_slice());

        let Some(type_reference) = const_parameter.type_reference(db) else {
            return;
        };
        // Associated type projections can't be used as a const parameter type yet, so the raw
        // type is fine here
        let ty = type_reference.raw_type(db);
        if !matches!(
            ty.kind(),
            TyKind::Integer(..) | TyKind::Bool(_) | TyKind::Char(_)
        ) {
            self.check_feature(
                CompilerFeature::adt_const_params(),
                node_element(&type_reference, db),
                &RsBundle::message("adt.const.params", &[]),
            );
        }

        let lookup = ImplLookup::relative_to(db, const_parameter);
        if ProcMacroApplicationService::is_fully_enabled()
            && (lookup.is_partial_eq(&ty, &ty).is_false() || lookup.is_eq(&ty).is_false())
        {
            self.add(RsDiagnostic::new(
                type_reference.node_key(),
                RsDiagnosticKind::NonStructuralMatchTypeAsConstGenericParameter {
                    type_name: ty.short_presentable_text(db).into(),
                },
            ));
        }
    }

    fn check_const_generics_defaults(&mut self, default: Option<&PsiNode<RsExpr>>) {
        let db = self.db;
        let Some(default) = default else {
            return;
        };
        self.check_feature(
            CompilerFeature::const_generics_defaults(),
            node_element(default, db),
            &RsBundle::message("const.generics.defaults", &[]),
        );
        match default.ancestor_strict::<AnyRsGenericDeclaration>(db) {
            None
            | Some(
                AnyRsGenericDeclaration::StructItem(_)
                | AnyRsGenericDeclaration::EnumItem(_)
                | AnyRsGenericDeclaration::TypeAlias(_)
                | AnyRsGenericDeclaration::TraitItem(_),
            ) => {}
            Some(_) => self.add(RsDiagnostic::new(
                default.node_key(),
                RsDiagnosticKind::DefaultsConstGenericNotAllowed {
                    expr: default.clone(),
                },
            )),
        }
    }

    fn check_const_arguments(&mut self, args: &[PsiNode<RsExpr>]) {
        let db = self.db;
        for expr in args {
            let ok = match expr.kind() {
                SyntaxKind::LIT_EXPR | SyntaxKind::BLOCK_EXPR => true,
                SyntaxKind::PATH_EXPR => expr
                    .cast::<RsPathExpr>()
                    .and_then(|it| it.path(db))
                    .is_some_and(|path| !path.has_colon_colon(db)),
                SyntaxKind::UNARY_EXPR => expr.cast::<RsUnaryExpr>().is_some_and(|unary| {
                    unary.syntax_node(db).minus().is_some()
                        && unary.expr(db).is_some_and(|it| it.type_(db).is_numeric())
                }),
                _ => false,
            };

            if !ok {
                self.add(RsDiagnostic::new(
                    expr.node_key(),
                    RsDiagnosticKind::InvalidConstGenericArgument { expr: expr.clone() },
                ));
            }
        }
    }
}

/// Whether `args` (an `RsTypeArgumentList` or `RsValueParameterList`) is a part of a type
/// rather than of an expression.
fn is_type_part(args: &SyntaxNode) -> bool {
    args.ancestors()
        .find(|it| {
            RsTypeReference::can_cast(it.kind())
                || it.kind() == SyntaxKind::TRAIT_REF.raw()
                || RsExpr::can_cast(it.kind())
        })
        .is_some_and(|it| !RsExpr::can_cast(it.kind()))
}

/// The child token of `node` of the given kind, IntelliJ's `node.findChildByType`.
fn child_token(node: &SyntaxNode, kind: SyntaxKind) -> Option<SyntaxToken> {
    node.children_with_tokens()
        .filter_map(SyntaxElement::into_token)
        .find(|it| it.kind() == kind.raw())
}

/// Whether the return type of a function inside a trait impl makes `impl Trait` feature gated
/// rather than forbidden.
fn is_feature_gated(db: &RoverDb, invalid_context: &PsiNode<RsNode>) -> bool {
    has_kind(invalid_context, SyntaxKind::RET_TYPE)
        && invalid_context
            .parent(db)
            .and_then(|parent| {
                parent
                    .ancestor_strict_with_stop_at::<AnyRsTraitOrImpl>(db, AnyRsAbstractable::KINDS)
            })
            .is_some_and(|it| it.implemented_trait(db).is_some())
}
