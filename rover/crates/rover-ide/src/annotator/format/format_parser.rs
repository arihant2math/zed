//! Format string parsing shared by the format macro annotator and its quick fixes.
//!
//! Stand-in for `rover_core::macros::builtin::format_parser`, which does not exist yet.

use std::ops::Range;

use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::PsiNode;
use rover_core::resolve::KnownItems;
use rover_core::utils::rs_diagnostic::RsDiagnostic;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsFormatMacroArg, RsLitExpr, RsTraitItem};
use smol_str::SmolStr;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ParameterMatchInfo {
    pub range: TextRange,
    pub text: SmolStr,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ParameterLookup {
    Named(SmolStr),
    Positional(usize),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FormatParameter {
    pub match_info: ParameterMatchInfo,
    pub lookup: ParameterLookup,
    pub kind: FormatParameterKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum FormatParameterKind {
    /// A normal parameter which will be formatted.
    Value {
        type_str: SmolStr,
        type_range: TextRange,
    },
    /// A width or precision formatting specifier.
    Specifier { specifier: SmolStr },
}

impl FormatParameter {
    pub fn range(&self) -> TextRange {
        self.match_info.range
    }

    /// The formatting trait of a [`FormatParameterKind::Value`] parameter.
    pub fn type_(&self) -> Option<FormatTraitType> {
        match &self.kind {
            FormatParameterKind::Value { type_str, .. } => FormatTraitType::for_string(type_str),
            FormatParameterKind::Specifier { .. } => None,
        }
    }
}

impl std::fmt::Display for FormatParameter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.match_info.text)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FormatTraitType {
    Display,
    Debug,
    Octal,
    LowerHex,
    UpperHex,
    Pointer,
    Binary,
    LowerExp,
    UpperExp,
}

impl FormatTraitType {
    pub const ALL: [FormatTraitType; 9] = [
        FormatTraitType::Display,
        FormatTraitType::Debug,
        FormatTraitType::Octal,
        FormatTraitType::LowerHex,
        FormatTraitType::UpperHex,
        FormatTraitType::Pointer,
        FormatTraitType::Binary,
        FormatTraitType::LowerExp,
        FormatTraitType::UpperExp,
    ];

    pub fn names(self) -> &'static [&'static str] {
        match self {
            FormatTraitType::Display => &[""],
            FormatTraitType::Debug => &["?", "x?", "X?"],
            FormatTraitType::Octal => &["o"],
            FormatTraitType::LowerHex => &["x"],
            FormatTraitType::UpperHex => &["X"],
            FormatTraitType::Pointer => &["p"],
            FormatTraitType::Binary => &["b"],
            FormatTraitType::LowerExp => &["e"],
            FormatTraitType::UpperExp => &["E"],
        }
    }

    pub fn resolve_trait(
        self,
        db: &RoverDb,
        known_items: &KnownItems,
    ) -> Option<PsiNode<RsTraitItem>> {
        todo!()
    }

    pub fn for_string(name: &str) -> Option<FormatTraitType> {
        Self::ALL.into_iter().find(|it| it.names().contains(&name))
    }
}

/// A capture group of a regex match, in the coordinates of the unescaped format string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchGroup {
    pub range: Range<usize>,
    pub value: String,
}

/// The match of the format parameter grammar against the inner content of `{...}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InnerContentMatch {
    pub range: Range<usize>,
    pub value: String,
    pub id: Option<MatchGroup>,
    pub width: Option<MatchGroup>,
    pub precision: Option<MatchGroup>,
    pub type_: Option<MatchGroup>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedParameter {
    /// The whole match and its numbered capture groups (`groups[0]` is the complete match).
    pub complete_match: Vec<Option<MatchGroup>>,
    pub inner_content_match: Option<InnerContentMatch>,
}

impl ParsedParameter {
    pub fn inner_content(&self) -> Option<&MatchGroup> {
        self.complete_match.get(2)?.as_ref()
    }

    pub fn range(&self) -> Range<usize> {
        self.complete_match[0]
            .as_ref()
            .map_or(0..0, |it| it.range.clone())
    }
}

#[derive(Debug, Clone)]
pub struct ParseContext {
    source_map: Vec<usize>,
    pub offset: TextSize,
    pub parameters: Vec<ParsedParameter>,
}

impl ParseContext {
    pub fn new(source_map: Vec<usize>, offset: TextSize, parameters: Vec<ParsedParameter>) -> Self {
        ParseContext {
            source_map,
            offset,
            parameters,
        }
    }

    pub fn to_source_range(&self, range: Range<usize>, additional_offset: usize) -> TextRange {
        todo!()
    }
}

#[derive(Debug, Clone)]
pub struct ErrorAnnotation {
    pub range: TextRange,
    pub error: String,
    pub is_trait_error: bool,
    pub diagnostic: Option<RsDiagnostic>,
}

pub fn parse_parameters(db: &RoverDb, format_str: &PsiNode<RsLitExpr>) -> Option<ParseContext> {
    todo!()
}

pub fn check_syntax_errors(ctx: &ParseContext) -> Vec<ErrorAnnotation> {
    todo!()
}

pub fn build_parameters(ctx: &ParseContext) -> Vec<FormatParameter> {
    todo!()
}

pub trait ImplRsFormatMacroArgExt {
    fn name(&self, db: &RoverDb) -> Option<SmolStr>;
}

impl ImplRsFormatMacroArgExt for PsiNode<RsFormatMacroArg> {
    fn name(&self, db: &RoverDb) -> Option<SmolStr> {
        todo!()
    }
}
