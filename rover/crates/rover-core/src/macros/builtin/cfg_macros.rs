//! The configuration-dependent built-in macros `cfg!` and `cfg_select!`.

use std::ops::Range;

use rover_base::text::{TextRange, TextSize};
use rover_cargo::cargo::CfgPredicate;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsExpr, RsMacroCall};
use rover_syntax::lexer::RsLexer;

use crate::psi::element::PsiNode;
use crate::psi::ext::{RsElementExt, RsMacroCallExt, RsMacroDefinitionBase, RsNamedElement};
use crate::utils::evaluation::{CfgEvaluator, ThreeValuedLogic};

/// Whether `call` is a call of the compiler built-in macro `name`.
pub fn is_builtin_macro_call(db: &RoverDb, call: &PsiNode<RsMacroCall>, name: &str) -> bool {
    call.macro_name(db) == name
        && call.resolve_to_macro(db).is_some_and(|def| {
            def.has_rustc_builtin_macro(db) && def.name(db).as_deref() == Some(name)
        })
}

/// Evaluates the predicate of a `cfg!(...)` call with body `text`.
pub fn evaluate_cfg_macro_body(evaluator: &CfgEvaluator, text: &str) -> ThreeValuedLogic {
    let text = text.trim();
    let text = text.strip_suffix(',').unwrap_or(text);
    match CfgPredicate::parse(text) {
        Some(predicate) => evaluator.evaluate_parsed(&predicate),
        None => ThreeValuedLogic::Unknown,
    }
}

/// The value of `call` if it is a call of the built-in `cfg!` macro, evaluated against the
/// configuration of the crate containing the call.
pub fn evaluate_cfg_macro_call(db: &RoverDb, call: &PsiNode<RsMacroCall>) -> ThreeValuedLogic {
    if !is_builtin_macro_call(db, call, "cfg") {
        return ThreeValuedLogic::Unknown;
    }
    let Some(body) = call.macro_body(db) else {
        return ThreeValuedLogic::Unknown;
    };
    let crate_ = call.containing_crate(db);
    evaluate_cfg_macro_body(&CfgEvaluator::for_crate(db, &*crate_), &body)
}

/// Whether `expr` contains a `cfg!(...)` call. Its value is specific to the configuration the
/// code is analyzed with, so such expressions must not be reported or simplified as constant.
pub fn contains_cfg_macro_call(db: &RoverDb, expr: &PsiNode<RsExpr>) -> bool {
    expr.syntax(db)
        .descendants()
        .filter_map(RsMacroCall::cast)
        .any(|call| PsiNode::new(call).macro_name(db) == "cfg")
}

/// An arm `predicate => body` of a `cfg_select!` call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CfgSelectArm {
    /// `None` for the wildcard arm `_`.
    pub predicate: Option<CfgPredicate>,
    /// The range of the whole arm in the macro body, including the trailing comma.
    pub range: Range<usize>,
    /// The range of the code the arm expands to: the body without its braces.
    pub body: Range<usize>,
}

impl CfgSelectArm {
    fn evaluate(&self, evaluator: &CfgEvaluator) -> ThreeValuedLogic {
        match &self.predicate {
            Some(predicate) => evaluator.evaluate_parsed(predicate),
            None => ThreeValuedLogic::True,
        }
    }
}

/// Parses the body of `cfg_select! { predicate => { body } ... }`. A body without braces
/// extends to the next top-level comma. `None` on malformed input.
pub fn parse_cfg_select_arms(text: &str) -> Option<Vec<CfgSelectArm>> {
    let tokens: Vec<(SyntaxKind, Range<usize>)> = RsLexer::new(text)
        .map(|token| {
            let start = u32::from(token.range.start()) as usize;
            let end = u32::from(token.range.end()) as usize;
            (token.kind, start..end)
        })
        .filter(|(kind, _)| !kind.is_trivia())
        .collect();

    let mut arms = Vec::new();
    let mut pos = 0;
    while pos < tokens.len() {
        let arrow = tokens[pos..]
            .iter()
            .position(|(kind, _)| *kind == SyntaxKind::FAT_ARROW)?
            + pos;
        let predicate_tokens = &tokens[pos..arrow];
        let (first, last) = (predicate_tokens.first()?, predicate_tokens.last()?);
        let predicate = match predicate_tokens {
            [(SyntaxKind::UNDERSCORE, _)] => None,
            _ => Some(CfgPredicate::parse(&text[first.1.start..last.1.end])?),
        };

        let (body, end, next) = match tokens.get(arrow + 1)? {
            (SyntaxKind::LBRACE, open) => {
                let close = matching_brace(&tokens, arrow + 1)?;
                let body = open.end..tokens[close].1.start;
                match tokens.get(close + 1) {
                    Some((SyntaxKind::COMMA, comma)) => (body, comma.end, close + 2),
                    _ => (body, tokens[close].1.end, close + 1),
                }
            }
            (_, start) => {
                let comma = top_level_comma(&tokens, arrow + 1);
                let body_end = comma.unwrap_or(tokens.len());
                if body_end == arrow + 1 {
                    return None;
                }
                let body = start.start..tokens[body_end - 1].1.end;
                match comma {
                    Some(comma) => (body, tokens[comma].1.end, comma + 1),
                    None => (body.clone(), body.end, tokens.len()),
                }
            }
        };
        arms.push(CfgSelectArm {
            predicate,
            range: first.1.start..end,
            body,
        });
        pos = next;
    }
    Some(arms)
}

/// The arms of a `cfg_select!` call evaluated against a crate configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CfgSelection {
    /// The arm the call expands to: the first one whose predicate is not known to be false.
    pub selected: Option<usize>,
    /// The arms that are never selected: their predicate is false or an earlier arm is
    /// selected for sure.
    pub inactive: Vec<usize>,
}

pub fn select_cfg_select_arm(arms: &[CfgSelectArm], evaluator: &CfgEvaluator) -> CfgSelection {
    let mut selected = None;
    let mut inactive = Vec::new();
    let mut is_decided = false;
    for (index, arm) in arms.iter().enumerate() {
        let value = arm.evaluate(evaluator);
        if is_decided || value == ThreeValuedLogic::False {
            inactive.push(index);
            continue;
        }
        selected.get_or_insert(index);
        is_decided = value == ThreeValuedLogic::True;
    }
    CfgSelection { selected, inactive }
}

/// The ranges of the arms of `call` that are disabled in the crate containing the call, if it
/// is a call of the built-in `cfg_select!` macro.
pub fn cfg_select_inactive_ranges(db: &RoverDb, call: &PsiNode<RsMacroCall>) -> Vec<TextRange> {
    if !is_builtin_macro_call(db, call, "cfg_select") {
        return Vec::new();
    }
    let (Some(body), Some(body_range)) = (call.macro_body(db), call.body_text_range(db)) else {
        return Vec::new();
    };
    let Some(arms) = parse_cfg_select_arms(&body) else {
        return Vec::new();
    };
    let crate_ = call.containing_crate(db);
    let selection = select_cfg_select_arm(&arms, &CfgEvaluator::for_crate(db, &*crate_));
    selection
        .inactive
        .iter()
        .map(|&index| {
            let range = &arms[index].range;
            TextRange::new(
                body_range.start() + TextSize::new(range.start as u32),
                body_range.start() + TextSize::new(range.end as u32),
            )
        })
        .collect()
}

/// The index of the token closing the brace at `open`.
fn matching_brace(tokens: &[(SyntaxKind, Range<usize>)], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (index, (kind, _)) in tokens.iter().enumerate().skip(open) {
        match kind {
            SyntaxKind::LBRACE | SyntaxKind::LPAREN | SyntaxKind::LBRACK => depth += 1,
            SyntaxKind::RBRACE | SyntaxKind::RPAREN | SyntaxKind::RBRACK => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
    }
    None
}

/// The index of the first comma at or after `start` that is not nested in brackets.
pub(super) fn top_level_comma(
    tokens: &[(SyntaxKind, Range<usize>)],
    start: usize,
) -> Option<usize> {
    let mut depth = 0usize;
    for (index, (kind, _)) in tokens.iter().enumerate().skip(start) {
        match kind {
            SyntaxKind::LBRACE | SyntaxKind::LPAREN | SyntaxKind::LBRACK => depth += 1,
            SyntaxKind::RBRACE | SyntaxKind::RPAREN | SyntaxKind::RBRACK => {
                depth = depth.saturating_sub(1)
            }
            SyntaxKind::COMMA if depth == 0 => return Some(index),
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use rover_cargo::cargo::CfgOptions;
    use rover_cargo::project::workspace::PackageOrigin;
    use rustc_hash::FxHashMap;

    use super::*;

    fn evaluator() -> CfgEvaluator {
        CfgEvaluator::new(
            CfgOptions::parse(&["unix", "target_os=\"linux\""]),
            FxHashMap::default(),
            PackageOrigin::Workspace,
            true,
            ThreeValuedLogic::Unknown,
        )
    }

    fn select(body: &str) -> Option<(Option<&str>, Vec<&str>)> {
        let arms = parse_cfg_select_arms(body)?;
        let selection = select_cfg_select_arm(&arms, &evaluator());
        let selected = selection
            .selected
            .map(|index| &body[arms[index].body.clone()]);
        let inactive = selection
            .inactive
            .iter()
            .map(|&index| &body[arms[index].range.clone()])
            .collect();
        Some((selected, inactive))
    }

    #[test]
    fn selects_first_enabled_arm() {
        let body = r#"
            windows => { mod win; }
            all(unix, target_os = "linux") => { mod linux; mod unix; }
            _ => { mod other; }
        "#;
        assert_eq!(
            select(body),
            Some((
                Some(" mod linux; mod unix; "),
                vec!["windows => { mod win; }", "_ => { mod other; }"]
            ))
        );
    }

    #[test]
    fn selects_wildcard_and_expression_arms() {
        assert_eq!(
            select("windows => 1, not(unix) => 2, _ => f(1, 2)"),
            Some((Some("f(1, 2)"), vec!["windows => 1,", "not(unix) => 2,"]))
        );
        assert_eq!(select("windows => {}"), Some((None, vec!["windows => {}"])));
        assert_eq!(select("windows => "), None);
        assert_eq!(select("cfg(=) => {}"), None);
    }

    #[test]
    fn unknown_predicates_are_selected_without_disabling_later_arms() {
        assert_eq!(
            select("test => 1, unix => 2, _ => 3"),
            Some((Some("1"), vec!["_ => 3"]))
        );
    }

    #[test]
    fn evaluates_cfg_macro_body() {
        let evaluator = evaluator();
        let eval = |text| evaluate_cfg_macro_body(&evaluator, text);
        assert_eq!(eval(r#"target_os = "linux""#), ThreeValuedLogic::True);
        assert_eq!(eval("unix,"), ThreeValuedLogic::True);
        assert_eq!(
            eval("any(windows, target_os = \"macos\")"),
            ThreeValuedLogic::False
        );
        assert_eq!(eval("test"), ThreeValuedLogic::Unknown);
        assert_eq!(eval("all(unix"), ThreeValuedLogic::Unknown);
    }
}
