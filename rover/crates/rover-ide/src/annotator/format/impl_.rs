//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/format/impl.kt

use std::mem;
use std::sync::{Arc, LazyLock};

use rover_base::bundle::RsBundle;
use rover_base::colors::RsColor;
use rover_base::stdext::utils::UtilsStrExt;
use rover_base::text::TextRange;
use rover_cargo::project::workspace::{Edition, PackageOrigin};
use rover_core::lang_core::{CompilerFeature, FeatureAvailability};
use rover_core::presentation::TypeRenderingExt;
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode};
use rover_core::psi::ext::{RsElementExt, RsGenericDeclarationExt, RsNamedElement};
use rover_core::resolve::KnownItemsRsElementExt;
use rover_core::types::infer::FoldExt;
use rover_core::types::ty::{AnyRsStructOrEnumItemElement, Ty, TyInteger, TyKind};
use rover_core::types::{ExtensionsRsElementExt, ExtensionsRsExprExt, TraitRef};
use rover_core::utils::rs_diagnostic::{FixDescriptor, IdeFix, RsDiagnostic, RsDiagnosticKind};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsExpr, RsFormatMacroArg, RsMacro, RsMacroCall};
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;

use super::format_parser::MatchGroup;
use crate::fixes::{
    DeriveDebugAndChangeFormatToDebugFix, DeriveTraitsFix, ImplementDisplayFix, SubstituteTextFix,
};
use crate::framework::action::LocalQuickFix;
use crate::framework::annotator::{AnnotationHolder, HighlightSeverity};

pub use super::format_parser::{
    ErrorAnnotation, FormatParameter, FormatParameterKind, FormatTraitType,
    ImplRsFormatMacroArgExt, ParameterLookup, ParameterMatchInfo, ParseContext, ParsedParameter,
    build_parameters, check_syntax_errors, parse_parameters,
};

/// The parameters of a format string together with the arguments of the format macro call.
#[derive(Debug, Clone)]
pub struct FormatContext {
    pub parameters: Vec<FormatParameter>,
    pub arguments: Vec<PsiNode<RsFormatMacroArg>>,
    pub macro_: PsiNode<RsMacroCall>,
    /// The parameters looked up by name, with the name.
    pub named_parameters: Vec<(FormatParameter, SmolStr)>,
    /// The parameters looked up by position, with the position.
    pub positional_parameters: Vec<(FormatParameter, usize)>,
    pub named_arguments: FxHashMap<SmolStr, PsiNode<RsFormatMacroArg>>,
}

impl FormatContext {
    pub fn new(
        db: &RoverDb,
        parameters: Vec<FormatParameter>,
        arguments: Vec<PsiNode<RsFormatMacroArg>>,
        macro_: PsiNode<RsMacroCall>,
    ) -> FormatContext {
        let named_parameters = parameters
            .iter()
            .filter_map(|it| match &it.lookup {
                ParameterLookup::Named(name) => Some((it.clone(), name.clone())),
                ParameterLookup::Positional(_) => None,
            })
            .collect();
        let positional_parameters = parameters
            .iter()
            .filter_map(|it| match &it.lookup {
                ParameterLookup::Positional(position) => Some((it.clone(), *position)),
                ParameterLookup::Named(_) => None,
            })
            .collect();
        let named_arguments = arguments
            .iter()
            .filter_map(|it| Some((it.name(db)?, it.clone())))
            .collect();
        FormatContext {
            parameters,
            arguments,
            macro_,
            named_parameters,
            positional_parameters,
            named_arguments,
        }
    }
}

static IGNORED_FORMAT_TYPES: LazyLock<[Ty; 2]> = LazyLock::new(|| [Ty::unknown(), Ty::never()]);

/// `i32` is allowed because of integers without a specific type.
static ALLOWED_SPECIFIERS_TYPES: LazyLock<[Ty; 2]> =
    LazyLock::new(|| [Ty::integer(TyInteger::USize), Ty::integer(TyInteger::I32)]);

pub fn highlight_parameters_outside(ctx: &ParseContext, holder: &mut AnnotationHolder) {
    for parameter in &ctx.parameters {
        holder
            .new_silent_annotation(HighlightSeverity::Information)
            .range(ctx.to_source_range(parameter.range(), 0))
            .text_attributes(RsColor::FormatParameter)
            .create();
    }
}

pub fn highlight_parameters_inside(ctx: &ParseContext, holder: &mut AnnotationHolder) {
    let mut highlight = |group: Option<&MatchGroup>, offset: usize, color: RsColor| {
        let Some(group) = group else { return };
        if group.range.is_empty() {
            return;
        }
        holder
            .new_silent_annotation(HighlightSeverity::Information)
            .range(ctx.to_source_range(group.range.clone(), offset))
            .text_attributes(color)
            .create();
    };

    for parameter in &ctx.parameters {
        let Some(it) = &parameter.inner_content_match else {
            continue;
        };
        let Some(inner_content) = parameter.inner_content() else {
            continue;
        };
        let offset = inner_content.range.start;

        highlight(it.id.as_ref(), offset, RsColor::FormatSpecifier);
        highlight(it.width.as_ref(), offset, RsColor::FormatSpecifier);
        highlight(it.precision.as_ref(), offset, RsColor::FormatSpecifier);
        highlight(it.type_.as_ref(), offset, RsColor::Function);
    }
}

fn check_parameter(
    parameter: &FormatParameter,
    ctx: &FormatContext,
    implicit_named_args_available: bool,
) -> Vec<ErrorAnnotation> {
    let mut errors = Vec::new();

    match &parameter.lookup {
        ParameterLookup::Named(name) => {
            if !ctx.named_arguments.contains_key(name) && !implicit_named_args_available {
                errors.push(error_annotation(
                    parameter.range(),
                    RsBundle::message("inspection.message.there.no.argument.named", &[name]),
                ));
            }
        }
        ParameterLookup::Positional(position) => {
            if *position >= ctx.arguments.len() {
                let count = match ctx.arguments.len() {
                    0 => RsBundle::message("inspection.message.no.arguments.were.given", &[]),
                    1 => RsBundle::message("inspection.message.there.argument", &[]),
                    len => RsBundle::message("inspection.message.there.are.arguments", &[&len]),
                };
                errors.push(error_annotation(
                    parameter.range(),
                    RsBundle::message(
                        "inspection.message.invalid.reference.to.positional.argument",
                        &[position, &count],
                    ),
                ));
            }
        }
    }

    if errors.is_empty()
        && let FormatParameterKind::Value {
            type_str,
            type_range,
        } = &parameter.kind
        && parameter.type_().is_none()
    {
        errors.push(error_annotation(
            *type_range,
            RsBundle::message("inspection.message.unknown.format.trait", &[type_str]),
        ));
    }

    errors
}

pub fn check_parameters(db: &RoverDb, ctx: &FormatContext) -> Vec<ErrorAnnotation> {
    let implicit_named_args_available = CompilerFeature::format_args_capture()
        .availability(db, &ctx.macro_)
        == FeatureAvailability::Available;

    ctx.parameters
        .iter()
        .flat_map(|parameter| check_parameter(parameter, ctx, implicit_named_args_available))
        .collect()
}

fn find_parameters(
    db: &RoverDb,
    argument: &PsiNode<RsFormatMacroArg>,
    position: usize,
    ctx: &FormatContext,
) -> Vec<FormatParameter> {
    let positional = ctx
        .positional_parameters
        .iter()
        .filter(|(_, it)| *it == position)
        .map(|(parameter, _)| parameter.clone());
    match argument.name(db) {
        None => positional.collect(),
        Some(name) => positional
            .chain(
                ctx.named_parameters
                    .iter()
                    .filter(|(_, it)| *it == name)
                    .map(|(parameter, _)| parameter.clone()),
            )
            .collect(),
    }
}

/// `parameter` is a [`FormatParameterKind::Value`] parameter.
fn check_parameter_trait_match(
    db: &RoverDb,
    argument: &PsiNode<RsFormatMacroArg>,
    parameter: &FormatParameter,
) -> Option<ErrorAnnotation> {
    let required_trait = parameter
        .type_()?
        .resolve_trait(db, &argument.known_items(db))?;

    let expr = argument_expr(db, argument)?;
    let ty = expr.type_(db);
    let is_ignored = ty.contains_ty_of_class(|it| {
        IGNORED_FORMAT_TYPES
            .iter()
            .any(|ignored| mem::discriminant(ignored.kind()) == mem::discriminant(it.kind()))
    });
    if is_ignored
        || expr.impl_lookup(db).can_select_with_deref(
            &TraitRef::new(ty.clone(), required_trait.with_subst(db, &[])),
            0,
        )
    {
        return None;
    }

    let fixes = create_parameter_trait_mismatch_fixes(db, parameter, &expr, argument);
    let error = RsBundle::message(
        "inspection.message.doesn.t.implement.required.by",
        &[
            &render(db, &ty),
            &required_trait.name(db).unwrap_or_default(),
            &parameter.match_info.text,
        ],
    );
    let diagnostic = AnyRsElement::from_psi_node(argument.psi()).map(|element| {
        RsDiagnostic::new(
            argument.node_key(),
            RsDiagnosticKind::TraitIsNotImplemented {
                element,
                description: error.clone(),
                fixes: fixes
                    .into_iter()
                    .map(|fix| FixDescriptor::Ide(IdeFix(Arc::new(fix))))
                    .collect(),
            },
        )
    });
    Some(ErrorAnnotation {
        range: argument.text_range(),
        error,
        is_trait_error: true,
        diagnostic,
    })
}

/// `parameter` is a [`FormatParameterKind::Value`] parameter.
fn create_parameter_trait_mismatch_fixes(
    db: &RoverDb,
    parameter: &FormatParameter,
    expr: &PsiNode<RsExpr>,
    argument: &PsiNode<RsFormatMacroArg>,
) -> Vec<Box<dyn LocalQuickFix>> {
    match parameter.type_() {
        Some(FormatTraitType::Display) => {
            let Some(debug_trait) = expr.known_items(db).debug(db) else {
                return Vec::new();
            };
            let ref_ = TraitRef::new(expr.type_(db), debug_trait.with_subst(db, &[]));
            if !expr.impl_lookup(db).can_select_with_deref(&ref_, 0) {
                return create_parameter_trait_mismatch_fixes_for_display_with_no_traits(
                    db, expr, parameter,
                );
            }
            let Some(file) = argument.containing_file(db) else {
                return Vec::new();
            };
            SubstituteTextFix::replace(
                db,
                RsBundle::message("intention.name.change.format.parameter.to", &[]),
                &file,
                parameter.range(),
                "{:?}".to_owned(),
            )
            .into_iter()
            .map(|fix| Box::new(fix) as Box<dyn LocalQuickFix>)
            .collect()
        }
        Some(FormatTraitType::Debug) => {
            let Some(item) = expr.type_(db).base_type() else {
                return Vec::new();
            };
            if item.containing_crate(db).origin() != PackageOrigin::Workspace {
                return Vec::new();
            }
            vec![Box::new(DeriveTraitsFix::new(db, item, "Debug".to_owned()))]
        }
        _ => Vec::new(),
    }
}

pub trait ImplTyExt {
    /// The struct or enum of the type, looking through references, arrays and slices.
    fn base_type(&self) -> Option<AnyRsStructOrEnumItemElement>;
}

impl ImplTyExt for Ty {
    fn base_type(&self) -> Option<AnyRsStructOrEnumItemElement> {
        match self.kind() {
            TyKind::Adt(adt) => Some(adt.item.clone()),
            TyKind::Reference(reference) => reference.referenced.base_type(),
            TyKind::Array(array) => array.base.base_type(),
            TyKind::Slice(slice) => slice.element_type.base_type(),
            _ => None,
        }
    }
}

/// `parameter` is a [`FormatParameterKind::Value`] parameter.
fn create_parameter_trait_mismatch_fixes_for_display_with_no_traits(
    db: &RoverDb,
    expr: &PsiNode<RsExpr>,
    parameter: &FormatParameter,
) -> Vec<Box<dyn LocalQuickFix>> {
    let Some(adt) = expr.type_(db).base_type() else {
        return Vec::new();
    };
    if adt.containing_crate(db).origin() != PackageOrigin::Workspace {
        return Vec::new();
    }
    vec![
        Box::new(DeriveDebugAndChangeFormatToDebugFix::new(
            db,
            expr.clone(),
            parameter,
        )),
        Box::new(ImplementDisplayFix::new(db, adt)),
    ]
}

/// `parameter` is a [`FormatParameterKind::Specifier`] parameter.
fn check_specifier_type(
    db: &RoverDb,
    argument: &PsiNode<RsFormatMacroArg>,
    parameter: &FormatParameter,
) -> Option<ErrorAnnotation> {
    let FormatParameterKind::Specifier { specifier } = &parameter.kind else {
        return None;
    };
    let expr = argument_expr(db, argument)?;
    let ty = expr.type_(db).strip_references();
    if ALLOWED_SPECIFIERS_TYPES.contains(&ty) {
        return None;
    }
    Some(error_annotation(
        argument.text_range(),
        RsBundle::message(
            "inspection.message.specifier.must.be.type.usize",
            &[&specifier.capitalized()],
        ),
    ))
}

fn check_argument(
    db: &RoverDb,
    argument: &PsiNode<RsFormatMacroArg>,
    ctx: &FormatContext,
) -> Vec<ErrorAnnotation> {
    let Some(position) = ctx.arguments.iter().position(|it| it == argument) else {
        return Vec::new();
    };
    let mut errors = Vec::new();
    let name = argument.name(db);
    let has_positional_parameter = ctx
        .positional_parameters
        .iter()
        .any(|(_, it)| *it == position);

    match &name {
        None => {
            let first_named = ctx.arguments.iter().position(|it| has_eq(db, it));
            if first_named.is_some_and(|first_named| first_named < position) {
                errors.push(error_annotation(
                    argument.text_range(),
                    RsBundle::message(
                        "inspection.message.positional.arguments.cannot.follow.named.arguments",
                        &[],
                    ),
                ));
            } else if !has_positional_parameter {
                errors.push(error_annotation(
                    argument.text_range(),
                    RsBundle::message("inspection.message.argument.never.used", &[]),
                ));
            }
        }
        Some(name) => {
            let has_named_parameter = ctx.named_parameters.iter().any(|(_, it)| it == name);
            if !has_named_parameter && !has_positional_parameter {
                errors.push(error_annotation(
                    argument.text_range(),
                    RsBundle::message("inspection.message.named.argument.never.used", &[]),
                ));
            }
        }
    }

    if errors.is_empty() {
        let parameters = find_parameters(db, argument, position, ctx);
        debug_assert!(
            !parameters.is_empty(),
            "unused arguments are reported above"
        );
        errors.extend(
            parameters
                .iter()
                .filter_map(|parameter| match parameter.kind {
                    FormatParameterKind::Value { .. } => {
                        check_parameter_trait_match(db, argument, parameter)
                    }
                    FormatParameterKind::Specifier { .. } => {
                        check_specifier_type(db, argument, parameter)
                    }
                }),
        );
    }

    errors
}

pub fn check_arguments(db: &RoverDb, ctx: &FormatContext) -> Vec<ErrorAnnotation> {
    ctx.arguments
        .iter()
        .flat_map(|argument| check_argument(db, argument, ctx))
        .collect()
}

/// The position of the format string among the arguments of a call of the standard library
/// format macro `def`, together with the arguments.
pub fn get_format_macro_ctx(
    db: &RoverDb,
    call: &PsiNode<RsMacroCall>,
    def: &PsiNode<RsMacro>,
) -> Option<(usize, Vec<PsiNode<RsFormatMacroArg>>)> {
    let macro_name = def.name(db)?;

    let crate_ = def.containing_crate(db);
    let format_macro_args: Vec<_> = call
        .try_syntax_node(db)?
        .format_macro_argument()?
        .format_macro_arg_list()
        .map(PsiNode::new)
        .collect();

    if crate_.origin() != PackageOrigin::Stdlib {
        return None;
    }

    let position = match macro_name.as_str() {
        "println" | "print" | "eprintln" | "eprint" | "format" | "format_args"
        | "format_args_nl" => 0,
        // `panic!` with a single argument accepts any literal (even with `{}`) before edition
        // 2021; since 2021 the first string literal is always a format string.
        "panic" => {
            let edition = call.containing_crate(db).edition();
            if format_macro_args.len() < 2 && edition < Edition::Edition2021 {
                return None;
            }
            0
        }
        "write" | "writeln" => 1,
        _ => return None,
    };
    Some((position, format_macro_args))
}

fn error_annotation(range: TextRange, error: String) -> ErrorAnnotation {
    ErrorAnnotation {
        range,
        error,
        is_trait_error: false,
        diagnostic: None,
    }
}

fn argument_expr(db: &RoverDb, argument: &PsiNode<RsFormatMacroArg>) -> Option<PsiNode<RsExpr>> {
    argument.try_syntax_node(db)?.expr().map(PsiNode::new)
}

fn has_eq(db: &RoverDb, argument: &PsiNode<RsFormatMacroArg>) -> bool {
    argument
        .try_syntax_node(db)
        .is_some_and(|it| it.eq().is_some())
}

fn render(db: &RoverDb, ty: &Ty) -> String {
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
        &FxHashSet::default(),
        true,
        false,
        true,
        true,
    )
}
