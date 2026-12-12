//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsChronoFormatCompletionProvider.kt

use rover_base::bundle::RsBundle;
use rover_core::lang_core::DbPsiPattern;
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiNode, RsNode};
use rover_core::psi::ext::*;
use rover_core::types::ExtensionsRsExprExt;
use rover_core::types::ty::{RsCallable, TyKind};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsFunction, RsLitExpr, RsValueArgumentList};
use rover_syntax::pattern::{ProcessingContext, psi_element_of_kind};

use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, LookupElement,
};

/// Completes the format specifiers in the `fmt` string arguments of the functions of the
/// `chrono` crate.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsChronoFormatCompletionProvider;

impl CompletionProvider for RsChronoFormatCompletionProvider {
    fn add_completion_variants(
        &self,
        _db: &RoverDb,
        parameters: &CompletionParameters,
        _context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        let position = &parameters.position;
        let follows_percent = parameters
            .offset
            .checked_sub(position.text_range().start())
            .and_then(|offset| position.text().get(..usize::from(offset)))
            .is_some_and(|text| text.ends_with('%'));
        let mut percent_prefixed;
        let result = if follows_percent {
            percent_prefixed = result.with_prefix_matcher("%");
            &mut percent_prefixed
        } else {
            result
        };
        for (specifier, description) in
            RsChronoFormatCompletionProvider::get_date_time_format_characters_with_descriptions()
        {
            result.add_element(LookupElement::create(specifier).with_type_text(description));
        }
    }
}

impl RsCompletionProvider for RsChronoFormatCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        DbPsiPattern::new(
            psi_element_of_kind(SyntaxKind::STRING_LITERAL.raw()),
            "isChronoFormatArgument",
            |db, element, _| {
                let Some(argument) = element.parent().and_then(RsLitExpr::cast) else {
                    return false;
                };
                let Some(argument_list) = argument
                    .syntax()
                    .parent()
                    .and_then(RsValueArgumentList::cast)
                else {
                    return false;
                };
                let Some(call) = argument_list
                    .syntax()
                    .parent()
                    .and_then(|it| AnyRsElement::from_psi_node(PsiNode::new(RsNode::from(it))))
                else {
                    return false;
                };
                let Some(function) = RsChronoFormatCompletionProvider::resolve_function(db, &call)
                else {
                    return false;
                };
                if function
                    .containing_cargo_package(db)
                    .is_none_or(|package| package.name() != "chrono")
                {
                    return false;
                }
                let Some(index) = argument_list
                    .expr_list()
                    .position(|it| it.syntax() == argument.syntax())
                else {
                    return false;
                };
                function
                    .value_parameters(db)
                    .get(index)
                    .and_then(|parameter| parameter.pat_text(db))
                    .is_some_and(|text| text == "fmt")
            },
        )
    }
}

impl RsChronoFormatCompletionProvider {
    /// The function called by a call or method call expression.
    fn resolve_function(db: &RoverDb, call: &AnyRsElement) -> Option<PsiNode<RsFunction>> {
        match call {
            AnyRsElement::CallExpr(call) => {
                let callee_type = call.expr(db)?.type_(db);
                match callee_type.kind() {
                    TyKind::FunctionDef(function_def) => match &function_def.def {
                        RsCallable::Function(function) => Some(function.clone()),
                        RsCallable::EnumVariant(_) | RsCallable::StructItem(_) => None,
                    },
                    _ => None,
                }
            }
            AnyRsElement::MethodCall(call) => call
                .reference(db)?
                .resolve(db)?
                .cast::<PsiNode<RsFunction>>(),
            _ => None,
        }
    }

    fn get_date_time_format_characters_with_descriptions() -> Vec<(&'static str, String)> {
        DATE_TIME_FORMAT_CHARACTERS
            .iter()
            .map(|&(specifier, key)| (specifier, RsBundle::message(key, &[])))
            .collect()
    }
}

/// The format specifiers and the bundle keys of their descriptions.
const DATE_TIME_FORMAT_CHARACTERS: &[(&str, &str)] = &[
    (
        "%Y",
        "the.full.proleptic.gregorian.year.zero.padded.to.4.digits.2021",
    ),
    (
        "%C",
        "the.proleptic.gregorian.year.divided.by.100.zero.padded.to.2.digits.20",
    ),
    (
        "%y",
        "the.proleptic.gregorian.year.modulo.100.zero.padded.to.2.digits.01",
    ),
    ("%m", "month.number.01.12.zero.padded.to.2.digits.07"),
    ("%b", "abbreviated.month.name.always.3.letters.jul"),
    ("%B", "full.month.name.july"),
    ("%h", "abbreviated.month.name.always.3.letters.jul"),
    ("%d", "day.number.01.31.zero.padded.to.2.digits"),
    ("%e", "same.as.d.but.space.padded.8"),
    ("%a", "abbreviated.weekday.name.always.3.letters.sun"),
    ("%A", "full.weekday.name.sunday"),
    ("%w", "sunday.0.monday.1.saturday.6"),
    ("%u", "monday.1.tuesday.2.sunday.7.iso.8601"),
    (
        "%U",
        "week.number.starting.with.sunday.00.53.zero.padded.to.2.digits",
    ),
    (
        "%W",
        "same.as.u.but.week.1.starts.with.the.first.monday.in.that.year.instead",
    ),
    (
        "%G",
        "same.as.y.but.uses.the.year.number.in.iso.8601.week.date.2001",
    ),
    (
        "%g",
        "same.as.y.but.uses.the.year.number.in.iso.8601.week.date",
    ),
    (
        "%V",
        "same.as.u.but.uses.the.week.number.in.iso.8601.week.date.01.53",
    ),
    ("%j", "day.of.the.year.001.366.zero.padded.to.3.digits"),
    ("%D", "month.day.year.format.same.as.m.d.y"),
    ("%x", "locale.s.date.representation.12.31.99"),
    ("%F", "year.month.day.format.iso.8601.same.as.y.m.d"),
    ("%v", "day.month.year.format.same.as.e.b.y"),
    ("%H", "hour.number.00.23.zero.padded.to.2.digits"),
    ("%k", "same.as.h.but.space.padded.same.as.h"),
    (
        "%I",
        "hour.number.in.12.hour.clocks.01.12.zero.padded.to.2.digits",
    ),
    ("%l", "same.as.i.but.space.padded.same.as.i"),
    ("%P", "am.or.pm.in.12.hour.clocks2"),
    ("%p", "am.or.pm.in.12.hour.clocks"),
    ("%M", "minute.number.00.59.zero.padded.to.2.digits"),
    ("%S", "second.number.00.60.zero.padded.to.2.digits"),
    (
        "%f",
        "the.fractional.seconds.in.nanoseconds.since.last.whole.second.026490000",
    ),
    (
        "%.f",
        "similar.to.f.but.left.aligned.these.all.consume.the.leading.dot.026490",
    ),
    (
        "%.3f",
        "similar.to.f.but.left.aligned.but.fixed.to.a.length.of.3.026",
    ),
    (
        "%.6f",
        "similar.to.f.but.left.aligned.but.fixed.to.a.length.of.6.026490",
    ),
    (
        "%.9f",
        "similar.to.f.but.left.aligned.but.fixed.to.a.length.of.9.026490000",
    ),
    ("%3f", "similar.to.3f.but.without.the.leading.dot.026"),
    ("%6f", "similar.to.6f.but.without.the.leading.dot.026490"),
    ("%9f", "similar.to.9f.but.without.the.leading.dot.026490000"),
    ("%R", "hour.minute.format.same.as.h.m"),
    ("%T", "hour.minute.second.format.same.as.h.m.s"),
    ("%X", "locale.s.time.representation.23.13.48"),
    (
        "%r",
        "hour.minute.second.format.in.12.hour.clocks.same.as.i.m.s.p",
    ),
    (
        "%Z",
        "local.time.zone.name.skips.all.non.whitespace.characters.during.parsing.acst",
    ),
    (
        "%z",
        "offset.from.the.local.time.to.utc.with.utc.being.0000",
    ),
    ("%:z", "same.as.z.but.with.a.colon"),
    (
        "%::z",
        "offset.from.the.local.time.to.utc.with.seconds.09.30.00",
    ),
    (
        "%:::z",
        "offset.from.the.local.time.to.utc.without.minutes.09",
    ),
    (
        "%#z",
        "parsing.only.same.as.z.but.allows.minutes.to.be.missing.or.present",
    ),
    ("%c", "locale.s.date.and.time.thu.mar.3.23.05.25.2005"),
    (
        "%+",
        "iso.8601.rfc.3339.date.time.format.2001.07.08t00.34.60.026490.09.30",
    ),
    (
        "%s",
        "unix.timestamp.the.number.of.seconds.since.1970.01.01.00.00.utc.994518299",
    ),
    ("%t", "literal.tab.t"),
    ("%n", "literal.newline.n"),
    ("%%", "literal.percent.sign"),
];
