//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsLitExpr.kt

use rover_base::text::TextSize;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsLitExpr;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::psi::element::PsiNode;
use crate::stubs::stub_implementations::RsStubLiteralKind;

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
        todo!()
    }

    fn is_valid_host(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn update_text(&self, db: &RoverDb, editor: &mut SyntaxEditor, text: &str) {
        todo!()
    }

    fn contains_offset(&self, db: &RoverDb, offset: TextSize) -> bool {
        todo!()
    }
}
