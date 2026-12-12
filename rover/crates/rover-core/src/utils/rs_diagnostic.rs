//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/utils/RsDiagnostic.kt
//!
//! Diagnostics produced by the semantic engine, as pure data.
//!
//! The engine reports an [`RsDiagnostic`] with [`FixDescriptor`]s describing the quick fixes;
//! the IDE layer turns them into annotations and attaches the concrete quick fixes.

use std::any::Any;
use std::fmt;
use std::sync::{Arc, LazyLock};

use indexmap::{IndexMap, IndexSet};
use rover_base::bundle::RsBundle;
use rover_base::colors::RsColor;
use rover_base::stdext::UtilsStrExt;
use rover_base::text::TextRange;
use rover_cargo::project::workspace::PackageOrigin;
use rover_cargo::toolchain::impl_::rustc_version::{RustChannel, RustcVersion};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsAssocTypeBinding, RsBlockExpr, RsCallExpr, RsCastExpr, RsContExpr, RsEnumVariant, RsExpr,
    RsFunction, RsImplItem, RsInnerAttr, RsLifetime, RsLitExpr, RsMatchExpr, RsMetaItem,
    RsModDeclItem, RsOuterAttr, RsPat, RsPatBinding, RsPatField, RsPatTupleStruct, RsPolybound,
    RsSelfParameter, RsStructLiteralField, RsTraitItem, RsTraitRef, RsTraitType, RsTupleFieldDecl,
    RsTypeReference, RsVis, RsVisRestriction,
};
use rover_syntax::ptr::{NodeKey, SyntaxNodePtr};
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rustc_hash::{FxBuildHasher, FxHashMap, FxHashSet};
use smol_str::SmolStr;

use crate::check_match::pattern::Pattern;
use crate::import::rs_import_helper::RsImportHelper;
use crate::lang_core::compiler_feature::CompilerFeature;
use crate::presentation::type_rendering::TypeRenderingExt;
use crate::psi::element::{
    AnyRsElement, AnyRsItemElement, AnyRsMod, AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode,
    RsElement, RsFileNode, RsNode,
};
use crate::psi::ext::{
    AnyRsQualifiedNamedElement, RsElementExt, RsElementPsiElementExt, RsGenericDeclarationExt,
    RsItemElementExt, RsNamedElement, RsPatFieldExt, RsReferenceElementBase, RsSelfParameterExt,
    RsTraitItemExt, RsTraitOrImpl, RsTupleFieldDeclExt,
};
use crate::resolve::scope_entry::Namespace;
use crate::resolve::{ImplLookup, KnownItems};
use crate::types::bound_element::BoundElement;
use crate::types::extensions::ExtensionsRsExprExt;
use crate::types::infer::fold::FoldExt;
use crate::types::trait_ref::TraitRef;
use crate::types::ty::ty::{
    Mutability, Ty, TyInfer, TyKind, TyReference, TypeFoldable, TypeFolder, TypeVisitable,
    TypeVisitor,
};

macro_rules! message {
    ($key:literal $(, $arg:expr)* $(,)?) => {
        RsBundle::message($key, &[$(&$arg),*])
    };
}

/// A diagnostic reported for `element` (or for the range from `element` to `end_element`).
#[derive(Debug, Clone)]
pub struct RsDiagnostic {
    pub element: NodeKey,
    pub end_element: Option<NodeKey>,
    pub kind: RsDiagnosticKind,
}

impl RsDiagnostic {
    pub fn new(element: NodeKey, kind: RsDiagnosticKind) -> RsDiagnostic {
        RsDiagnostic {
            element,
            end_element: None,
            kind,
        }
    }

    pub fn with_end_element(
        element: NodeKey,
        end_element: Option<NodeKey>,
        kind: RsDiagnosticKind,
    ) -> RsDiagnostic {
        RsDiagnostic {
            element,
            end_element,
            kind,
        }
    }

    /// `TypeError` for `element`, capturing the rendering of the types right away if they
    /// contain inference variables.
    pub fn type_error(
        db: &RoverDb,
        element: &impl PsiElement,
        expected_ty: Ty,
        actual_ty: Ty,
    ) -> RsDiagnostic {
        RsDiagnostic::new(
            element.node_key(),
            RsDiagnosticKind::TypeError(TypeError::new(db, element, expected_ty, actual_ty)),
        )
    }

    /// `DuplicateEnumDiscriminant`, reported for the discriminant expression of `variant` (or
    /// for `variant` itself if it has none).
    pub fn duplicate_enum_discriminant(
        db: &RoverDb,
        variant: PsiNode<RsEnumVariant>,
        id: i64,
    ) -> RsDiagnostic {
        let element = variant
            .try_syntax_node(db)
            .and_then(|it| it.variant_discriminant())
            .and_then(|it| it.expr())
            .map_or_else(|| variant.node_key(), |expr| expr.syntax().node_key());
        RsDiagnostic::new(
            element,
            RsDiagnosticKind::DuplicateEnumDiscriminant { variant, id },
        )
    }

    /// `ReprForEmptyEnumError`, reported for the name of the path of the meta item of `attr`
    /// (or for the meta item itself if it has no path).
    pub fn repr_for_empty_enum_error(db: &RoverDb, attr: PsiNode<RsNode>) -> RsDiagnostic {
        let meta_item = attr
            .cast::<RsOuterAttr>()
            .and_then(|it| it.meta_item(db))
            .or_else(|| attr.cast::<RsInnerAttr>().and_then(|it| it.meta_item(db)));
        let element = meta_item
            .as_ref()
            .and_then(|it| it.path(db))
            .and_then(|it| it.reference_name_element(db))
            .map(|it| token_key(&it))
            .or_else(|| meta_item.map(|it| it.node_key()))
            .unwrap_or_else(|| attr.node_key());
        RsDiagnostic::new(element, RsDiagnosticKind::ReprForEmptyEnumError { attr })
    }

    /// `DuplicateDefinitionError` for an item named `item_name` in `item_namespace` defined
    /// more than once in `scope`:
    ///
    /// - `E0428`: item vs item
    /// - `E0255`: item vs import
    /// - `E0260`: item vs extern crate
    /// - `E0252`: import vs import
    /// - `E0254`: import vs extern crate
    /// - `E0259`: extern crate vs extern crate
    pub fn duplicate_definition_error(
        element: NodeKey,
        item_namespace: Namespace,
        item_name: SmolStr,
        scope: &impl PsiElement,
        error_code: RsErrorCode,
    ) -> RsDiagnostic {
        RsDiagnostic::new(
            element,
            RsDiagnosticKind::DuplicateDefinitionError {
                item_type: item_namespace.item_name().into(),
                item_name,
                scope_type: format_scope(scope).into(),
                error_code,
            },
        )
    }

    /// `IncorrectVisibilityRestriction`, reported for the path of `vis_restriction`.
    pub fn incorrect_visibility_restriction(
        db: &RoverDb,
        vis_restriction: PsiNode<RsVisRestriction>,
    ) -> RsDiagnostic {
        let element = vis_restriction
            .path(db)
            .map_or_else(|| vis_restriction.node_key(), |it| it.node_key());
        RsDiagnostic::new(
            element,
            RsDiagnosticKind::IncorrectVisibilityRestriction { vis_restriction },
        )
    }

    /// `ModuleNotFound`, reported for the name of `mod_decl`.
    pub fn module_not_found(db: &RoverDb, mod_decl: PsiNode<RsModDeclItem>) -> RsDiagnostic {
        let element = mod_decl
            .try_syntax_node(db)
            .and_then(|it| it.identifier())
            .map_or_else(|| mod_decl.node_key(), |it| token_key(&it));
        RsDiagnostic::new(element, RsDiagnosticKind::ModuleNotFound { mod_decl })
    }

    /// `NonExhaustiveMatch`, reported for the `match` keyword of `match_expr`. `patterns` are
    /// the missing patterns.
    pub fn non_exhaustive_match(
        db: &RoverDb,
        match_expr: PsiNode<RsMatchExpr>,
        patterns: Vec<Pattern>,
    ) -> RsDiagnostic {
        let element = match_expr
            .try_syntax_node(db)
            .and_then(|it| it.match_())
            .map_or_else(|| match_expr.node_key(), |it| token_key(&it));
        RsDiagnostic::new(
            element,
            RsDiagnosticKind::NonExhaustiveMatch {
                match_expr,
                patterns,
            },
        )
    }

    /// `ExpectedFunction`, reported for the callee of `call_expr`.
    pub fn expected_function(db: &RoverDb, call_expr: PsiNode<RsCallExpr>) -> RsDiagnostic {
        let element = call_expr
            .try_syntax_node(db)
            .and_then(|it| it.expr())
            .map_or_else(|| call_expr.node_key(), |it| it.syntax().node_key());
        RsDiagnostic::new(element, RsDiagnosticKind::ExpectedFunction { call_expr })
    }

    /// The range the diagnostic is reported for: from the start of `element` to the end of
    /// `end_element`, or the range of `element`.
    pub fn text_range(&self) -> TextRange {
        match self.end_element {
            Some(end_element) => {
                TextRange::new(self.element.ptr.range.start(), end_element.ptr.range.end())
            }
            None => self.element.ptr.range,
        }
    }

    /// Computes the severity, error code, messages and fixes of the diagnostic. The fixes are
    /// the [`FixDescriptor`]s the diagnostic carries or that are determined by the diagnostic
    /// alone; fixes computed from the code are added by the IDE layer.
    pub fn prepare(&self, db: &RoverDb) -> PreparedAnnotation {
        use RsDiagnosticKind as K;
        use RsErrorCode::*;

        let element = self.element;
        match &self.kind {
            K::TypeError(error) => {
                let description = error.description.clone().unwrap_or_else(|| {
                    let use_qualified_name = conflicting_names_at(
                        db,
                        element,
                        &[error.expected_ty.clone(), error.actual_ty.clone()],
                    );
                    expected_found_with(
                        db,
                        &error.expected_ty,
                        &error.actual_ty,
                        &use_qualified_name,
                    )
                });
                PreparedAnnotation {
                    description,
                    ..error_annotation(Some(E0308), message!("inspection.message.mismatched.types"))
                }
            }
            K::DerefError { ty } => {
                let use_qualified_name =
                    conflicting_names_at(db, element, std::slice::from_ref(ty));
                error_annotation(
                    Some(E0614),
                    message!(
                        "inspection.message.type.cannot.be.dereferenced",
                        rendered(db, ty, &use_qualified_name)
                    ),
                )
            }
            K::AccessError {
                error_code,
                item_type,
                fix,
            } => with_fixes(
                error_annotation(
                    Some(*error_code),
                    message!(
                        "inspection.message.private",
                        item_type,
                        key_text(db, element)
                    ),
                ),
                list_of_fixes([fix.clone()]),
            ),
            K::StructFieldAccessError {
                field_name,
                struct_name,
                fix,
            } => {
                let in_struct_literal = resolve_key(db, element)
                    .and_then(|it| it.parent())
                    .is_some_and(|it| it.kind() == SyntaxKind::STRUCT_LITERAL_FIELD.raw());
                with_fixes(
                    error_annotation(
                        Some(if in_struct_literal { E0451 } else { E0616 }),
                        message!(
                            "inspection.message.field.struct.private",
                            field_name,
                            struct_name
                        ),
                    ),
                    list_of_fixes([fix.clone()]),
                )
            }
            K::UnsafeError { message, .. } => error_annotation(Some(E0133), message.clone()),
            K::TypePlaceholderForbiddenError => error_annotation(
                Some(E0121),
                message!(
                    "inspection.message.type.placeholder.not.allowed.within.types.on.item.signatures"
                ),
            ),
            K::ImplDropForNonAdtError => error_annotation(
                Some(E0120),
                message!("inspection.message.drop.can.be.only.implemented.by.structs.enums"),
            ),
            K::SelfInStaticMethodError { .. } => error_annotation(
                Some(E0424),
                message!("inspection.message.self.keyword.was.used.in.static.method"),
            ),
            K::UnnecessaryVisibilityQualifierError { element } => with_fixes(
                error_annotation(
                    Some(E0449),
                    message!("inspection.message.unnecessary.visibility.qualifier"),
                ),
                list_of_fixes([Some(FixDescriptor::RemoveElement {
                    element: element.node_key(),
                    removing_element_name: "visibility qualifier".to_owned(),
                })]),
            ),
            K::UnsafeNegativeImplementationError => error_annotation(
                Some(E0198),
                message!("inspection.message.negative.implementations.are.not.unsafe"),
            ),
            K::UnsafeTraitImplError { trait_name } => error_annotation(
                Some(E0199),
                message!(
                    "inspection.message.implementing.trait.not.unsafe",
                    trait_name
                ),
            ),
            K::TraitMissingUnsafeImplError { trait_name } => error_annotation(
                Some(E0200),
                message!(
                    "inspection.message.trait.requires.unsafe.impl.declaration",
                    trait_name
                ),
            ),
            K::IncorrectlyPlacedInlineAttr { .. } => error_annotation(
                Some(E0518),
                message!("inspection.message.attribute.should.be.applied.to.function.or.closure"),
            ),
            K::TraitMissingUnsafeImplAttributeError {
                attr_requiring_unsafe_impl,
            } => error_annotation(
                Some(E0569),
                message!(
                    "inspection.message.requires.unsafe.impl.declaration.due.to.attribute",
                    attr_requiring_unsafe_impl
                ),
            ),
            K::UnknownMemberInTraitError { member, trait_name } => {
                let item_type = match member.kind() {
                    SyntaxKind::TYPE_ALIAS => message!("inspection.message.type2"),
                    SyntaxKind::CONSTANT => message!("inspection.message.const2"),
                    _ => message!("inspection.message.method"),
                };
                error_annotation(
                    Some(unknown_member_in_trait_error_code(member)),
                    message!(
                        "inspection.message.not.member.trait",
                        item_type,
                        name_or_empty(db, member),
                        trait_name
                    ),
                )
            }
            K::MismatchMemberInTraitImplError { member, trait_name } => {
                let item_type = match member.kind() {
                    SyntaxKind::TYPE_ALIAS => message!("inspection.message.type"),
                    SyntaxKind::CONSTANT => message!("inspection.message.const"),
                    _ => message!("intention.name.method"),
                };
                error_annotation(
                    Some(mismatch_member_in_trait_impl_error_code(member)),
                    message!(
                        "inspection.message.item.associated.which.doesn.t.match.its.trait",
                        name_or_empty(db, member),
                        item_type,
                        trait_name
                    ),
                )
            }
            K::ImplBothCopyAndDropError => error_annotation(
                Some(E0184),
                message!("inspection.message.cannot.implement.both.copy.drop"),
            ),
            K::DeclMissingFromTraitError {
                fn_,
                self_parameter,
                ..
            } => error_annotation(
                Some(E0185),
                message!(
                    "inspection.message.method.has.declaration.in.impl.but.not.in.trait",
                    name_or_empty(db, fn_),
                    canonical_decl(db, self_parameter)
                ),
            ),
            K::DeclMissingFromImplError {
                fn_,
                self_parameter,
                ..
            } => error_annotation(
                Some(E0186),
                message!(
                    "inspection.message.method.has.declaration.in.trait.but.not.in.impl",
                    name_or_empty(db, fn_),
                    canonical_decl(db, self_parameter)
                ),
            ),
            K::ExplicitCallToDrop => error_annotation(
                Some(E0040),
                message!(
                    "inspection.message.explicit.calls.to.drop.are.forbidden.use.std.mem.drop.instead"
                ),
            ),
            K::TraitParamCountMismatchError {
                fn_,
                trait_name,
                params_count,
                super_params_count,
            } => error_annotation(
                Some(E0050),
                message!(
                    "inspection.message.method.has.but.declaration.in.trait.has",
                    name_or_empty(db, fn_),
                    params_count,
                    pluralize("parameter", *params_count),
                    trait_name,
                    super_params_count
                ),
            ),
            K::CastAsBoolError { .. } => error_annotation(
                Some(E0054),
                message!("inspection.message.it.not.allowed.to.cast.to.bool"),
            ),
            K::ConstItemReferToStaticError {
                element,
                const_context,
            } => {
                let text = element.text(db);
                let header = match const_context {
                    RsConstContextKind::Constant(psi) => message!(
                        "inspection.message.const.cannot.refer.to.static",
                        name_or_empty(db, psi),
                        text
                    ),
                    RsConstContextKind::ConstFn(psi) => message!(
                        "inspection.message.constant.function.cannot.refer.to.static",
                        name_or_empty(db, psi),
                        text
                    ),
                    RsConstContextKind::EnumVariantDiscriminant(psi) => message!(
                        "inspection.message.enum.variant.s.discriminant.value.cannot.refer.to.static",
                        name_or_empty(db, psi),
                        text
                    ),
                    RsConstContextKind::ArraySize => {
                        message!("inspection.message.array.size.cannot.refer.to.static", text)
                    }
                    RsConstContextKind::ConstGenericArgument => message!(
                        "inspection.message.const.generic.argument.cannot.refer.to.static",
                        text
                    ),
                };
                error_annotation(Some(E0013), header)
            }
            K::IncorrectFunctionArgumentCountError {
                expected_count,
                real_count,
                function_type,
                fixes,
            } => with_fixes(
                error_annotation(
                    Some(function_type.error_code()),
                    message!(
                        "inspection.message.this.function.takes.choice.at.least.but.choice.was.were.supplied",
                        if function_type.variadic() { 0 } else { 1 },
                        expected_count,
                        pluralize("parameter", *expected_count),
                        real_count,
                        pluralize("parameter", *real_count),
                        if *real_count == 1 { 0 } else { 1 }
                    ),
                ),
                fixes.clone(),
            ),
            K::ReturnMustHaveValueError => error_annotation(
                Some(E0069),
                message!("inspection.message.return.in.function.whose.return.type.not"),
            ),
            K::DuplicateEnumDiscriminant { id, .. } => error_annotation(
                Some(E0081),
                message!("inspection.message.discriminant.value.already.exists", id),
            ),
            K::ReprForEmptyEnumError { .. } => error_annotation(
                Some(E0084),
                message!("inspection.message.enum.with.no.variants.can.t.have.repr.attribute"),
            ),
            K::DuplicateFieldError { field_name } => error_annotation(
                Some(E0124),
                message!("inspection.message.field.already.declared", field_name),
            ),
            K::InvalidStartAttrError(error) => {
                let header = match error {
                    InvalidStartAttrError::ReturnMismatch => message!(
                        "inspection.message.functions.with.start.attribute.must.return.isize"
                    ),
                    InvalidStartAttrError::InvalidOwner => message!(
                        "inspection.message.start.attribute.can.be.placed.only.on.functions"
                    ),
                    InvalidStartAttrError::InvalidParam { num } => {
                        let expected = match num {
                            0 => "`isize` as first parameter",
                            1 => "`*const *const u8` as second parameter",
                            _ => "the following signature: `fn(isize, *const *const u8) -> isize`",
                        };
                        message!(
                            "inspection.message.functions.with.start.attribute.must.have",
                            expected
                        )
                    }
                };
                error_annotation(Some(E0132), header)
            }
            K::ReservedLifetimeNameError { lifetime_name } => error_annotation(
                Some(E0262),
                message!("inspection.message.reserved.lifetime.name", lifetime_name),
            ),
            K::LoopOnlyKeywordUsedInClosureError => error_annotation(
                Some(E0267),
                message!(
                    "inspection.message.cannot.be.used.in.closures.only.inside.loop.while.blocks",
                    key_text(db, element)
                ),
            ),
            K::LoopOnlyKeywordUsedOutsideOfLoopError => error_annotation(
                Some(E0268),
                message!(
                    "inspection.message.may.only.be.used.inside.loop.while.blocks",
                    key_text(db, element)
                ),
            ),
            K::DuplicateBindingError { field_name } => error_annotation(
                Some(E0415),
                message!(
                    "inspection.message.identifier.bound.more.than.once.in.this.parameter.list",
                    field_name
                ),
            ),
            K::RepeatedIdentifierInPattern { name, .. } => error_annotation(
                Some(E0416),
                message!(
                    "inspection.message.identifier.bound.more.than.once.in.same.pattern",
                    name
                ),
            ),
            K::DuplicateGenericParameterError { generic_param_name } => error_annotation(
                Some(E0403),
                message!(
                    "inspection.message.name.already.used.for.generic.parameter.in.this.item.s.generic.parameters",
                    generic_param_name
                ),
            ),
            K::NotTraitError { found } => error_annotation(
                Some(E0404),
                message!(
                    "inspection.message.expected.trait.found",
                    found.item_kind_name(db),
                    name_or_empty(db, found)
                ),
            ),
            K::DuplicateAssociatedItemError { field_name } => error_annotation(
                Some(E0201),
                message!(
                    "inspection.message.duplicate.definitions.with.name",
                    field_name
                ),
            ),
            K::DuplicateDefinitionError {
                item_type,
                item_name,
                scope_type,
                error_code,
            } => PreparedAnnotation {
                description: message!(
                    "tooltip.must.be.defined.only.once.in.namespace.this",
                    item_name,
                    item_type,
                    scope_type
                ),
                ..error_annotation(
                    Some(*error_code),
                    message!("inspection.message.name.defined.multiple.times", item_name),
                )
            },
            K::ImplSizedError => error_annotation(
                Some(E0322),
                message!("inspection.message.explicit.impls.for.sized.trait.are.not.permitted"),
            ),
            K::ImplUnsizeError => error_annotation(
                Some(E0328),
                message!("inspection.message.explicit.impls.for.unsize.trait.are.not.permitted"),
            ),
            K::ConstTraitFnError => error_annotation(
                Some(E0379),
                message!("inspection.message.trait.functions.cannot.be.declared.const"),
            ),
            K::UndeclaredLabelError { element } => error_annotation(
                Some(E0426),
                message!("inspection.message.use.undeclared.label", element.text(db)),
            ),
            K::UnreachableLabelError { element } => error_annotation(
                Some(E0767),
                message!("inspection.message.use.unreachable.label", element.text(db)),
            ),
            K::UndeclaredLifetimeError { lifetime } => error_annotation(
                Some(E0261),
                message!(
                    "inspection.message.use.undeclared.lifetime.name",
                    lifetime.text(db)
                ),
            ),
            K::TraitItemsMissingImplError { missing, .. } => error_annotation(
                Some(E0046),
                message!(
                    "inspection.message.not.all.trait.items.implemented.missing",
                    missing
                ),
            ),
            K::CrateNotFoundError { crate_name } => PreparedAnnotation {
                severity: Severity::UnknownSymbol,
                ..error_annotation(
                    Some(E0463),
                    message!("inspection.message.can.t.find.crate.for", crate_name),
                )
            },
            K::TraitIsNotImplemented {
                description, fixes, ..
            } => with_fixes(
                error_annotation(Some(E0277), description.clone()),
                to_quick_fix_info(fixes),
            ),
            K::SizedTraitIsNotImplemented { ty, .. } => {
                let ty = ty.render(
                    db,
                    None,
                    usize::MAX,
                    "<unknown>",
                    "<anonymous>",
                    "'<unknown>",
                    "<unknown>",
                    "{integer}",
                    "{float}",
                    &FxHashSet::default(),
                    true,
                    false,
                    false,
                    false,
                );
                PreparedAnnotation {
                    description: message!(
                        "tooltip.does.not.have.constant.size.known.at.compile.time",
                        ty
                    ),
                    ..error_annotation(
                        Some(E0277),
                        message!(
                            "inspection.message.trait.bound.std.marker.sized.not.satisfied",
                            ty
                        ),
                    )
                }
            }
            K::SuperTraitIsNotImplemented {
                type_,
                missing_trait,
                fix,
                ..
            } => {
                let type_text = type_.short_presentable_text(db);
                PreparedAnnotation {
                    description: message!(
                        "tooltip.trait.not.implemented.for",
                        missing_trait,
                        type_text
                    ),
                    fixes: fix.iter().cloned().collect(),
                    ..error_annotation(
                        Some(E0277),
                        message!(
                            "inspection.message.trait.bound.not.satisfied",
                            type_text,
                            missing_trait
                        ),
                    )
                }
            }
            K::ExperimentalFeature { message, fixes } => with_fixes(
                error_annotation(Some(E0658), message.clone()),
                to_quick_fix_info(fixes),
            ),
            K::RemovedFeature { message, fixes } => with_fixes(
                error_annotation(None, message.clone()),
                to_quick_fix_info(fixes),
            ),
            K::UndeclaredTypeOrModule => {
                if element.ptr.raw_kind != SyntaxKind::CRATE.raw() {
                    tracing::error!(
                        "Unexpected element type: `{:?}`",
                        SyntaxKind::from_raw(element.ptr.raw_kind)
                    );
                }
                error_annotation(
                    Some(E0433),
                    message!(
                        "inspection.message.crate.in.paths.can.only.be.used.in.start.position"
                    ),
                )
            }
            K::MissingLifetimeSpecifier => error_annotation(
                Some(E0106),
                message!("inspection.message.missing.lifetime.specifier"),
            ),
            K::WrongNumberOfLifetimeArguments {
                expected_lifetimes,
                actual_lifetimes,
            } => error_annotation(
                Some(E0107),
                message!(
                    "inspection.message.wrong.number.lifetime.arguments.expected.found",
                    expected_lifetimes,
                    actual_lifetimes
                ),
            ),
            K::WrongNumberOfGenericArguments { error_text, fixes } => with_fixes(
                error_annotation(Some(E0107), error_text.clone()),
                to_quick_fix_info(fixes),
            ),
            K::WrongOrderOfGenericArguments { error_text, fixes } => with_fixes(
                error_annotation(Some(E0747), error_text.clone()),
                to_quick_fix_info(fixes),
            ),
            K::WrongNumberOfGenericParameters { error_text } => {
                error_annotation(Some(E0049), error_text.clone())
            }
            K::ImplForNonAdtError => error_annotation(
                Some(E0118),
                message!("inspection.message.can.impl.only.struct.s.enum.s.union.s.trait.objects"),
            ),
            K::InclusiveRangeWithNoEndError => error_annotation(
                Some(E0586),
                message!("inspection.message.inclusive.ranges.must.be.bounded.at.end.b.or.b"),
            ),
            K::InvalidReprAlign { message, fixes } => with_fixes(
                error_annotation(Some(E0589), message.clone()),
                to_quick_fix_info(fixes),
            ),
            K::CannotAssignToImmutable { message, fix } => with_fixes(
                error_annotation(
                    Some(E0594),
                    message!("inspection.message.cannot.assign.to", message),
                ),
                list_of_fixes([fix.clone()]),
            ),
            K::CannotReassignToImmutable { fix } => with_fixes(
                error_annotation(
                    Some(E0384),
                    message!("inspection.message.cannot.assign.twice.to.immutable.variable"),
                ),
                list_of_fixes([fix.clone()]),
            ),
            K::IncorrectVisibilityRestriction { .. } => PreparedAnnotation {
                description: message!(
                    "tooltip.visibility.restriction.with.module.path.should.start.with.in.keyword"
                ),
                ..error_annotation(
                    Some(E0704),
                    message!("inspection.message.incorrect.visibility.restriction"),
                )
            },
            K::RustHasNoIncDecOperator { element } => error_annotation(
                None,
                message!(
                    "inspection.message.rust.has.no.incdec.operator",
                    inc_dec_operator_name(db, element)
                ),
            ),
            K::VisibilityRestrictionMustBeAncestorModule => error_annotation(
                Some(E0742),
                message!(
                    "inspection.message.visibilities.can.only.be.restricted.to.ancestor.modules"
                ),
            ),
            K::ModuleNotFound { mod_decl } => PreparedAnnotation {
                severity: Severity::UnknownSymbol,
                ..error_annotation(
                    Some(E0583),
                    message!(
                        "inspection.message.file.not.found.for.module",
                        name_or_empty(db, mod_decl)
                    ),
                )
            },
            K::NonExhaustiveMatch { .. } => error_annotation(
                Some(E0004),
                message!("inspection.message.match.must.be.exhaustive"),
            ),
            K::ExpectedFunction { .. } => error_annotation(
                Some(E0618),
                message!(
                    "inspection.message.expected.function.found",
                    key_text(db, element)
                ),
            ),
            K::IncorrectlyDeclaredAlignRepresentationHint { message, fixes } => with_fixes(
                error_annotation(Some(E0693), message.clone()),
                to_quick_fix_info(fixes),
            ),
            K::UnlabeledControlFlowExpr => error_annotation(
                Some(E0695),
                message!(
                    "inspection.message.unlabeled.inside.labeled.block",
                    key_text(db, element)
                ),
            ),
            K::ReprIntRequired => error_annotation(
                Some(E0732),
                message!("inspection.message.repr.inttype.must.be.specified"),
            ),
            K::NonStructuralMatchTypeAsConstGenericParameter { type_name } => error_annotation(
                Some(E0741),
                message!(
                    "inspection.message.doesn.t.derive.both.partialeq.eq",
                    type_name
                ),
            ),
            K::ImplTraitNotAllowedHere { fixes, .. } => with_fixes(
                error_annotation(
                    Some(E0562),
                    message!(
                        "inspection.message.impl.trait.not.allowed.outside.function.inherent.method.return.types"
                    ),
                ),
                to_quick_fix_info(fixes),
            ),
            K::ImplTraitNotAllowedInPathParams { .. } => error_annotation(
                Some(E0667),
                message!("inspection.message.impl.trait.not.allowed.in.path.parameters"),
            ),
            K::NestedImplTraitNotAllowed { .. } => error_annotation(
                Some(E0666),
                message!("inspection.message.nested.impl.trait.not.allowed"),
            ),
            K::MissingFieldsInTuplePattern {
                declaration,
                expected_amount,
                actual_amount,
                ..
            } => {
                let item_type = if declaration.kind() == SyntaxKind::ENUM_VARIANT {
                    message!("inspection.message.enum.variant")
                } else {
                    message!("inspection.message.tuple.struct")
                };
                error_annotation(
                    Some(E0023),
                    message!(
                        "inspection.message.pattern.does.not.correspond.to.its.declaration.expected.found",
                        item_type,
                        expected_amount,
                        pluralize("field", *expected_amount),
                        actual_amount
                    ),
                )
            }
            K::MissingFieldsInStructPattern {
                declaration,
                missing_fields,
                ..
            } => {
                let item_type = if declaration.kind() == SyntaxKind::ENUM_VARIANT {
                    message!("inspection.message.enum.variant")
                } else {
                    message!("inspection.message.struct")
                };
                let missing_field_names = missing_fields
                    .iter()
                    .map(|it| format!("`{}`", name_or_empty(db, it)))
                    .collect::<Vec<_>>()
                    .join(", ");
                error_annotation(
                    Some(E0027),
                    message!(
                        "inspection.message.pattern.does.not.mention",
                        item_type,
                        pluralize("field", missing_fields.len()),
                        missing_field_names
                    ),
                )
            }
            K::ExtraFieldInStructPattern {
                extra_field,
                kind_name,
            } => error_annotation(
                Some(E0026),
                message!(
                    "inspection.message.extra.field.found.in.pattern",
                    kind_name,
                    extra_field.pat_field_kind(db).field_name(db)
                ),
            ),
            K::RepeatedFieldInStructPattern { name, .. } => error_annotation(
                Some(E0025),
                message!(
                    "inspection.message.field.bound.multiple.times.in.pattern",
                    name
                ),
            ),
            K::ExtraFieldInTupleStructPattern {
                extra_fields_amount,
                expected_amount,
                ..
            } => error_annotation(
                Some(E0023),
                message!(
                    "inspection.message.extra.fields.found.in.tuple.struct.pattern.expected.found",
                    expected_amount,
                    extra_fields_amount
                ),
            ),
            K::MissingFieldsInUnionPattern { .. } => error_annotation(
                None,
                message!("inspection.message.union.patterns.requires.field"),
            ),
            K::TooManyFieldsInUnionPattern { .. } => error_annotation(
                None,
                message!("inspection.message.union.patterns.should.have.exactly.one.field"),
            ),
            K::MainFunctionNotFound { crate_name, .. } => error_annotation(
                Some(E0601),
                message!(
                    "inspection.message.main.function.not.found.in.crate",
                    crate_name
                ),
            ),
            K::AsyncMainFunction {
                entry_point_name,
                fixes,
            } => with_fixes(
                error_annotation(
                    Some(E0752),
                    message!("inspection.message.main.is.async", entry_point_name),
                ),
                to_quick_fix_info(fixes),
            ),
            K::NonConstantValueInConstantError => error_annotation(
                Some(E0435),
                message!("inspection.message.non.constant.value.was.used.in.constant.expression"),
            ),
            K::LiteralOutOfRange { value, ty, fix } => with_fixes(
                error_annotation(
                    None,
                    message!("inspection.message.literal.out.of.range", value, ty),
                ),
                list_of_fixes([fix.clone()]),
            ),
            K::NonConstantCallInConstantError => error_annotation(
                Some(E0015),
                message!(
                    "inspection.message.calls.in.constants.are.limited.to.constant.functions.tuple.structs.tuple.variants"
                ),
            ),
            K::DeriveAttrUnsupportedItem { .. } => error_annotation(
                Some(E0774),
                message!("inspection.message.derive.may.only.be.applied.to.structs.enums.unions"),
            ),
            K::NoAttrParentheses { attr_name, .. } => error_annotation(
                None,
                message!(
                    "inspection.message.malformed.attribute.input.missing.parentheses",
                    attr_name
                ),
            ),
            K::ReprAttrUnsupportedItem { error_text } => {
                error_annotation(Some(E0517), error_text.clone())
            }
            K::UnrecognizedReprAttribute { repr_name } => error_annotation(
                Some(E0552),
                message!("inspection.message.unrecognized.representation", repr_name),
            ),
            K::InvalidReexport {
                name,
                exported_item,
            } => error_annotation(
                Some(if AnyRsMod::can_cast(exported_item.raw_kind()) {
                    E0365
                } else {
                    E0364
                }),
                message!("inspection.message.private.cannot.be.re.exported", name),
            ),
            K::DefaultsConstGenericNotAllowed { .. } => error_annotation(
                None,
                message!(
                    "inspection.message.defaults.for.const.parameters.are.only.allowed.in.struct.enum.type.or.trait.definitions"
                ),
            ),
            K::InherentImplDifferentCrateError => error_annotation(
                Some(E0116),
                message!(
                    "inspection.message.cannot.define.inherent.impl.for.type.outside.crate.where.type.defined"
                ),
            ),
            K::TraitImplOrphanRulesError => error_annotation(
                Some(E0117),
                message!(
                    "inspection.message.only.traits.defined.in.current.crate.can.be.implemented.for.arbitrary.types"
                ),
            ),
            K::CfgNotPatternIsMalformed { fixes } => with_fixes(
                error_annotation(
                    Some(E0536),
                    message!("inspection.message.expected.cfg.pattern"),
                ),
                to_quick_fix_info(fixes),
            ),
            K::UnknownCfgPredicate { name, fixes } => with_fixes(
                error_annotation(
                    Some(E0537),
                    message!("inspection.message.invalid.predicate", name),
                ),
                to_quick_fix_info(fixes),
            ),
            K::InvalidAbi { abi_name, .. } => {
                let valid_abis = SUPPORTED_CALLING_CONVENTIONS
                    .keys()
                    .copied()
                    .collect::<Vec<_>>()
                    .join(", ");
                PreparedAnnotation {
                    description: message!("tooltip.valid.abis", valid_abis),
                    ..error_annotation(
                        Some(E0703),
                        message!("inspection.message.invalid.abi.found", abi_name),
                    )
                }
            }
            K::FeatureAttributeInNonNightlyChannel {
                channel_name,
                quick_fix,
            } => with_fixes(
                error_annotation(
                    Some(E0554),
                    message!(
                        "inspection.message.feature.may.not.be.used.on.release.channel",
                        channel_name
                    ),
                ),
                list_of_fixes([quick_fix.clone()]),
            ),
            K::FeatureAttributeHasBeenRemoved {
                feature_name,
                quick_fix,
            } => with_fixes(
                error_annotation(
                    Some(E0557),
                    message!("inspection.message.feature.has.been.removed", feature_name),
                ),
                list_of_fixes([quick_fix.clone()]),
            ),
            K::InvalidConstGenericArgument { .. } => error_annotation(
                None,
                message!(
                    "inspection.message.expressions.must.be.enclosed.in.braces.to.be.used.as.const.generic.arguments"
                ),
            ),
            K::IllegalLifetimeName => error_annotation(
                None,
                message!("inspection.message.lifetimes.cannot.use.keyword.names"),
            ),
            K::InvalidLabelName { label_name } => error_annotation(
                None,
                message!("inspection.message.invalid.label.name", label_name),
            ),
            K::SelfImportNotInUseGroup => error_annotation(
                Some(E0429),
                message!("inspection.message.self.imports.are.only.allowed.within.list"),
            ),
            K::DuplicateSelfInUseGroup => error_annotation(
                Some(E0430),
                message!("inspection.message.self.import.appears.more.than.once.in.list"),
            ),
            K::SelfImportInUseGroupWithEmptyPrefix => error_annotation(
                Some(E0431),
                message!(
                    "inspection.message.self.import.can.only.appear.in.import.list.with.non.empty.prefix"
                ),
            ),
            K::AwaitOutsideAsyncContext { fix } => with_fixes(
                error_annotation(
                    Some(E0728),
                    message!("inspection.message.await.only.allowed.inside.async.functions.blocks"),
                ),
                list_of_fixes([fix.clone()]),
            ),
            K::CannotCaptureDynamicEnvironment { fix } => with_fixes(
                error_annotation(
                    Some(E0434),
                    message!("inspection.message.can.t.capture.dynamic.environment.in.fn.item"),
                ),
                list_of_fixes([fix.clone()]),
            ),
            K::RecursiveAsyncFunction { fix } => with_fixes(
                error_annotation(
                    Some(E0733),
                    message!("inspection.message.recursion.in.async.fn.requires.boxing"),
                ),
                list_of_fixes([fix.clone()]),
            ),
            K::UnknownAssocTypeBinding { name, trait_, .. } => error_annotation(
                Some(E0220),
                message!(
                    "inspection.message.associated.type.not.found.for",
                    name,
                    trait_
                ),
            ),
            K::MissingAssocTypeBindings { missing_types, .. } => {
                let type_text =
                    pluralize(&message!("inspection.message.type"), missing_types.len());
                let missing = missing_types
                    .iter()
                    .map(|it| message!("inspection.message.from.trait", it.name, it.trait_))
                    .collect::<Vec<_>>()
                    .join(", ");
                error_annotation(
                    Some(E0191),
                    message!(
                        "inspection.message.value.associated.must.be.specified",
                        type_text,
                        missing
                    ),
                )
            }
            K::ConstOrTypeParamsInExternError { kinds } => error_annotation(
                Some(E0044),
                message!(
                    "inspection.message.foreign.items.may.not.have.parameters",
                    kinds
                ),
            ),
            K::PatternArgumentInForeignFunctionError => error_annotation(
                Some(E0130),
                message!(
                    "inspection.message.patterns.aren.t.allowed.in.foreign.function.declarations"
                ),
            ),
            K::PatternArgumentInFunctionWithoutBodyError => error_annotation(
                Some(E0642),
                message!("inspection.message.patterns.aren.t.allowed.in.functions.without.bodies"),
            ),
            K::PatternArgumentInFunctionPointerTypeError => error_annotation(
                Some(E0561),
                message!("inspection.message.patterns.aren.t.allowed.in.function.pointer.types"),
            ),
            K::UnsafeInherentImplError { fixes } => with_fixes(
                error_annotation(
                    Some(E0197),
                    message!("inspection.message.inherent.impls.cannot.be.unsafe"),
                ),
                to_quick_fix_info(fixes),
            ),
            K::MainWithGenericsError { fixes } => with_fixes(
                error_annotation(
                    Some(E0131),
                    message!(
                        "inspection.message.main.function.not.allowed.to.have.generic.parameters"
                    ),
                ),
                to_quick_fix_info(fixes),
            ),
            K::MultipleRelaxedBoundsError => error_annotation(
                Some(E0203),
                message!(
                    "inspection.message.type.parameter.has.more.than.one.relaxed.default.bound.only.one.supported"
                ),
            ),
            K::BreakExprInNonLoopError { kind } => error_annotation(
                Some(E0571),
                message!("inspection.message.break.with.value.from.loop", kind),
            ),
            K::BreakContinueInWhileConditionWithoutLoopError { kind, fixes, .. } => with_fixes(
                error_annotation(
                    Some(E0590),
                    message!(
                        "inspection.message.with.no.label.in.condition.while.loop",
                        kind
                    ),
                ),
                to_quick_fix_info(fixes),
            ),
            K::ContinueLabelTargetBlock { fixes, .. } => with_fixes(
                error_annotation(
                    Some(E0696),
                    message!("inspection.message.continue.pointing.to.labeled.block"),
                ),
                to_quick_fix_info(fixes),
            ),
            K::AtLeastOneTraitForObjectTypeError => error_annotation(
                Some(E0224),
                message!("inspection.message.at.least.one.trait.required.for.object.type"),
            ),
            K::ImplCopyForWrongTypeError => error_annotation(
                Some(E0206),
                message!("inspection.message.trait.copy.may.not.be.implemented.for.this.type"),
            ),
            K::LiteralValueInsideDeriveError { fixes } => with_fixes(
                error_annotation(
                    Some(E0777),
                    message!("inspection.message.expected.path.to.trait.found.literal"),
                ),
                to_quick_fix_info(fixes),
            ),
            K::CannotImplForDynAutoTraitError => error_annotation(
                Some(E0785),
                message!("inspection.message.cannot.define.inherent.impl.for.dyn.auto.trait"),
            ),
            K::UnionExprWithWrongFieldCount { fixes } => with_fixes(
                error_annotation(
                    Some(E0784),
                    message!("inspection.message.union.expressions.should.have.exactly.one.field"),
                ),
                to_quick_fix_info(fixes),
            ),
            K::TooManyLifetimeBoundsOnTraitObjectError { fixes } => with_fixes(
                error_annotation(
                    Some(E0226),
                    message!("inspection.message.only.single.explicit.lifetime.bound.permitted"),
                ),
                to_quick_fix_info(fixes),
            ),
            K::ReservedIdentifierIsUsed { fixes } => with_fixes(
                error_annotation(
                    None,
                    message!("inspection.message.reserved.keyword", key_text(db, element)),
                ),
                to_quick_fix_info(fixes),
            ),
            K::NestedQuantificationOfLifetimeBoundsError { fixes, .. } => with_fixes(
                error_annotation(
                    Some(E0316),
                    message!("inspection.message.nested.quantification.lifetimes"),
                ),
                to_quick_fix_info(fixes),
            ),
            K::ManualImplementationOfFnTraitError { fn_type } => with_fixes(
                error_annotation(
                    Some(E0183),
                    message!(
                        "inspection.message.manual.implementations.are.experimental",
                        fn_type
                    ),
                ),
                list_of_fixes([Some(
                    CompilerFeature::unboxed_closures().add_feature_fix(element),
                )]),
            ),
            K::OnlyAutoTraitsInTraitObjectError => error_annotation(
                Some(E0225),
                message!(
                    "inspection.message.only.auto.traits.can.be.used.as.additional.traits.in.trait.object"
                ),
            ),
            K::WrongMetaDelimiters { fix } => PreparedAnnotation {
                description: message!("tooltip.delimiters.should.be"),
                fixes: list_of_fixes([Some(fix.clone())]),
                ..error_annotation(
                    None,
                    message!("inspection.message.wrong.meta.list.delimiters"),
                )
            },
            K::MalformedAttributeInput { name, suggestions } => PreparedAnnotation {
                description: suggestions.clone(),
                ..error_annotation(
                    None,
                    message!("inspection.message.malformed.attribute.input", name),
                )
            },
            K::AttributeSuffixedLiteral { fix } => PreparedAnnotation {
                description: message!(
                    "tooltip.instead.using.suffixed.literal.1u8.0f32.etc.use.unsuffixed.version.etc"
                ),
                fixes: list_of_fixes([Some(fix.clone())]),
                ..error_annotation(
                    None,
                    message!("inspection.message.suffixed.literals.are.not.allowed.in.attributes"),
                )
            },
            K::UnusedAttribute {
                fix,
                is_future_warning,
            } => PreparedAnnotation {
                severity: Severity::Warn,
                description: if *is_future_warning {
                    message!(
                        "tooltip.this.was.previously.accepted.by.compiler.but.being.phased.out.it.will.become.hard.error.in.future.release"
                    )
                } else {
                    String::new()
                },
                fixes: list_of_fixes([Some(fix.clone())]),
                ..error_annotation(None, message!("inspection.message.unused.attribute"))
            },
            K::MultipleAttributes { name, fix } => with_fixes(
                error_annotation(
                    None,
                    message!("inspection.message.multiple.attributes", name),
                ),
                list_of_fixes([Some(fix.clone())]),
            ),
            K::UnsafeAttributeWithoutUnsafe { fix } => with_fixes(
                error_annotation(
                    None,
                    message!("inspection.message.unsafe.attribute.used.without.unsafe"),
                ),
                list_of_fixes([Some(fix.clone())]),
            ),
            K::NotAnUnsafeAttribute { name, fix } => PreparedAnnotation {
                description: message!("tooltip.extraneous.unsafe.is.not.allowed.in.attributes"),
                fixes: list_of_fixes([Some(fix.clone())]),
                ..error_annotation(
                    None,
                    message!("inspection.message.not.an.unsafe.attribute", name),
                )
            },
            K::VariadicParametersUsedOnNonCABIError => error_annotation(
                Some(E0045),
                message!(
                    "inspection.message.c.variadic.function.must.have.compatible.calling.convention.like.c.or.cdecl"
                ),
            ),
            K::MultipleItemsInDeprecatedAttr { item_name } => error_annotation(
                Some(E0538),
                message!("inspection.message.multiple.items", item_name),
            ),
            K::UnknownItemInDeprecatedAttr { item_name } => error_annotation(
                Some(E0541),
                message!("inspection.message.unknown.meta.item", item_name),
            ),
            K::IncorrectItemInDeprecatedAttr => error_annotation(
                Some(E0551),
                message!("inspection.message.incorrect.meta.item"),
            ),
            K::UseOfMovedValueError { fix } => with_fixes(
                error_annotation(Some(E0382), message!("inspection.message.use.moved.value")),
                list_of_fixes([fix.clone()]),
            ),
            K::UseOfUninitializedVariableError { fix } => with_fixes(
                error_annotation(
                    Some(E0381),
                    message!("inspection.message.use.possibly.uninitialized.variable"),
                ),
                list_of_fixes([fix.clone()]),
            ),
            K::MoveOutWhileBorrowedError => error_annotation(
                Some(E0505),
                message!("inspection.message.value.was.moved.out.while.it.was.still.borrowed"),
            ),
            K::TraitObjectWithNoDyn { fix } => {
                let is_at_least_edition_2021 =
                    key_node(db, element).is_some_and(|it| it.is_at_least_edition_2021(db));
                PreparedAnnotation {
                    severity: if is_at_least_edition_2021 {
                        Severity::Error
                    } else {
                        Severity::Warn
                    },
                    description: if is_at_least_edition_2021 {
                        String::new()
                    } else {
                        message!(
                            "tooltip.this.accepted.in.current.edition.rust.but.hard.error.in.rust"
                        )
                    },
                    fixes: list_of_fixes([Some(fix.clone())]),
                    ..error_annotation(
                        Some(E0782),
                        message!("inspection.message.trait.objects.must.include.dyn.keyword"),
                    )
                }
            }
        }
    }

    pub fn inspection_class(&self) -> RsDiagnosticInspectionClass {
        match self.kind {
            RsDiagnosticKind::TypeError(_) => RsDiagnosticInspectionClass::RsTypeCheckInspection,
            RsDiagnosticKind::DerefError { .. } => {
                RsDiagnosticInspectionClass::RsExperimentalChecksInspection
            }
            _ => RsDiagnosticInspectionClass::RsErrorAnnotator,
        }
    }
}

/// The inspection (or annotator) a diagnostic is reported by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[allow(clippy::enum_variant_names)]
pub enum RsDiagnosticInspectionClass {
    RsErrorAnnotator,
    RsTypeCheckInspection,
    RsExperimentalChecksInspection,
}

/// A mismatched types error. `description` captures the rendering of the types when they
/// contain inference variables, which are resolved to more specific types later.
#[derive(Debug, Clone)]
pub struct TypeError {
    pub expected_ty: Ty,
    pub actual_ty: Ty,
    pub description: Option<String>,
}

impl TypeError {
    pub fn new(
        db: &RoverDb,
        element: &impl PsiElement,
        expected_ty: Ty,
        actual_ty: Ty,
    ) -> TypeError {
        let description = (expected_ty.has_ty_infer() || actual_ty.has_ty_infer())
            .then(|| expected_found(db, element, &expected_ty, &actual_ty));
        TypeError {
            expected_ty,
            actual_ty,
            description,
        }
    }

    pub fn is_actual_ty_numeric(&self) -> bool {
        matches!(
            self.actual_ty.kind(),
            TyKind::Integer(..)
                | TyKind::Float(..)
                | TyKind::Infer(TyInfer::IntVar(_) | TyInfer::FloatVar(_))
        )
    }

    /// Whether `expected_ty: From<actual_ty>` holds.
    pub fn is_from_actual_impl_for_expected(
        &self,
        items: &KnownItems,
        lookup: &ImplLookup<'_>,
    ) -> bool {
        let db = lookup.db();
        let Some(from_trait) = items.from(db) else {
            return false;
        };
        let trait_ref = TraitRef::new(
            self.expected_ty.clone(),
            from_trait.with_subst(db, std::slice::from_ref(&self.actual_ty)),
        );
        lookup.can_select(&trait_ref, 0)
    }

    /// The `Error` type of `ty: TryFrom<actual_ty>`, if it holds.
    pub fn err_ty_of_try_from_actual_impl_for_ty(
        &self,
        ty: &Ty,
        items: &KnownItems,
        lookup: &ImplLookup<'_>,
    ) -> Option<Ty> {
        let db = lookup.db();
        let from_trait = items.try_from(db)?;
        let error_type = RsTraitOrImpl::associated_types_transitively(&from_trait, db)
            .into_iter()
            .find(|it| it.name(db).as_deref() == Some("Error"))?;
        let trait_ref = TraitRef::new(
            ty.clone(),
            from_trait.with_subst(db, std::slice::from_ref(&self.actual_ty)),
        );
        lookup
            .select_projection_strict(&trait_ref, &error_type.with_subst(db, &[]), 0)
            .ok()
            .flatten()
            .map(|it| it.value)
    }

    /// The `Err` type of `ty: FromStr` if `actual_ty` coerces to `str`.
    pub fn if_actual_is_str_get_err_ty_of_from_str_impl_for_ty(
        &self,
        ty: &Ty,
        items: &KnownItems,
        lookup: &ImplLookup<'_>,
    ) -> Option<Ty> {
        let last = lookup.coercion_sequence(self.actual_ty.clone()).last();
        if !last.is_some_and(|it| matches!(it.kind(), TyKind::Str(_))) {
            return None;
        }
        let db = lookup.db();
        let from_str = items.from_str(db)?;
        let err_type = from_str.find_associated_type(db, "Err")?;
        let trait_ref = TraitRef::new(ty.clone(), from_str.with_subst(db, &[]));
        lookup
            .select_projection_strict(&trait_ref, &err_type.with_subst(db, &[]), 0)
            .ok()
            .flatten()
            .map(|it| it.value)
    }

    /// Whether `actual_ty` (or a type it dereferences to) is `ToOwned<Owned = expected_ty>`.
    pub fn is_to_owned_impl_with_expected_for_actual(
        &self,
        items: &KnownItems,
        lookup: &ImplLookup<'_>,
    ) -> bool {
        let db = lookup.db();
        let Some(to_owned_trait) = items.to_owned(db) else {
            return false;
        };
        let Some(owned) = to_owned_trait.find_associated_type(db, "Owned") else {
            return false;
        };
        let trait_ref = TraitRef::new(self.actual_ty.clone(), BoundElement::new(to_owned_trait));
        let result = lookup
            .select_projection_strict_with_deref(&trait_ref, &owned.with_subst(db, &[]), 0)
            .ok()
            .flatten()
            .map(|it| it.value);
        self.expected_ty.is_equivalent_to(result.as_ref())
    }

    pub fn is_to_string_impl_for_actual(
        &self,
        items: &KnownItems,
        lookup: &ImplLookup<'_>,
    ) -> bool {
        let Some(to_string_trait) = items.to_string(lookup.db()) else {
            return false;
        };
        let trait_ref = TraitRef::new(self.actual_ty.clone(), BoundElement::new(to_string_trait));
        lookup.can_select_with_deref(&trait_ref, 0)
    }

    /// Whether `actual_ty` (or a type it dereferences to) implements `trait_<ty.referenced>`.
    pub fn is_trait_with_ty_subst_impl_for_actual(
        &self,
        lookup: &ImplLookup<'_>,
        trait_: Option<&PsiNode<RsTraitItem>>,
        ty: &TyReference,
    ) -> bool {
        trait_.is_some_and(|trait_| {
            let db = lookup.db();
            let trait_ref = TraitRef::new(
                self.actual_ty.clone(),
                trait_.with_subst(db, std::slice::from_ref(&ty.referenced)),
            );
            lookup.can_select_with_deref(&trait_ref, 0)
        })
    }

    /// Tries to find a "path" from `actual_ty` to `expected_ty` through dereferences and
    /// references, returned as the number of dereferences and the mutabilities of the
    /// references to apply after them.
    ///
    /// The coercion sequence of `actual_ty` is matched against the types that lead to
    /// `expected_ty` by adding references: for `expected_ty = &mut &i32` these are
    /// `&mut &i32`, `&i32` and `i32`, reached with the references `[mutable, immutable]` cut
    /// at index 0, 1 and 2 respectively. The first type of the coercion sequence that is
    /// among them gives the path, which is rejected if a final mutable reference contradicts
    /// the mutability of `element`.
    pub fn deref_ref_path_from_actual_to_expected(
        &self,
        db: &RoverDb,
        lookup: &ImplLookup<'_>,
        element: &impl RsElement,
    ) -> Option<(usize, Vec<Mutability>)> {
        let mut expected_ref_seq = Vec::new();
        let mut ty_to_expected_ref_seq = FxHashMap::default();
        ty_to_expected_ref_seq.insert(self.expected_ty.clone(), 0);
        let mut ty = self.expected_ty.clone();
        while let TyKind::Reference(reference) = ty.kind() {
            expected_ref_seq.push(reference.mutability);
            let referenced = reference.referenced.clone();
            ty = referenced;
            ty_to_expected_ref_seq.insert(ty.clone(), expected_ref_seq.len());
        }

        let actual_coercion_seq: Vec<Ty> =
            lookup.coercion_sequence(self.actual_ty.clone()).collect();
        let (derefs, ref_seq_end) = actual_coercion_seq
            .iter()
            .enumerate()
            .find_map(|(index, ty)| ty_to_expected_ref_seq.get(ty).map(|&end| (index, end)))?;
        let refs = expected_ref_seq[..ref_seq_end].to_vec();

        let is_suitable_mutability = refs.last().is_none_or(|it| !it.is_mut())
            || element.psi().cast::<RsExpr>().is_some_and(|expr| {
                expr.is_mutable(db)
                    && actual_coercion_seq[..=derefs]
                        .iter()
                        .all(|it| match it.kind() {
                            TyKind::Reference(reference) => reference.mutability.is_mut(),
                            _ => true,
                        })
            });
        is_suitable_mutability.then_some((derefs, refs))
    }
}

impl TypeFoldable for TypeError {
    /// The rendering captured for inference variables is dropped once folding has resolved
    /// them all, so that the resolved types are rendered instead.
    fn super_fold_with<F: TypeFolder>(&self, folder: &mut F) -> TypeError {
        let expected_ty = self.expected_ty.fold_with(folder);
        let actual_ty = self.actual_ty.fold_with(folder);
        let description = if expected_ty.has_ty_infer() || actual_ty.has_ty_infer() {
            self.description.clone()
        } else {
            None
        };
        TypeError {
            expected_ty,
            actual_ty,
            description,
        }
    }
}

impl TypeVisitable for TypeError {
    fn super_visit_with<V: TypeVisitor>(&self, visitor: &mut V) -> bool {
        self.expected_ty.visit_with(visitor) || self.actual_ty.visit_with(visitor)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InvalidStartAttrError {
    ReturnMismatch,
    InvalidOwner,
    /// `num` is the index of the invalid parameter, or `-1` for a wrong parameter count.
    InvalidParam {
        num: i32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FunctionType {
    VariadicFunction,
    Function,
    Closure,
}

impl FunctionType {
    pub fn variadic(self) -> bool {
        matches!(self, FunctionType::VariadicFunction)
    }

    pub fn error_code(self) -> RsErrorCode {
        match self {
            FunctionType::VariadicFunction => RsErrorCode::E0060,
            FunctionType::Function => RsErrorCode::E0061,
            FunctionType::Closure => RsErrorCode::E0057,
        }
    }
}

pub use crate::psi::ext::RsConstContextKind;

/// An associated type binding missing from a trait reference, e.g. `Item` in `dyn Iterator`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MissingAssocTypeBinding {
    pub name: SmolStr,
    pub trait_: SmolStr,
}

/// The diagnostics. Each variant holds the data of the IntelliJ-Rust `RsDiagnostic` subclass
/// of the same name, except for the reported (start and end) elements, which live in
/// [`RsDiagnostic`]. Elements of a more specific type than `PsiElement` are kept as typed
/// handles under their original parameter names.
#[derive(Debug, Clone)]
pub enum RsDiagnosticKind {
    TypeError(TypeError),
    DerefError {
        ty: Ty,
    },
    AccessError {
        error_code: RsErrorCode,
        item_type: SmolStr,
        fix: Option<FixDescriptor>,
    },
    StructFieldAccessError {
        field_name: SmolStr,
        struct_name: SmolStr,
        fix: Option<FixDescriptor>,
    },
    UnsafeError {
        element: PsiNode<RsExpr>,
        message: String,
    },
    TypePlaceholderForbiddenError,
    ImplDropForNonAdtError,
    SelfInStaticMethodError {
        function: PsiNode<RsFunction>,
    },
    UnnecessaryVisibilityQualifierError {
        element: PsiNode<RsVis>,
    },
    UnsafeNegativeImplementationError,
    UnsafeTraitImplError {
        trait_name: SmolStr,
    },
    TraitMissingUnsafeImplError {
        trait_name: SmolStr,
    },
    /// `attr` is an `RsAttr` (inner or outer attribute).
    IncorrectlyPlacedInlineAttr {
        attr: PsiNode<RsNode>,
    },
    TraitMissingUnsafeImplAttributeError {
        attr_requiring_unsafe_impl: SmolStr,
    },
    /// `member` is an `RsAbstractable`.
    UnknownMemberInTraitError {
        member: PsiNode<RsNode>,
        trait_name: SmolStr,
    },
    /// `member` is an `RsAbstractable`.
    MismatchMemberInTraitImplError {
        member: PsiNode<RsNode>,
        trait_name: SmolStr,
    },
    ImplBothCopyAndDropError,
    DeclMissingFromTraitError {
        fn_: PsiNode<RsFunction>,
        super_fn: PsiNode<RsFunction>,
        self_parameter: PsiNode<RsSelfParameter>,
    },
    DeclMissingFromImplError {
        fn_: PsiNode<RsFunction>,
        super_fn: PsiNode<RsFunction>,
        self_parameter: PsiNode<RsSelfParameter>,
    },
    ExplicitCallToDrop,
    TraitParamCountMismatchError {
        fn_: PsiNode<RsFunction>,
        trait_name: SmolStr,
        params_count: usize,
        super_params_count: usize,
    },
    CastAsBoolError {
        cast_expr: PsiNode<RsCastExpr>,
    },
    ConstItemReferToStaticError {
        element: AnyRsElement,
        const_context: RsConstContextKind,
    },
    IncorrectFunctionArgumentCountError {
        expected_count: usize,
        real_count: usize,
        function_type: FunctionType,
        fixes: Vec<QuickFixWithRange>,
    },
    ReturnMustHaveValueError,
    DuplicateEnumDiscriminant {
        variant: PsiNode<RsEnumVariant>,
        id: i64,
    },
    /// `attr` is an `RsAttr` (inner or outer attribute).
    ReprForEmptyEnumError {
        attr: PsiNode<RsNode>,
    },
    DuplicateFieldError {
        field_name: SmolStr,
    },
    InvalidStartAttrError(InvalidStartAttrError),
    ReservedLifetimeNameError {
        lifetime_name: SmolStr,
    },
    LoopOnlyKeywordUsedInClosureError,
    LoopOnlyKeywordUsedOutsideOfLoopError,
    DuplicateBindingError {
        field_name: SmolStr,
    },
    RepeatedIdentifierInPattern {
        repeated_identifier: PsiNode<RsPatBinding>,
        name: SmolStr,
    },
    DuplicateGenericParameterError {
        generic_param_name: SmolStr,
    },
    NotTraitError {
        found: AnyRsItemElement,
    },
    DuplicateAssociatedItemError {
        field_name: SmolStr,
    },
    DuplicateDefinitionError {
        item_type: SmolStr,
        item_name: SmolStr,
        scope_type: SmolStr,
        error_code: RsErrorCode,
    },
    ImplSizedError,
    ImplUnsizeError,
    ConstTraitFnError,
    /// `element` is an `RsMandatoryReferenceElement`.
    UndeclaredLabelError {
        element: PsiNode<RsNode>,
    },
    /// `element` is an `RsMandatoryReferenceElement`.
    UnreachableLabelError {
        element: PsiNode<RsNode>,
    },
    UndeclaredLifetimeError {
        lifetime: PsiNode<RsLifetime>,
    },
    TraitItemsMissingImplError {
        missing: String,
        impl_: PsiNode<RsImplItem>,
    },
    CrateNotFoundError {
        crate_name: SmolStr,
    },
    TraitIsNotImplemented {
        element: AnyRsElement,
        description: String,
        fixes: Vec<FixDescriptor>,
    },
    SizedTraitIsNotImplemented {
        element: PsiNode<RsTypeReference>,
        ty: Ty,
    },
    SuperTraitIsNotImplemented {
        element: PsiNode<RsTraitRef>,
        type_: Ty,
        missing_trait: SmolStr,
        fix: Option<QuickFixWithRange>,
    },
    ExperimentalFeature {
        message: String,
        fixes: Vec<FixDescriptor>,
    },
    RemovedFeature {
        message: String,
        fixes: Vec<FixDescriptor>,
    },
    UndeclaredTypeOrModule,
    MissingLifetimeSpecifier,
    WrongNumberOfLifetimeArguments {
        expected_lifetimes: usize,
        actual_lifetimes: usize,
    },
    WrongNumberOfGenericArguments {
        error_text: String,
        fixes: Vec<FixDescriptor>,
    },
    WrongOrderOfGenericArguments {
        error_text: String,
        fixes: Vec<FixDescriptor>,
    },
    WrongNumberOfGenericParameters {
        error_text: String,
    },
    ImplForNonAdtError,
    InclusiveRangeWithNoEndError,
    InvalidReprAlign {
        message: String,
        fixes: Vec<FixDescriptor>,
    },
    CannotAssignToImmutable {
        message: String,
        fix: Option<FixDescriptor>,
    },
    CannotReassignToImmutable {
        fix: Option<FixDescriptor>,
    },
    IncorrectVisibilityRestriction {
        vis_restriction: PsiNode<RsVisRestriction>,
    },
    RustHasNoIncDecOperator {
        element: AnyRsElement,
    },
    VisibilityRestrictionMustBeAncestorModule,
    ModuleNotFound {
        mod_decl: PsiNode<RsModDeclItem>,
    },
    NonExhaustiveMatch {
        match_expr: PsiNode<RsMatchExpr>,
        patterns: Vec<Pattern>,
    },
    ExpectedFunction {
        call_expr: PsiNode<RsCallExpr>,
    },
    IncorrectlyDeclaredAlignRepresentationHint {
        message: String,
        fixes: Vec<FixDescriptor>,
    },
    UnlabeledControlFlowExpr,
    ReprIntRequired,
    NonStructuralMatchTypeAsConstGenericParameter {
        type_name: SmolStr,
    },
    ImplTraitNotAllowedHere {
        trait_type: PsiNode<RsTraitType>,
        fixes: Vec<FixDescriptor>,
    },
    ImplTraitNotAllowedInPathParams {
        trait_type: PsiNode<RsTraitType>,
    },
    NestedImplTraitNotAllowed {
        trait_type: PsiNode<RsTraitType>,
    },
    /// `declaration` is an `RsFieldsOwner`.
    MissingFieldsInTuplePattern {
        pat: PsiNode<RsPat>,
        declaration: PsiNode<RsNode>,
        expected_amount: usize,
        actual_amount: usize,
    },
    /// `declaration` is an `RsFieldsOwner` and `missing_fields` are `RsFieldDecl`s.
    MissingFieldsInStructPattern {
        pat: PsiNode<RsPat>,
        declaration: PsiNode<RsNode>,
        missing_fields: Vec<PsiNode<RsNode>>,
    },
    ExtraFieldInStructPattern {
        extra_field: PsiNode<RsPatField>,
        kind_name: SmolStr,
    },
    RepeatedFieldInStructPattern {
        repeated_field: PsiNode<RsPatField>,
        name: SmolStr,
    },
    ExtraFieldInTupleStructPattern {
        pat_tuple_struct: PsiNode<RsPatTupleStruct>,
        extra_fields_amount: usize,
        expected_amount: usize,
    },
    MissingFieldsInUnionPattern {
        pat: PsiNode<RsPat>,
    },
    TooManyFieldsInUnionPattern {
        pat: PsiNode<RsPat>,
    },
    MainFunctionNotFound {
        file: PsiNode<RsFileNode>,
        crate_name: SmolStr,
    },
    AsyncMainFunction {
        entry_point_name: SmolStr,
        fixes: Vec<FixDescriptor>,
    },
    NonConstantValueInConstantError,
    LiteralOutOfRange {
        value: String,
        ty: String,
        fix: Option<FixDescriptor>,
    },
    NonConstantCallInConstantError,
    /// `element` is an `RsAttr` (inner or outer attribute).
    DeriveAttrUnsupportedItem {
        element: PsiNode<RsNode>,
    },
    NoAttrParentheses {
        element: PsiNode<RsMetaItem>,
        attr_name: SmolStr,
    },
    ReprAttrUnsupportedItem {
        error_text: String,
    },
    UnrecognizedReprAttribute {
        repr_name: SmolStr,
    },
    InvalidReexport {
        name: SmolStr,
        exported_item: AnyRsItemElement,
    },
    DefaultsConstGenericNotAllowed {
        expr: PsiNode<RsExpr>,
    },
    InherentImplDifferentCrateError,
    TraitImplOrphanRulesError,
    CfgNotPatternIsMalformed {
        fixes: Vec<FixDescriptor>,
    },
    UnknownCfgPredicate {
        name: SmolStr,
        fixes: Vec<FixDescriptor>,
    },
    InvalidAbi {
        element: PsiNode<RsLitExpr>,
        abi_name: SmolStr,
    },
    FeatureAttributeInNonNightlyChannel {
        channel_name: SmolStr,
        quick_fix: Option<FixDescriptor>,
    },
    FeatureAttributeHasBeenRemoved {
        feature_name: SmolStr,
        quick_fix: Option<FixDescriptor>,
    },
    InvalidConstGenericArgument {
        expr: PsiNode<RsExpr>,
    },
    IllegalLifetimeName,
    InvalidLabelName {
        label_name: SmolStr,
    },
    SelfImportNotInUseGroup,
    DuplicateSelfInUseGroup,
    SelfImportInUseGroupWithEmptyPrefix,
    AwaitOutsideAsyncContext {
        fix: Option<FixDescriptor>,
    },
    CannotCaptureDynamicEnvironment {
        fix: Option<FixDescriptor>,
    },
    RecursiveAsyncFunction {
        fix: Option<FixDescriptor>,
    },
    UnknownAssocTypeBinding {
        element: PsiNode<RsAssocTypeBinding>,
        name: SmolStr,
        trait_: SmolStr,
    },
    MissingAssocTypeBindings {
        element: AnyRsElement,
        missing_types: Vec<MissingAssocTypeBinding>,
    },
    ConstOrTypeParamsInExternError {
        kinds: SmolStr,
    },
    PatternArgumentInForeignFunctionError,
    PatternArgumentInFunctionWithoutBodyError,
    PatternArgumentInFunctionPointerTypeError,
    UnsafeInherentImplError {
        fixes: Vec<FixDescriptor>,
    },
    MainWithGenericsError {
        fixes: Vec<FixDescriptor>,
    },
    MultipleRelaxedBoundsError,
    BreakExprInNonLoopError {
        kind: SmolStr,
    },
    /// `element` is an `RsLabelReferenceOwner`.
    BreakContinueInWhileConditionWithoutLoopError {
        element: PsiNode<RsNode>,
        kind: SmolStr,
        fixes: Vec<FixDescriptor>,
    },
    ContinueLabelTargetBlock {
        element: PsiNode<RsContExpr>,
        fixes: Vec<FixDescriptor>,
    },
    AtLeastOneTraitForObjectTypeError,
    ImplCopyForWrongTypeError,
    LiteralValueInsideDeriveError {
        fixes: Vec<FixDescriptor>,
    },
    CannotImplForDynAutoTraitError,
    UnionExprWithWrongFieldCount {
        fixes: Vec<FixDescriptor>,
    },
    TooManyLifetimeBoundsOnTraitObjectError {
        fixes: Vec<FixDescriptor>,
    },
    ReservedIdentifierIsUsed {
        fixes: Vec<FixDescriptor>,
    },
    NestedQuantificationOfLifetimeBoundsError {
        element: PsiNode<RsPolybound>,
        fixes: Vec<FixDescriptor>,
    },
    ManualImplementationOfFnTraitError {
        fn_type: SmolStr,
    },
    OnlyAutoTraitsInTraitObjectError,
    WrongMetaDelimiters {
        fix: FixDescriptor,
    },
    MalformedAttributeInput {
        name: SmolStr,
        suggestions: String,
    },
    AttributeSuffixedLiteral {
        fix: FixDescriptor,
    },
    UnusedAttribute {
        fix: FixDescriptor,
        is_future_warning: bool,
    },
    MultipleAttributes {
        name: SmolStr,
        fix: FixDescriptor,
    },
    /// An unsafe attribute like `#[no_mangle]` not wrapped in `unsafe(...)` in Edition 2024.
    UnsafeAttributeWithoutUnsafe {
        fix: FixDescriptor,
    },
    /// A safe builtin attribute wrapped in `unsafe(...)`, like `#[unsafe(inline)]`.
    NotAnUnsafeAttribute {
        name: SmolStr,
        fix: FixDescriptor,
    },
    VariadicParametersUsedOnNonCABIError,
    MultipleItemsInDeprecatedAttr {
        item_name: SmolStr,
    },
    UnknownItemInDeprecatedAttr {
        item_name: SmolStr,
    },
    IncorrectItemInDeprecatedAttr,
    UseOfMovedValueError {
        fix: Option<FixDescriptor>,
    },
    UseOfUninitializedVariableError {
        fix: Option<FixDescriptor>,
    },
    MoveOutWhileBorrowedError,
    TraitObjectWithNoDyn {
        fix: FixDescriptor,
    },
}

/// The presentation of a diagnostic, computed by [`RsDiagnostic::prepare`].
#[derive(Debug, Clone)]
pub struct PreparedAnnotation {
    pub severity: Severity,
    pub error_code: Option<RsErrorCode>,
    pub header: String,
    pub description: String,
    pub fixes: Vec<QuickFixWithRange>,
    pub text_attributes: Option<RsColor>,
}

impl PreparedAnnotation {
    pub fn new(
        severity: Severity,
        error_code: Option<RsErrorCode>,
        header: String,
        description: String,
        fixes: Vec<QuickFixWithRange>,
        text_attributes: Option<RsColor>,
    ) -> PreparedAnnotation {
        PreparedAnnotation {
            severity,
            error_code,
            header,
            description,
            fixes,
            text_attributes,
        }
    }

    /// The plain text message: the header followed by the error code.
    pub fn message(&self) -> String {
        simple_header(self.error_code, &self.header)
    }

    /// The HTML tooltip: the header with a link to the error code explanation, followed by
    /// the description.
    pub fn full_description(&self) -> String {
        format!(
            "<html>{}<br>{}</html>",
            html_header(self.error_code, &escape_string(&self.header)),
            escape_string(&self.description)
        )
    }
}

/// A quick fix that is only available in `availability_range`, if given.
#[derive(Debug, Clone)]
pub struct QuickFixWithRange {
    pub fix: FixDescriptor,
    pub availability_range: Option<TextRange>,
}

/// A description of a quick fix attached to a diagnostic. The IDE layer instantiates the
/// concrete fix when it converts the diagnostic.
#[derive(Debug, Clone)]
pub enum FixDescriptor {
    /// `AddFeatureAttributeFix`: adds `#![feature(<feature_name>)]` to the crate root.
    AddFeatureAttribute {
        feature_name: SmolStr,
        element: NodeKey,
    },
    /// `RemoveStructLiteralFieldFix`.
    RemoveStructLiteralField {
        field: PsiNode<RsStructLiteralField>,
        removing_field_name: String,
    },
    /// `RemoveElementFix`.
    RemoveElement {
        element: NodeKey,
        removing_element_name: String,
    },
    /// `MakePublicFix`; `element` is an `RsVisibilityOwner`.
    MakePublic {
        element: PsiNode<RsNode>,
        element_name: Option<SmolStr>,
        within_one_crate: bool,
    },
    /// `AddMutableFix`; `binding` is an `RsNamedElement`.
    AddMutable { binding: PsiNode<RsNode> },
    /// `RsConvertBlockToLoopFix`.
    ConvertBlockToLoop { element: PsiNode<RsBlockExpr> },
    /// A fix created by the IDE layer itself, passed through the engine unchanged.
    Ide(IdeFix),
}

/// A quick fix object owned by the IDE layer; the engine never looks inside.
#[derive(Clone)]
pub struct IdeFix(pub Arc<dyn Any + Send + Sync>);

impl fmt::Debug for IdeFix {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("IdeFix")
    }
}

impl QuickFixWithRange {
    pub fn new(fix: FixDescriptor, availability_range: Option<TextRange>) -> QuickFixWithRange {
        QuickFixWithRange {
            fix,
            availability_range,
        }
    }
}

fn list_of_fixes(fixes: impl IntoIterator<Item = Option<FixDescriptor>>) -> Vec<QuickFixWithRange> {
    fixes
        .into_iter()
        .flatten()
        .map(|fix| QuickFixWithRange::new(fix, None))
        .collect()
}

fn to_quick_fix_info(fixes: &[FixDescriptor]) -> Vec<QuickFixWithRange> {
    fixes
        .iter()
        .map(|fix| QuickFixWithRange::new(fix.clone(), None))
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Severity {
    Info,
    Warn,
    Error,
    UnknownSymbol,
}

macro_rules! error_codes {
    ($($code:ident),+ $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum RsErrorCode {
            $($code,)+
        }

        impl RsErrorCode {
            pub const VALUES: &'static [RsErrorCode] = &[$(RsErrorCode::$code,)+];

            pub fn code(self) -> &'static str {
                match self {
                    $(RsErrorCode::$code => stringify!($code),)+
                }
            }
        }
    };
}

error_codes!(
    E0004, E0013, E0015, E0023, E0025, E0026, E0027, E0040, E0044, E0045, E0046, E0049, E0050,
    E0054, E0057, E0060, E0061, E0069, E0081, E0084, E0106, E0107, E0116, E0117, E0118, E0120,
    E0121, E0124, E0130, E0131, E0132, E0133, E0183, E0184, E0185, E0186, E0191, E0197, E0198,
    E0199, E0200, E0201, E0203, E0206, E0220, E0224, E0225, E0226, E0252, E0254, E0255, E0259,
    E0260, E0261, E0262, E0267, E0268, E0277, E0308, E0316, E0322, E0323, E0324, E0325, E0328,
    E0364, E0365, E0379, E0381, E0382, E0384, E0403, E0404, E0407, E0415, E0416, E0424, E0426,
    E0428, E0429, E0430, E0431, E0433, E0434, E0435, E0437, E0438, E0449, E0451, E0463, E0505,
    E0517, E0518, E0536, E0537, E0538, E0541, E0551, E0552, E0554, E0557, E0561, E0562, E0569,
    E0571, E0583, E0586, E0589, E0590, E0594, E0601, E0603, E0614, E0616, E0618, E0624, E0642,
    E0658, E0666, E0667, E0693, E0695, E0696, E0703, E0704, E0708, E0728, E0732, E0733, E0741,
    E0742, E0747, E0752, E0767, E0774, E0777, E0782, E0784, E0785,
);

impl RsErrorCode {
    pub fn info_url(self) -> String {
        format!("https://doc.rust-lang.org/error-index.html#{}", self.code())
    }
}

impl fmt::Display for RsErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

fn simple_header(error: Option<RsErrorCode>, description: &str) -> String {
    match error {
        Some(error) => RsBundle::message("inspection.message.", &[&description, &error.code()]),
        None => description.to_owned(),
    }
}

fn html_header(error: Option<RsErrorCode>, description: &str) -> String {
    match error {
        Some(error) => format!(
            "{description} [<a href='{}'>{}</a>]",
            error.info_url(),
            error.code()
        ),
        None => description.to_owned(),
    }
}

/// The kind of scope `DuplicateDefinitionError` reports a name to be defined in.
fn format_scope(scope: &impl PsiElement) -> &'static str {
    match scope.kind() {
        SyntaxKind::BLOCK => "block",
        SyntaxKind::FOREIGN_MOD_ITEM => "module",
        SyntaxKind::TRAIT_ITEM => "trait",
        SyntaxKind::ENUM_BODY => "enum",
        _ if AnyRsMod::can_cast(scope.raw_kind()) => "module",
        _ => "scope",
    }
}

/// The error code of `UnknownMemberInTraitError`; `member` is an `RsAbstractable`.
fn unknown_member_in_trait_error_code(member: &PsiNode<RsNode>) -> RsErrorCode {
    match member.kind() {
        SyntaxKind::TYPE_ALIAS => RsErrorCode::E0437,
        SyntaxKind::CONSTANT => RsErrorCode::E0438,
        _ => RsErrorCode::E0407,
    }
}

/// The error code of `MismatchMemberInTraitImplError`; `member` is an `RsAbstractable`.
fn mismatch_member_in_trait_impl_error_code(member: &PsiNode<RsNode>) -> RsErrorCode {
    match member.kind() {
        SyntaxKind::TYPE_ALIAS => RsErrorCode::E0325,
        SyntaxKind::CONSTANT => RsErrorCode::E0323,
        _ => RsErrorCode::E0324,
    }
}

/// The name of the increment or decrement operator `element` belongs to, for
/// `RustHasNoIncDecOperator`.
fn inc_dec_operator_name(db: &RoverDb, element: &AnyRsElement) -> &'static str {
    match element.parent(db).map(|it| it.kind()) {
        Some(SyntaxKind::PREFIX_INC_EXPR) => "prefix increment",
        Some(SyntaxKind::POSTFIX_INC_EXPR) => "postfix increment",
        Some(SyntaxKind::POSTFIX_DEC_EXPR) => "postfix decrement",
        kind => {
            tracing::error!("invalid operator: {kind:?}");
            ""
        }
    }
}

/// The `TypeError` description: the expected and the found type, rendered with qualified
/// names where their short names would be ambiguous.
fn expected_found(
    db: &RoverDb,
    element: &impl PsiElement,
    expected_ty: &Ty,
    actual_ty: &Ty,
) -> String {
    let use_qualified_name =
        get_conflicting_names(db, element, &[expected_ty.clone(), actual_ty.clone()]);
    expected_found_with(db, expected_ty, actual_ty, &use_qualified_name)
}

fn expected_found_with(
    db: &RoverDb,
    expected_ty: &Ty,
    actual_ty: &Ty,
    use_qualified_name: &IndexSet<AnyRsQualifiedNamedElement, FxBuildHasher>,
) -> String {
    message!(
        "expected.0.found.1",
        rendered(db, expected_ty, use_qualified_name),
        rendered(db, actual_ty, use_qualified_name)
    )
}

/// The declaration of `self_parameter` without its type: `self`, `&self`, `mut self` or
/// `&mut self`.
fn canonical_decl(db: &RoverDb, self_parameter: &PsiNode<RsSelfParameter>) -> String {
    let mut decl = String::new();
    if self_parameter.is_ref(db) {
        decl.push('&');
    }
    if self_parameter.mutability(db).is_mut() {
        decl.push_str("mut ");
    }
    decl.push_str("self");
    decl
}

fn rendered(
    db: &RoverDb,
    ty: &Ty,
    use_qualified_name: &IndexSet<AnyRsQualifiedNamedElement, FxBuildHasher>,
) -> String {
    let use_qualified_name: FxHashSet<AnyRsQualifiedNamedElement> =
        use_qualified_name.iter().cloned().collect();
    ty.render(
        db,
        None,
        usize::MAX,
        "<unknown>",
        "<anonymous>",
        "'<unknown>",
        "<unknown>",
        "{integer}",
        "{float}",
        &use_qualified_name,
        true,
        false,
        true,
        true,
    )
}

/// The items referenced by `tys` that have to be rendered with qualified names in the context
/// of `element`.
fn get_conflicting_names(
    db: &RoverDb,
    element: &impl PsiElement,
    tys: &[Ty],
) -> IndexSet<AnyRsQualifiedNamedElement, FxBuildHasher> {
    match element.ancestor_or_self::<AnyRsElement>(db) {
        Some(context) => {
            RsImportHelper::get_type_references_info_from_tys(db, &context, tys, true, true)
                .to_qualify
        }
        None => IndexSet::default(),
    }
}

/// [`get_conflicting_names`] for the element of `key`.
fn conflicting_names_at(
    db: &RoverDb,
    key: NodeKey,
    tys: &[Ty],
) -> IndexSet<AnyRsQualifiedNamedElement, FxBuildHasher> {
    key_node(db, key)
        .map(|node| get_conflicting_names(db, &node, tys))
        .unwrap_or_default()
}

fn error_annotation(error_code: Option<RsErrorCode>, header: String) -> PreparedAnnotation {
    PreparedAnnotation::new(
        Severity::Error,
        error_code,
        header,
        String::new(),
        Vec::new(),
        None,
    )
}

fn with_fixes(annotation: PreparedAnnotation, fixes: Vec<QuickFixWithRange>) -> PreparedAnnotation {
    PreparedAnnotation {
        fixes,
        ..annotation
    }
}

/// IntelliJ's `StringUtil.pluralize(word, count)`.
fn pluralize(word: &str, count: usize) -> String {
    if count == 1 {
        word.to_owned()
    } else {
        word.pluralize()
    }
}

/// IntelliJ's `XmlStringUtil.escapeString`.
fn escape_string(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '"' => escaped.push_str("&quot;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '&' => escaped.push_str("&amp;"),
            '\u{a0}' => escaped.push_str("&nbsp;"),
            _ => escaped.push(ch),
        }
    }
    escaped
}

/// The name of a named element (the position of a tuple field), or an empty string.
fn name_or_empty(db: &RoverDb, element: &impl PsiElement) -> SmolStr {
    let psi = element.psi();
    let name = match psi.cast::<RsTupleFieldDecl>() {
        Some(field) => RsTupleFieldDeclExt::name(&field, db),
        None => AnyRsNamedElement::from_psi_node(psi).and_then(|it| it.name(db)),
    };
    name.unwrap_or_default()
}

fn token_key(token: &SyntaxToken) -> NodeKey {
    NodeKey::new(
        token.tree_id(),
        SyntaxNodePtr {
            raw_kind: token.kind(),
            range: token.text_range(),
        },
    )
}

/// The node or token `key` identifies in the current version of its file.
fn resolve_key(db: &RoverDb, key: NodeKey) -> Option<SyntaxElement> {
    let root = db.rust_syntax(key.tree_id.file_id()?)?;
    if root.tree_id() != key.tree_id || !root.text_range().contains_range(key.ptr.range) {
        return None;
    }
    let mut element = root.covering_element(key.ptr.range);
    loop {
        if element.kind() == key.ptr.raw_kind && element.text_range() == key.ptr.range {
            return Some(element);
        }
        element = SyntaxElement::Node(element.parent()?);
    }
}

fn key_text(db: &RoverDb, key: NodeKey) -> String {
    resolve_key(db, key).map(|it| it.text()).unwrap_or_default()
}

/// The node `key` identifies, or the parent of the token it identifies.
fn key_node(db: &RoverDb, key: NodeKey) -> Option<PsiNode<RsNode>> {
    let node = match resolve_key(db, key)? {
        SyntaxElement::Node(node) => node,
        SyntaxElement::Token(token) => token.parent()?,
    };
    Some(PsiNode::new(RsNode::from(node)))
}

/// The ABIs accepted in `extern "..."`, with the compiler features required to use them.
pub static SUPPORTED_CALLING_CONVENTIONS: LazyLock<
    IndexMap<&'static str, Option<&'static CompilerFeature>>,
> = LazyLock::new(|| {
    [
        ("Rust", None),
        ("C", None),
        ("C-unwind", Some(CompilerFeature::c_unwind())),
        ("cdecl", None),
        ("cdecl-unwind", Some(CompilerFeature::c_unwind())),
        ("stdcall", None),
        ("stdcall-unwind", Some(CompilerFeature::c_unwind())),
        ("fastcall", None),
        ("fastcall-unwind", Some(CompilerFeature::c_unwind())),
        ("vectorcall", Some(CompilerFeature::abi_vectorcall())),
        ("vectorcall-unwind", Some(CompilerFeature::abi_vectorcall())),
        ("thiscall", Some(CompilerFeature::abi_thiscall())),
        ("thiscall-unwind", Some(CompilerFeature::c_unwind())),
        ("aapcs", None),
        ("aapcs-unwind", Some(CompilerFeature::c_unwind())),
        ("win64", None),
        ("win64-unwind", Some(CompilerFeature::c_unwind())),
        ("sysv64", None),
        ("sysv64-unwind", Some(CompilerFeature::c_unwind())),
        ("ptx-kernel", Some(CompilerFeature::abi_ptx())),
        (
            "msp430-interrupt",
            Some(CompilerFeature::abi_msp430_interrupt()),
        ),
        ("x86-interrupt", Some(CompilerFeature::abi_x86_interrupt())),
        ("amdgpu-kernel", Some(CompilerFeature::abi_amdgpu_kernel())),
        ("gpu-kernel", Some(CompilerFeature::abi_gpu_kernel())),
        ("efiapi", Some(CompilerFeature::abi_efiapi())),
        ("avr-interrupt", Some(CompilerFeature::abi_avr_interrupt())),
        (
            "avr-non-blocking-interrupt",
            Some(CompilerFeature::abi_avr_interrupt()),
        ),
        (
            "riscv-interrupt-m",
            Some(CompilerFeature::abi_riscv_interrupt()),
        ),
        (
            "riscv-interrupt-s",
            Some(CompilerFeature::abi_riscv_interrupt()),
        ),
        (
            "C-cmse-nonsecure-call",
            Some(CompilerFeature::abi_c_cmse_nonsecure_call()),
        ),
        (
            "cmse-nonsecure-call",
            Some(CompilerFeature::abi_cmse_nonsecure_call()),
        ),
        (
            "cmse-nonsecure-entry",
            Some(CompilerFeature::cmse_nonsecure_entry()),
        ),
        ("wasm", Some(CompilerFeature::wasm_abi())),
        ("system", None),
        ("system-unwind", Some(CompilerFeature::c_unwind())),
        ("rust-intrinsic", Some(CompilerFeature::intrinsics())),
        (
            "llvm-intrinsic",
            Some(CompilerFeature::link_llvm_intrinsics()),
        ),
        ("rust-call", Some(CompilerFeature::unboxed_closures())),
        (
            "platform-intrinsic",
            Some(CompilerFeature::platform_intrinsics()),
        ),
        ("rust-cold", Some(CompilerFeature::rust_cold_cc())),
        (
            "rust-preserve-none",
            Some(CompilerFeature::rust_preserve_none_cc()),
        ),
        ("tail", Some(CompilerFeature::rust_tail_cc())),
        ("unadjusted", Some(CompilerFeature::abi_unadjusted())),
        ("custom", Some(CompilerFeature::abi_custom())),
        ("Swift", Some(CompilerFeature::abi_swift())),
    ]
    .into_iter()
    .collect()
});

pub trait RsDiagnosticRsElementExt: RsElement {
    /// Whether unstable features can be used at the element: always in the standard library,
    /// elsewhere only with a nightly toolchain of `version`.
    fn are_unstable_features_available(&self, db: &RoverDb, version: &RustcVersion) -> bool;
}

impl<T: RsElement> RsDiagnosticRsElementExt for T {
    fn are_unstable_features_available(&self, db: &RoverDb, version: &RustcVersion) -> bool {
        let origin = self.containing_crate(db).origin();
        let is_stdlib_part = matches!(
            origin,
            PackageOrigin::Stdlib | PackageOrigin::StdlibDependency
        );
        version.channel == RustChannel::Nightly || is_stdlib_part
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_xml_entities() {
        assert_eq!(
            escape_string("expected `&Vec<\"a\">`\u{a0}"),
            "expected `&amp;Vec&lt;&quot;a&quot;&gt;`&nbsp;"
        );
        assert_eq!(escape_string("plain"), "plain");
    }

    #[test]
    fn pluralizes_by_count() {
        assert_eq!(pluralize("parameter", 1), "parameter");
        assert_eq!(pluralize("parameter", 0), "parameters");
        assert_eq!(pluralize("field", 2), "fields");
    }

    #[test]
    fn renders_headers() {
        let annotation = PreparedAnnotation::new(
            Severity::Error,
            Some(RsErrorCode::E0308),
            "mismatched <types>".to_owned(),
            "expected `i32`".to_owned(),
            Vec::new(),
            None,
        );
        assert_eq!(annotation.message(), "mismatched <types> [E0308]");
        assert_eq!(
            annotation.full_description(),
            "<html>mismatched &lt;types&gt; \
             [<a href='https://doc.rust-lang.org/error-index.html#E0308'>E0308</a>]\
             <br>expected `i32`</html>"
        );
    }
}
