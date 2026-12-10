//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/builtin/BuiltinMacroExpander.kt

use std::fmt;
use std::sync::{Arc, Weak};

use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsExpr, RsFormatMacroArgument};
use rover_syntax::lexer::{RsLexer, get_rust_lexer_token_type};
use rover_syntax::parser::create_adapted_rust_psi_builder;
use rover_syntax::parser::generated_parser;
use rover_syntax::red::{SyntaxElement, SyntaxNode, TreeOrigin};
use rover_syntax::token_type::RS_IDENTIFIER_TOKENS;

use crate::crate_::CrateRef;
use crate::macros::builtin::cfg_macros::{
    evaluate_cfg_macro_body, parse_cfg_select_arms, select_cfg_select_arm,
};
use crate::macros::builtin::format_parser::named_references;
use crate::macros::builtin::offset_of::expand_offset_of;
use crate::macros::docs_lowering::DocsLoweringExt;
use crate::macros::errors::BuiltinMacroExpansionError;
use crate::macros::{
    MacroCallBody, MacroExpander, MappedText, MutableMappedText, RangeMap, RsBuiltinMacroData,
    RsMacroCallData,
};
use crate::psi::ext::PsiElementSyntaxElementExt;
use crate::utils::evaluation::{CfgEvaluator, ThreeValuedLogic};

const BUILTIN_FORMAT_MACROS: [&str; 3] = ["format_args", "format_args_nl", "const_format_args"];

/// A macro expander for built-in macros like `concat!()` and `stringify!()`
#[derive(Clone)]
pub struct BuiltinMacroExpander {
    pub db: Weak<RoverDb>,
    /// The crate the expanded calls belong to; `cfg!` and `cfg_select!` are evaluated against
    /// its configuration.
    crate_: Option<CrateRef>,
}

impl fmt::Debug for BuiltinMacroExpander {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BuiltinMacroExpander")
            .field("db", &self.db)
            .finish_non_exhaustive()
    }
}

impl BuiltinMacroExpander {
    pub const EXPANDER_VERSION: u32 = 4;

    pub fn new(db: Weak<RoverDb>) -> BuiltinMacroExpander {
        BuiltinMacroExpander { db, crate_: None }
    }

    pub fn with_crate(mut self, crate_: CrateRef) -> BuiltinMacroExpander {
        self.crate_ = Some(crate_);
        self
    }

    fn cfg_evaluator(&self, db: &RoverDb) -> Result<Arc<CfgEvaluator>, BuiltinMacroExpansionError> {
        let crate_ = self.crate_.as_ref().ok_or(BuiltinMacroExpansionError)?;
        Ok(CfgEvaluator::for_crate(db, &**crate_))
    }
}

/// Whether a macro body (in the `macro_rules!` syntax) expands to the compiler's
/// `builtin # name(...)` syntax, like `core::mem::offset_of!`. Such macros can't be expanded
/// by the declarative macro expander and are treated as built-in macros.
pub fn uses_builtin_syntax(macro_body_text: &str) -> bool {
    if !macro_body_text.contains("builtin") {
        return false;
    }
    let mut tokens = RsLexer::new(macro_body_text)
        .filter(|token| !token.kind.is_trivia())
        .map(|token| (token.kind, token.range));
    let mut previous_is_builtin = false;
    tokens.any(|(kind, range)| {
        let is_builtin_syntax = previous_is_builtin && kind == SyntaxKind::SHA;
        previous_is_builtin = kind == SyntaxKind::IDENTIFIER
            && &macro_body_text[u32::from(range.start()) as usize..u32::from(range.end()) as usize]
                == "builtin";
        is_builtin_syntax
    })
}

impl MacroExpander<RsBuiltinMacroData, BuiltinMacroExpansionError> for BuiltinMacroExpander {
    fn expand_macro_as_text_with_err(
        &self,
        db: &RoverDb,
        def: &RsBuiltinMacroData,
        call: &RsMacroCallData,
    ) -> Result<(String, RangeMap), BuiltinMacroExpansionError> {
        let MacroCallBody::FunctionLike { text } = &call.macro_body else {
            return Err(BuiltinMacroExpansionError);
        };
        match def.name.as_str() {
            "cfg" => {
                let evaluator = self.cfg_evaluator(db)?;
                let value = match evaluate_cfg_macro_body(&evaluator, text) {
                    ThreeValuedLogic::True => "true",
                    ThreeValuedLogic::False => "false",
                    ThreeValuedLogic::Unknown => return Err(BuiltinMacroExpansionError),
                };
                return Ok((value.to_owned(), RangeMap::EMPTY));
            }
            "cfg_select" => {
                let evaluator = self.cfg_evaluator(db)?;
                let arms = parse_cfg_select_arms(text).ok_or(BuiltinMacroExpansionError)?;
                let selected = select_cfg_select_arm(&arms, &evaluator)
                    .selected
                    .ok_or(BuiltinMacroExpansionError)?;
                let body = arms[selected].body.clone();
                let start = u32::try_from(body.start).map_err(|_| BuiltinMacroExpansionError)?;
                let selected = MappedText::single(text[body].to_owned(), start);
                return Ok((selected.text, selected.ranges));
            }
            "offset_of" => {
                let expansion = expand_offset_of(text).ok_or(BuiltinMacroExpansionError)?;
                return Ok((expansion.text, expansion.ranges));
            }
            _ => {}
        }
        if !BUILTIN_FORMAT_MACROS.contains(&def.name.as_str()) {
            return Err(BuiltinMacroExpansionError);
        }
        let format_macro =
            parse_macro_body_as_format(db, text).ok_or(BuiltinMacroExpansionError)?;
        let result = handle_format_macro(def.name.as_str(), text, &format_macro)
            .ok_or(BuiltinMacroExpansionError)?;
        Ok((result.text, result.ranges))
    }
}

fn parse_macro_body_as_format(
    _db: &RoverDb,
    macro_body_text: &str,
) -> Option<RsFormatMacroArgument> {
    let text = format!("({macro_body_text})");
    let (mut builder, _) =
        create_adapted_rust_psi_builder(&text).lower_doc_comments_to_adapted_psi_builder();
    if !generated_parser::format_macro_argument(&mut builder, 0) {
        return None;
    }
    let root = SyntaxNode::new_root(builder.build_tree(), TreeOrigin::synthetic());
    RsFormatMacroArgument::cast(root)
}

fn handle_format_macro(
    macro_name: &str,
    macro_text: &str,
    format: &RsFormatMacroArgument,
) -> Option<MappedText> {
    let Some(RsExpr::LitExpr(format_str)) = format.format_macro_arg_list().next()?.expr() else {
        return None;
    };

    let references = named_references(&format_str.syntax().first_token()?)?;

    let named_arguments: Vec<String> = format
        .format_macro_arg_list()
        .filter_map(|argument| argument_name(argument.syntax()))
        .collect();

    let mut macro_builder = MutableMappedText::new(macro_text.len() * 2);
    macro_builder.append_unmapped(&format!("{macro_name}!("));
    macro_builder.append_mapped(macro_text, 0);

    let ends_with_comma = format
        .syntax()
        .last_child_or_token()
        .and_then(|last| last.get_prev_non_comment_sibling())
        .is_some_and(|prev| prev.kind() == SyntaxKind::COMMA.raw());

    let mut has_changes = false;
    for reference in &references {
        let is_identifier = get_rust_lexer_token_type(&reference.name)
            .is_some_and(|kind| RS_IDENTIFIER_TOKENS.contains(kind.raw()));
        if !is_identifier {
            return None;
        }
        if !named_arguments.iter().any(|it| *it == reference.name) {
            // Candidate for implicit argument. We subtract 1 because `(` was added to the
            // beginning of the format so that it could be parsed.
            add_implicit_argument(
                &mut macro_builder,
                ends_with_comma,
                &reference.name,
                reference.range.start().raw() - 1,
            );
            has_changes = true;
        }
    }

    if !has_changes {
        return None;
    }

    macro_builder.append_unmapped(")");
    Some(macro_builder.into_mapped_text())
}

fn add_implicit_argument(
    macro_builder: &mut MutableMappedText,
    ends_with_comma: bool,
    name: &str,
    offset: u32,
) {
    // Make sure that we have ', ' at the end before we add the new argument
    if !ends_with_comma {
        macro_builder.append_unmapped(", ");
    } else if !macro_builder.text().ends_with(' ') {
        macro_builder.append_unmapped(" ");
    }
    macro_builder.append_unmapped(&format!("{name} = "));
    macro_builder.append_mapped(name, offset);
}

/// The name of a named format macro argument (`name = expr`).
fn argument_name(argument: &SyntaxNode) -> Option<String> {
    let has_eq = argument
        .children_with_tokens()
        .any(|element| element.kind() == SyntaxKind::EQ.raw());
    if !has_eq {
        return None;
    }
    argument
        .children_with_tokens()
        .find_map(|element| match element {
            SyntaxElement::Token(token) if RS_IDENTIFIER_TOKENS.contains(token.kind()) => {
                Some(token.text().to_owned())
            }
            _ => None,
        })
}

#[cfg(test)]
mod tests {
    use rover_syntax::parser::create_adapted_rust_psi_builder;

    use super::*;

    fn expand(name: &str, body: &str) -> Option<String> {
        let mut builder = create_adapted_rust_psi_builder(&format!("({body})"));
        assert!(generated_parser::format_macro_argument(&mut builder, 0));
        let root = SyntaxNode::new_root(builder.build_tree(), TreeOrigin::synthetic());
        let format = RsFormatMacroArgument::cast(root)?;
        handle_format_macro(name, body, &format).map(|mapped| mapped.text)
    }

    #[test]
    fn adds_implicit_arguments() {
        assert_eq!(
            expand("format_args", r#""{x}""#).as_deref(),
            Some(r#"format_args!("{x}", x = x)"#)
        );
        assert_eq!(
            expand("format_args", r#""{x}", y"#).as_deref(),
            Some(r#"format_args!("{x}", y, x = x)"#)
        );
        assert_eq!(
            expand("format_args", r#""{x} {x}""#).as_deref(),
            Some(r#"format_args!("{x} {x}", x = x, x = x)"#)
        );
    }

    #[test]
    fn keeps_explicit_arguments() {
        assert_eq!(expand("format_args", r#""{x}", x = 1"#), None);
        assert_eq!(expand("format_args", r#""{}", 1"#), None);
        assert_eq!(expand("format_args", r#"b"{x}""#), None);
        assert_eq!(expand("format_args", "1"), None);
    }

    #[test]
    fn detects_builtin_syntax() {
        assert!(uses_builtin_syntax(
            "{($Container:ty, $($fields:expr)+ $(,)?) => { const { builtin # offset_of($Container, $($fields)+) } }}"
        ));
        assert!(uses_builtin_syntax(
            "{($e:expr) => { builtin#type_ascribe($e, u8) }}"
        ));
        assert!(!uses_builtin_syntax("{($e:expr) => { builtin($e) }}"));
        assert!(!uses_builtin_syntax("{() => { #[builtin] fn f() {} }}"));
    }
}
