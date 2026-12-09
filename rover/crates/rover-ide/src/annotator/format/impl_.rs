//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/format/impl.kt

use std::sync::LazyLock;

use rover_core::psi::element::PsiNode;
use rover_core::types::ty::{AnyRsStructOrEnumItemElement, Ty, TyInteger, TyKind};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsExpr, RsFormatMacroArg, RsMacro, RsMacroCall};
use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use crate::framework::action::LocalQuickFix;
use crate::framework::annotator::AnnotationHolder;

pub use rover_core::macros::builtin::format_parser::{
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
    todo!()
}

pub fn highlight_parameters_inside(ctx: &ParseContext, holder: &mut AnnotationHolder) {
    todo!()
}

fn check_parameter(
    db: &RoverDb,
    parameter: &FormatParameter,
    ctx: &FormatContext,
    implicit_named_args_available: bool,
) -> Vec<ErrorAnnotation> {
    todo!()
}

pub fn check_parameters(db: &RoverDb, ctx: &FormatContext) -> Vec<ErrorAnnotation> {
    todo!()
}

fn find_parameters(
    db: &RoverDb,
    argument: &PsiNode<RsFormatMacroArg>,
    position: usize,
    ctx: &FormatContext,
) -> Vec<FormatParameter> {
    todo!()
}

/// `parameter` is a [`FormatParameterKind::Value`] parameter.
fn check_parameter_trait_match(
    db: &RoverDb,
    argument: &PsiNode<RsFormatMacroArg>,
    parameter: &FormatParameter,
) -> Option<ErrorAnnotation> {
    todo!()
}

/// `parameter` is a [`FormatParameterKind::Value`] parameter.
fn create_parameter_trait_mismatch_fixes(
    db: &RoverDb,
    parameter: &FormatParameter,
    expr: &PsiNode<RsExpr>,
    argument: &PsiNode<RsFormatMacroArg>,
) -> Vec<Box<dyn LocalQuickFix>> {
    todo!()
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
    todo!()
}

/// `parameter` is a [`FormatParameterKind::Specifier`] parameter.
fn check_specifier_type(
    db: &RoverDb,
    argument: &PsiNode<RsFormatMacroArg>,
    parameter: &FormatParameter,
) -> Option<ErrorAnnotation> {
    todo!()
}

fn check_argument(
    db: &RoverDb,
    argument: &PsiNode<RsFormatMacroArg>,
    ctx: &FormatContext,
) -> Vec<ErrorAnnotation> {
    todo!()
}

pub fn check_arguments(db: &RoverDb, ctx: &FormatContext) -> Vec<ErrorAnnotation> {
    todo!()
}

/// The position of the format string among the arguments of a call of the standard library
/// format macro `def`, together with the arguments.
pub fn get_format_macro_ctx(
    db: &RoverDb,
    call: &PsiNode<RsMacroCall>,
    def: &PsiNode<RsMacro>,
) -> Option<(usize, Vec<PsiNode<RsFormatMacroArg>>)> {
    todo!()
}
