//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsConstant.kt

use rover_base::icons::{RsIcon, RsIcons};
use rover_db::RoverDb;
use rover_syntax::ast_traits::support;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsConstant;
use rover_syntax::red::SyntaxToken;

use crate::psi::element::PsiNode;
use crate::psi::ext::{
    PsiElementPsiNodeExt, RsAbstractable, RsAbstractableExt, RsAbstractableOwner,
    RsVisibilityRsVisibilityOwnerExt,
};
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
        let base_icon = match self.constant_kind(db) {
            RsConstantKind::Const => {
                let owner = if allow_name_resolution {
                    self.owner(db)
                } else {
                    self.owner_by_syntax_only(db)
                };
                let icon = match &owner {
                    RsAbstractableOwner::Trait(_) if self.is_abstract(db) => {
                        RsIcons::ABSTRACT_ASSOC_CONSTANT
                    }
                    RsAbstractableOwner::Trait(_) | RsAbstractableOwner::Impl { .. } => {
                        RsIcons::ASSOC_CONSTANT
                    }
                    _ => RsIcons::CONSTANT,
                };
                if owner.is_impl_or_trait() && !owner.is_inherent_impl() {
                    return icon;
                }
                icon
            }
            RsConstantKind::MutStatic => RsIcons::MUT_STATIC,
            RsConstantKind::Static => RsIcons::STATIC,
        };
        self.icon_with_visibility(db, flags, base_icon)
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

    /// The contextual `safe` keyword of a static of an `unsafe extern` block.
    fn safe(&self, db: &RoverDb) -> Option<SyntaxToken>;

    /// The `unsafe` keyword of a static of an `unsafe extern` block.
    fn unsafe_(&self, db: &RoverDb) -> Option<SyntaxToken>;

    /// Whether the item is declared `safe static`.
    fn is_safe(&self, db: &RoverDb) -> bool;

    fn mutability(&self, db: &RoverDb) -> Mutability {
        Mutability::value_of(self.is_mut(db))
    }

    /// The name identifier, or the underscore of `const _: T = ...;`.
    fn name_like_element(&self, db: &RoverDb) -> SyntaxToken;
}

impl RsConstantExt for PsiNode<RsConstant> {
    fn is_mut(&self, db: &RoverDb) -> bool {
        match self.green_stub(db) {
            Some(stub) => stub.is_mut(),
            None => self.syntax_node(db).mut_().is_some(),
        }
    }

    fn is_const(&self, db: &RoverDb) -> bool {
        match self.green_stub(db) {
            Some(stub) => stub.is_const(),
            None => self.syntax_node(db).const_().is_some(),
        }
    }

    fn default(&self, db: &RoverDb) -> Option<SyntaxToken> {
        support::token(&self.syntax(db), SyntaxKind::DEFAULT.raw())
    }

    fn safe(&self, db: &RoverDb) -> Option<SyntaxToken> {
        support::token(&self.syntax(db), SyntaxKind::SAFE.raw())
    }

    fn unsafe_(&self, db: &RoverDb) -> Option<SyntaxToken> {
        support::token(&self.syntax(db), SyntaxKind::UNSAFE.raw())
    }

    fn is_safe(&self, db: &RoverDb) -> bool {
        match self.green_stub(db) {
            Some(stub) => stub.is_safe(),
            None => self.safe(db).is_some(),
        }
    }

    fn name_like_element(&self, db: &RoverDb) -> SyntaxToken {
        let constant = self.syntax_node(db);
        constant
            .identifier()
            .or_else(|| constant.underscore())
            .expect("invariant: a constant has a name or an underscore")
    }
}
