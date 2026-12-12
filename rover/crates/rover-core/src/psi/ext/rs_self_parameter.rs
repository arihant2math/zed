//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsSelfParameter.kt

use rover_base::icons::{RsIcon, RsIcons};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsFunction, RsSelfParameter};

use crate::psi::element::{PsiElement, PsiNode};
use crate::psi::ext::PsiElementPsiNodeExt;
use crate::types::ty::Mutability;

pub trait RsSelfParameterExt {
    fn mutability(&self, db: &RoverDb) -> Mutability;

    /// `&self` or `&mut self`
    fn is_ref(&self, db: &RoverDb) -> bool;

    /// `self: Type`
    fn is_explicit_type(&self, db: &RoverDb) -> bool;

    fn parent_function(&self, db: &RoverDb) -> PsiNode<RsFunction>;

    fn icon(&self, db: &RoverDb, flags: u32) -> RsIcon;
}

impl RsSelfParameterExt for PsiNode<RsSelfParameter> {
    fn mutability(&self, db: &RoverDb) -> Mutability {
        Mutability::value_of(match self.green_stub(db) {
            Some(stub) => stub.is_mut(),
            None => self.syntax_node(db).mut_().is_some(),
        })
    }

    fn is_ref(&self, db: &RoverDb) -> bool {
        match self.green_stub(db) {
            Some(stub) => stub.is_ref(),
            None => self.syntax_node(db).and().is_some(),
        }
    }

    fn is_explicit_type(&self, db: &RoverDb) -> bool {
        match self.green_stub(db) {
            Some(stub) => stub.is_explicit_type(),
            None => self.syntax_node(db).colon().is_some(),
        }
    }

    fn parent_function(&self, db: &RoverDb) -> PsiNode<RsFunction> {
        self.ancestor_strict(db)
            .expect("invariant: a self parameter is inside a function")
    }

    fn icon(&self, _db: &RoverDb, _flags: u32) -> RsIcon {
        RsIcons::ARGUMENT
    }
}
