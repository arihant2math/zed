//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/colors/RsColors.kt

use serde::{Deserialize, Serialize};

use crate::bundle::RsBundle;

/// The language-independent default text attributes a [`RsColor`] falls back to, mirroring
/// IntelliJ's `DefaultLanguageHighlighterColors` and `HighlighterColors`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DefaultHighlighterColor {
    Text,
    Identifier,
    InstanceField,
    StaticField,
    Constant,
    FunctionDeclaration,
    FunctionCall,
    InstanceMethod,
    StaticMethod,
    Parameter,
    Keyword,
    ClassName,
    InterfaceName,
    String,
    Number,
    ValidStringEscape,
    InvalidStringEscape,
    BlockComment,
    LineComment,
    DocComment,
    DocCommentTag,
    DocCommentTagValue,
    DocCommentMarkup,
    Braces,
    Brackets,
    OperationSign,
    Semicolon,
    Dot,
    Comma,
    Parentheses,
    Metadata,
}

/// The attributes a color inherits when a color scheme does not define it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RsColorFallback {
    Default(DefaultHighlighterColor),
    Color(RsColor),
}

/// Rust semantic highlighting colors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RsColor {
    Variable,
    MutBinding,
    Field,
    Constant,
    Static,
    MutStatic,

    Function,
    Method,
    AssocFunction,
    FunctionCall,
    MethodCall,
    AssocFunctionCall,
    Macro,

    Parameter,
    MutParameter,
    SelfParameter,
    Lifetime,
    TypeParameter,
    ConstParameter,

    PrimitiveType,
    Struct,
    Union,
    Trait,
    Enum,
    EnumVariant,
    TypeAlias,
    Crate,
    Module,

    Keyword,
    KeywordUnsafe,

    Char,
    Number,
    String,
    ValidStringEscape,
    InvalidStringEscape,
    FormatParameter,
    FormatSpecifier,

    BlockComment,
    EolComment,

    DocComment,
    DocHeading,
    DocLink,
    DocEmphasis,
    DocStrong,
    DocCode,

    Braces,
    Brackets,
    Operators,
    QOperator,
    Semicolon,
    Dot,
    Comma,
    Parentheses,

    Attribute,
    UnsafeCode,
    CfgDisabledCode,
    GeneratedItem,
}

enum HumanName {
    RsBundle(&'static str),
    /// A message of IntelliJ's `OptionsBundle`, which is not bundled with Rover.
    Options(&'static str),
}

impl RsColor {
    pub const ALL: [RsColor; 57] = [
        RsColor::Variable,
        RsColor::MutBinding,
        RsColor::Field,
        RsColor::Constant,
        RsColor::Static,
        RsColor::MutStatic,
        RsColor::Function,
        RsColor::Method,
        RsColor::AssocFunction,
        RsColor::FunctionCall,
        RsColor::MethodCall,
        RsColor::AssocFunctionCall,
        RsColor::Macro,
        RsColor::Parameter,
        RsColor::MutParameter,
        RsColor::SelfParameter,
        RsColor::Lifetime,
        RsColor::TypeParameter,
        RsColor::ConstParameter,
        RsColor::PrimitiveType,
        RsColor::Struct,
        RsColor::Union,
        RsColor::Trait,
        RsColor::Enum,
        RsColor::EnumVariant,
        RsColor::TypeAlias,
        RsColor::Crate,
        RsColor::Module,
        RsColor::Keyword,
        RsColor::KeywordUnsafe,
        RsColor::Char,
        RsColor::Number,
        RsColor::String,
        RsColor::ValidStringEscape,
        RsColor::InvalidStringEscape,
        RsColor::FormatParameter,
        RsColor::FormatSpecifier,
        RsColor::BlockComment,
        RsColor::EolComment,
        RsColor::DocComment,
        RsColor::DocHeading,
        RsColor::DocLink,
        RsColor::DocEmphasis,
        RsColor::DocStrong,
        RsColor::DocCode,
        RsColor::Braces,
        RsColor::Brackets,
        RsColor::Operators,
        RsColor::QOperator,
        RsColor::Semicolon,
        RsColor::Dot,
        RsColor::Comma,
        RsColor::Parentheses,
        RsColor::Attribute,
        RsColor::UnsafeCode,
        RsColor::CfgDisabledCode,
        RsColor::GeneratedItem,
    ];

    /// The upper snake case name of the color, used as the highlighting severity in annotator
    /// tests (`<FUNCTION>main</FUNCTION>`).
    pub const fn name(self) -> &'static str {
        match self {
            RsColor::Variable => "VARIABLE",
            RsColor::MutBinding => "MUT_BINDING",
            RsColor::Field => "FIELD",
            RsColor::Constant => "CONSTANT",
            RsColor::Static => "STATIC",
            RsColor::MutStatic => "MUT_STATIC",
            RsColor::Function => "FUNCTION",
            RsColor::Method => "METHOD",
            RsColor::AssocFunction => "ASSOC_FUNCTION",
            RsColor::FunctionCall => "FUNCTION_CALL",
            RsColor::MethodCall => "METHOD_CALL",
            RsColor::AssocFunctionCall => "ASSOC_FUNCTION_CALL",
            RsColor::Macro => "MACRO",
            RsColor::Parameter => "PARAMETER",
            RsColor::MutParameter => "MUT_PARAMETER",
            RsColor::SelfParameter => "SELF_PARAMETER",
            RsColor::Lifetime => "LIFETIME",
            RsColor::TypeParameter => "TYPE_PARAMETER",
            RsColor::ConstParameter => "CONST_PARAMETER",
            RsColor::PrimitiveType => "PRIMITIVE_TYPE",
            RsColor::Struct => "STRUCT",
            RsColor::Union => "UNION",
            RsColor::Trait => "TRAIT",
            RsColor::Enum => "ENUM",
            RsColor::EnumVariant => "ENUM_VARIANT",
            RsColor::TypeAlias => "TYPE_ALIAS",
            RsColor::Crate => "CRATE",
            RsColor::Module => "MODULE",
            RsColor::Keyword => "KEYWORD",
            RsColor::KeywordUnsafe => "KEYWORD_UNSAFE",
            RsColor::Char => "CHAR",
            RsColor::Number => "NUMBER",
            RsColor::String => "STRING",
            RsColor::ValidStringEscape => "VALID_STRING_ESCAPE",
            RsColor::InvalidStringEscape => "INVALID_STRING_ESCAPE",
            RsColor::FormatParameter => "FORMAT_PARAMETER",
            RsColor::FormatSpecifier => "FORMAT_SPECIFIER",
            RsColor::BlockComment => "BLOCK_COMMENT",
            RsColor::EolComment => "EOL_COMMENT",
            RsColor::DocComment => "DOC_COMMENT",
            RsColor::DocHeading => "DOC_HEADING",
            RsColor::DocLink => "DOC_LINK",
            RsColor::DocEmphasis => "DOC_EMPHASIS",
            RsColor::DocStrong => "DOC_STRONG",
            RsColor::DocCode => "DOC_CODE",
            RsColor::Braces => "BRACES",
            RsColor::Brackets => "BRACKETS",
            RsColor::Operators => "OPERATORS",
            RsColor::QOperator => "Q_OPERATOR",
            RsColor::Semicolon => "SEMICOLON",
            RsColor::Dot => "DOT",
            RsColor::Comma => "COMMA",
            RsColor::Parentheses => "PARENTHESES",
            RsColor::Attribute => "ATTRIBUTE",
            RsColor::UnsafeCode => "UNSAFE_CODE",
            RsColor::CfgDisabledCode => "CFG_DISABLED_CODE",
            RsColor::GeneratedItem => "GENERATED_ITEM",
        }
    }

    pub fn from_name(name: &str) -> Option<RsColor> {
        RsColor::ALL.into_iter().find(|color| color.name() == name)
    }

    /// The name of the text attributes key, e.g. `org.rust.FUNCTION`.
    pub fn external_name(self) -> String {
        format!("org.rust.{}", self.name())
    }

    /// The `//`-separated path of the color in the color scheme settings, e.g.
    /// `Functions//Function call`.
    pub fn human_name(self) -> String {
        match self.human_name_source() {
            HumanName::RsBundle(key) => RsBundle::message(key, &[]),
            HumanName::Options(name) => name.to_owned(),
        }
    }

    fn human_name_source(self) -> HumanName {
        use HumanName::{Options, RsBundle as Rs};
        match self {
            RsColor::Variable => Rs("settings.rust.color.variables.default"),
            RsColor::MutBinding => Rs("settings.rust.color.mutable.binding"),
            RsColor::Field => Rs("settings.rust.color.field"),
            RsColor::Constant => Rs("settings.rust.color.constant"),
            RsColor::Static => Rs("settings.rust.color.static"),
            RsColor::MutStatic => Rs("settings.rust.color.static.mutable"),
            RsColor::Function => Rs("settings.rust.color.function.declaration"),
            RsColor::Method => Rs("settings.rust.color.method.declaration"),
            RsColor::AssocFunction => Rs("settings.rust.color.associated.function.declaration"),
            RsColor::FunctionCall => Rs("settings.rust.color.function.call"),
            RsColor::MethodCall => Rs("settings.rust.color.method.call"),
            RsColor::AssocFunctionCall => Rs("settings.rust.color.associated.function.call"),
            RsColor::Macro => Rs("settings.rust.color.macro"),
            RsColor::Parameter => Rs("settings.rust.color.parameter"),
            RsColor::MutParameter => Rs("settings.rust.color.mutable.parameter"),
            RsColor::SelfParameter => Rs("settings.rust.color.self.parameter"),
            RsColor::Lifetime => Rs("settings.rust.color.lifetime"),
            RsColor::TypeParameter => Rs("settings.rust.color.type.parameter"),
            RsColor::ConstParameter => Rs("settings.rust.color.const.parameter"),
            RsColor::PrimitiveType => Rs("settings.rust.color.primitive"),
            RsColor::Struct => Rs("settings.rust.color.struct"),
            RsColor::Union => Rs("settings.rust.color.union"),
            RsColor::Trait => Rs("settings.rust.color.trait"),
            RsColor::Enum => Rs("settings.rust.color.enum"),
            RsColor::EnumVariant => Rs("settings.rust.color.enum.variant"),
            RsColor::TypeAlias => Rs("settings.rust.color.type.alias"),
            RsColor::Crate => Rs("settings.rust.color.crate"),
            RsColor::Module => Rs("settings.rust.color.module"),
            RsColor::Keyword => Rs("settings.rust.color.keyword"),
            RsColor::KeywordUnsafe => Rs("settings.rust.color.keyword.unsafe"),
            RsColor::Char => Rs("settings.rust.color.char"),
            RsColor::Number => Rs("settings.rust.color.number"),
            RsColor::String => Rs("settings.rust.color.string"),
            RsColor::ValidStringEscape => Rs("settings.rust.color.valid.escape.sequence"),
            RsColor::InvalidStringEscape => Rs("settings.rust.color.invalid.escape.sequence"),
            RsColor::FormatParameter => Rs("settings.rust.color.format.parameter"),
            RsColor::FormatSpecifier => Rs("settings.rust.color.format.specifier"),
            RsColor::BlockComment => Options("Comments//Block comment"),
            RsColor::EolComment => Options("Comments//Line comment"),
            RsColor::DocComment => Rs("settings.rust.color.rustdoc.comment"),
            RsColor::DocHeading => Rs("settings.rust.color.rustdoc.heading"),
            RsColor::DocLink => Rs("settings.rust.color.rustdoc.link"),
            RsColor::DocEmphasis => Rs("settings.rust.color.rustdoc.italic"),
            RsColor::DocStrong => Rs("settings.rust.color.rustdoc.bold"),
            RsColor::DocCode => Rs("settings.rust.color.rustdoc.code"),
            RsColor::Braces => Options("Braces and Operators//Braces"),
            RsColor::Brackets => Options("Braces and Operators//Brackets"),
            RsColor::Operators => Rs("settings.rust.color.operation.sign"),
            RsColor::QOperator => Rs("settings.rust.color.question.mark"),
            RsColor::Semicolon => Options("Braces and Operators//Semicolon"),
            RsColor::Dot => Options("Braces and Operators//Dot"),
            RsColor::Comma => Options("Braces and Operators//Comma"),
            RsColor::Parentheses => Options("Braces and Operators//Parentheses"),
            RsColor::Attribute => Rs("settings.rust.color.attribute"),
            RsColor::UnsafeCode => Rs("settings.rust.color.unsafe.code"),
            RsColor::CfgDisabledCode => Rs("settings.rust.color.conditionally.disabled.code"),
            RsColor::GeneratedItem => Rs("settings.rust.color.generated.items"),
        }
    }

    pub const fn fallback(self) -> Option<RsColorFallback> {
        use DefaultHighlighterColor as Default;
        let default = match self {
            RsColor::Variable => Default::Identifier,
            RsColor::MutBinding => Default::Identifier,
            RsColor::Field => Default::InstanceField,
            RsColor::Constant => Default::Constant,
            RsColor::Static => return Some(RsColorFallback::Color(RsColor::Variable)),
            RsColor::MutStatic => return Some(RsColorFallback::Color(RsColor::MutBinding)),
            RsColor::Function => Default::FunctionDeclaration,
            RsColor::Method => Default::InstanceMethod,
            RsColor::AssocFunction => Default::StaticMethod,
            RsColor::FunctionCall => Default::FunctionCall,
            RsColor::MethodCall => Default::FunctionCall,
            RsColor::AssocFunctionCall => Default::StaticMethod,
            RsColor::Macro => Default::Identifier,
            RsColor::Parameter => Default::Parameter,
            RsColor::MutParameter => Default::Parameter,
            RsColor::SelfParameter => Default::Keyword,
            RsColor::Lifetime => Default::Identifier,
            RsColor::TypeParameter => Default::Identifier,
            RsColor::ConstParameter => Default::Constant,
            RsColor::PrimitiveType => Default::Keyword,
            RsColor::Struct => Default::ClassName,
            RsColor::Union => Default::ClassName,
            RsColor::Trait => Default::InterfaceName,
            RsColor::Enum => Default::ClassName,
            RsColor::EnumVariant => Default::StaticField,
            RsColor::TypeAlias => Default::ClassName,
            RsColor::Crate => Default::Identifier,
            RsColor::Module => Default::Identifier,
            RsColor::Keyword => Default::Keyword,
            RsColor::KeywordUnsafe => Default::Keyword,
            RsColor::Char => Default::String,
            RsColor::Number => Default::Number,
            RsColor::String => Default::String,
            RsColor::ValidStringEscape => Default::ValidStringEscape,
            RsColor::InvalidStringEscape => Default::InvalidStringEscape,
            RsColor::FormatParameter => Default::ValidStringEscape,
            RsColor::FormatSpecifier => Default::Text,
            RsColor::BlockComment => Default::BlockComment,
            RsColor::EolComment => Default::LineComment,
            RsColor::DocComment => Default::DocComment,
            RsColor::DocHeading => Default::DocCommentTag,
            RsColor::DocLink => Default::DocCommentTagValue,
            RsColor::DocEmphasis | RsColor::DocStrong => return None,
            RsColor::DocCode => Default::DocCommentMarkup,
            RsColor::Braces => Default::Braces,
            RsColor::Brackets => Default::Brackets,
            RsColor::Operators => Default::OperationSign,
            RsColor::QOperator => Default::Keyword,
            RsColor::Semicolon => Default::Semicolon,
            RsColor::Dot => Default::Dot,
            RsColor::Comma => Default::Comma,
            RsColor::Parentheses => Default::Parentheses,
            RsColor::Attribute => Default::Metadata,
            RsColor::UnsafeCode | RsColor::CfgDisabledCode | RsColor::GeneratedItem => return None,
        };
        Some(RsColorFallback::Default(default))
    }

    /// The default attributes this color ends up using, following fallbacks to other colors.
    pub const fn default_attributes(self) -> Option<DefaultHighlighterColor> {
        match self.fallback() {
            Some(RsColorFallback::Default(default)) => Some(default),
            Some(RsColorFallback::Color(color)) => color.default_attributes(),
            None => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_names() {
        for (index, color) in RsColor::ALL.into_iter().enumerate() {
            assert_eq!(RsColor::from_name(color.name()), Some(color));
            assert_eq!(RsColor::ALL.iter().position(|it| *it == color), Some(index));
            assert!(!color.human_name().starts_with('!'), "{color:?}");
        }
        assert_eq!(
            RsColor::FunctionCall.external_name(),
            "org.rust.FUNCTION_CALL"
        );
        assert_eq!(
            RsColor::FunctionCall.human_name(),
            "Functions//Function call"
        );
        assert_eq!(RsColor::EolComment.human_name(), "Comments//Line comment");
        assert_eq!(RsColor::from_name("NOPE"), None);
    }

    #[test]
    fn color_fallbacks() {
        assert_eq!(
            RsColor::Static.fallback(),
            Some(RsColorFallback::Color(RsColor::Variable))
        );
        assert_eq!(
            RsColor::MutStatic.default_attributes(),
            Some(DefaultHighlighterColor::Identifier)
        );
        assert_eq!(RsColor::DocStrong.fallback(), None);
        assert_eq!(
            RsColor::FormatSpecifier.default_attributes(),
            Some(DefaultHighlighterColor::Text)
        );
    }
}
