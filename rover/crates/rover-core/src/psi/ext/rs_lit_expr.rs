//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsLitExpr.kt

use rover_base::text::TextSize;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsLitExpr;
use rover_syntax::green::{GreenNode, GreenToken};
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::token_type::RS_ALL_STRING_LITERALS;

use crate::injected::{ElementManipulator as _, RsStringLiteralManipulator};
use crate::psi::element::PsiNode;
use crate::stubs::stub_implementations::{RsStubLiteralKind, RsStubPayload};

pub trait RsLitExprExt {
    /// The kind and value of the literal, from the stub when available.
    fn stub_kind(&self, db: &RoverDb) -> Option<RsStubLiteralKind>;

    fn boolean_value(&self, db: &RoverDb) -> Option<bool> {
        match self.stub_kind(db)? {
            RsStubLiteralKind::Boolean(value) => Some(value),
            _ => None,
        }
    }

    fn integer_value(&self, db: &RoverDb) -> Option<i64> {
        match self.stub_kind(db)? {
            RsStubLiteralKind::Integer { value, .. } => value,
            _ => None,
        }
    }

    fn float_value(&self, db: &RoverDb) -> Option<f64> {
        match self.stub_kind(db)? {
            RsStubLiteralKind::Float { value, .. } => value,
            _ => None,
        }
    }

    fn char_value(&self, db: &RoverDb) -> Option<String> {
        match self.stub_kind(db)? {
            RsStubLiteralKind::Char { value, .. } => value.map(String::from),
            _ => None,
        }
    }

    fn string_value(&self, db: &RoverDb) -> Option<String> {
        match self.stub_kind(db)? {
            RsStubLiteralKind::String { value, .. } => value.map(String::from),
            _ => None,
        }
    }

    /// Whether a language can be injected into the literal: it is a string literal.
    fn is_valid_host(&self, db: &RoverDb) -> bool;

    /// Replaces the text of the literal token by `text`.
    fn update_text(&self, db: &RoverDb, editor: &mut SyntaxEditor, text: &str);

    /// Whether `offset` is inside the value of the literal.
    fn contains_offset(&self, db: &RoverDb, offset: TextSize) -> bool;
}

impl RsLitExprExt for PsiNode<RsLitExpr> {
    fn stub_kind(&self, db: &RoverDb) -> Option<RsStubLiteralKind> {
        if let Some(stub) = self.stub(db)
            && let Some(RsStubPayload::LitExpr(stub)) = stub.payload::<RsStubPayload>()
        {
            return stub.kind.clone();
        }
        RsStubLiteralKind::of_lit_expr(&self.syntax(db))
    }

    fn is_valid_host(&self, db: &RoverDb) -> bool {
        self.syntax(db)
            .children_with_tokens()
            .any(|child| RS_ALL_STRING_LITERALS.contains(child.kind()))
    }

    fn update_text(&self, db: &RoverDb, editor: &mut SyntaxEditor, text: &str) {
        let Some(value) = self.syntax(db).first_child_or_token() else {
            return;
        };
        let SyntaxElement::Token(value) = value else {
            debug_assert!(false, "the first child of a literal is a leaf");
            return;
        };
        let green = GreenNode::new(
            self.raw_kind(),
            [GreenToken::new(value.kind(), text).into()],
        );
        let Some(new_value) = SyntaxNode::new_detached(green).first_token() else {
            return;
        };
        editor.replace(value, new_value);
    }

    fn contains_offset(&self, db: &RoverDb, offset: TextSize) -> bool {
        RsStringLiteralManipulator
            .get_range_in_element(db, self)
            .shift_right(self.text_range().start())
            .contains_inclusive(offset)
    }
}
