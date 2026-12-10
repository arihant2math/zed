//! References of identifiers captured by format strings (`println!("{count:?}")`).

use rover_base::text::{TextRange, TextSize};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsExpr, RsLitExpr};
use rover_syntax::names_validator::is_valid_rust_variable_identifier;
use rover_syntax::red::SyntaxToken;
use rover_syntax::syntax_editor::SyntaxEditor;
use smol_str::SmolStr;

use crate::macros::builtin::format_parser::{format_captures, resolve_format_capture};
use crate::psi::element::{AnyRsElement, PsiNode};
use crate::psi::rs_psi_factory::RsPsiFactory;
use crate::resolve::ref_::rs_reference::RsReference;

/// A reference from an identifier captured by the format string literal of a format macro
/// call to the value it names, e.g. from `count` in `panic!("empty: {count:?}")` to the
/// variable `count`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsFormatCaptureReference {
    element: PsiNode<RsLitExpr>,
    name: SmolStr,
    range_in_element: TextRange,
}

impl RsFormatCaptureReference {
    /// The references of the identifiers captured by the format string `literal`.
    pub fn of_literal(db: &RoverDb, literal: &PsiNode<RsLitExpr>) -> Vec<RsFormatCaptureReference> {
        let start = literal.text_range().start();
        format_captures(db, literal)
            .into_iter()
            .filter_map(|capture| {
                Some(RsFormatCaptureReference {
                    element: literal.clone(),
                    range_in_element: capture.range.checked_sub(start)?,
                    name: capture.name,
                })
            })
            .collect()
    }

    /// The reference of the captured identifier around `offset` of the string literal
    /// `token`.
    pub fn at_offset(
        db: &RoverDb,
        token: &SyntaxToken,
        offset: TextSize,
    ) -> Option<RsFormatCaptureReference> {
        let literal = PsiNode::new(token.parent().and_then(RsLitExpr::cast)?);
        let start = literal.text_range().start();
        RsFormatCaptureReference::of_literal(db, &literal)
            .into_iter()
            .find(|reference| (reference.range_in_element + start).contains_inclusive(offset))
    }

    pub fn literal(&self) -> &PsiNode<RsLitExpr> {
        &self.element
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// The range of the captured identifier in the tree of the literal.
    pub fn absolute_range(&self) -> TextRange {
        self.range_in_element + self.element.text_range().start()
    }
}

impl RsReference for RsFormatCaptureReference {
    fn element(&self) -> AnyRsElement {
        self.element.clone().into()
    }

    fn multi_resolve(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        resolve_format_capture(db, &self.element, &self.name)
            .into_iter()
            .collect()
    }

    fn range_in_element(&self, _db: &RoverDb) -> TextRange {
        self.range_in_element
    }

    fn is_reference_to(&self, db: &RoverDb, element: &AnyRsElement) -> bool {
        self.multi_resolve(db).contains(element)
    }

    /// Replaces the literal by one in which the identifiers captured under the old name are
    /// renamed: all of them resolve to the same value. Format strings can't capture raw
    /// identifiers, so the reference is not renamed to a keyword.
    fn handle_element_rename(&self, db: &RoverDb, editor: &mut SyntaxEditor, new_name: &str) {
        if !is_valid_rust_variable_identifier(new_name) {
            return;
        }
        let syntax = self.element.syntax(db);
        let Some(token) = syntax.first_token() else {
            return;
        };
        let token_start = token.text_range().start();
        let mut text = token.text().to_owned();
        let mut ranges: Vec<TextRange> = RsFormatCaptureReference::of_literal(db, &self.element)
            .into_iter()
            .filter(|reference| reference.name == self.name)
            .filter_map(|reference| reference.absolute_range().checked_sub(token_start))
            .collect();
        ranges.sort_by_key(|range| std::cmp::Reverse(range.start()));
        for range in ranges {
            text.replace_range(std::ops::Range::<usize>::from(range), new_name);
        }
        let RsExpr::LitExpr(new_literal) = RsPsiFactory::new().create_expression(&text) else {
            return;
        };
        if let Some(new_token) = new_literal.syntax().first_token() {
            editor.replace(token, new_token);
        }
    }
}
