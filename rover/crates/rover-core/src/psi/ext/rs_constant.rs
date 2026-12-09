//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsConstant.kt

use rover_base::icons::RsIcon;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsConstant;
use rover_syntax::red::SyntaxToken;

use crate::psi::element::PsiNode;
use crate::psi::ext::RsAbstractable;
use crate::types::ty::Mutability;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RsConstantKind {
    Static,
    MutStatic,
    Const,
}

impl RsAbstractable for PsiNode<RsConstant> {
    /// A constant without a value is abstract.
    fn is_abstract(&self, db: &RoverDb) -> bool {
        self.expr(db).is_none()
    }

    fn icon(&self, db: &RoverDb, flags: u32, allow_name_resolution: bool) -> RsIcon {
        todo!()
    }
}

pub trait RsConstantExt {
    /// Whether the item is a `static mut`.
    fn is_mut(&self, db: &RoverDb) -> bool;

    /// Whether the item is a `const`, not a `static`.
    fn is_const(&self, db: &RoverDb) -> bool;

    /// Whether the item is a constant, a static or a mutable static, IntelliJ-Rust's
    /// `RsConstant.kind`.
    fn constant_kind(&self, db: &RoverDb) -> RsConstantKind {
        if self.is_mut(db) {
            RsConstantKind::MutStatic
        } else if self.is_const(db) {
            RsConstantKind::Const
        } else {
            RsConstantKind::Static
        }
    }

    /// The `default` keyword.
    fn default(&self, db: &RoverDb) -> Option<SyntaxToken>;

    fn mutability(&self, db: &RoverDb) -> Mutability {
        Mutability::value_of(self.is_mut(db))
    }

    /// The name identifier, or the underscore of `const _: T = ...;`.
    fn name_like_element(&self, db: &RoverDb) -> SyntaxToken;
}

impl RsConstantExt for PsiNode<RsConstant> {
    fn is_mut(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn is_const(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn default(&self, db: &RoverDb) -> Option<SyntaxToken> {
        todo!()
    }

    fn name_like_element(&self, db: &RoverDb) -> SyntaxToken {
        todo!()
    }
}
