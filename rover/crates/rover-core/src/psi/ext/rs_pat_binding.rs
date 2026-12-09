//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsPatBinding.kt

use rover_base::icons::RsIcon;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsPat, RsPatBinding};
use rover_syntax::red::SyntaxToken;
use smol_str::SmolStr;

use crate::psi::element::PsiNode;
use crate::psi::ext::{RsMandatoryReferenceElement, RsReferenceElement, RsReferenceElementBase};
use crate::resolve::ref_::RsReference;
use crate::types::ty::Mutability;

/// How a binding binds the matched value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RsBindingModeKind {
    BindByReference(Mutability),
    BindByValue(Mutability),
}

/// A binding is both a named element and a reference element: `None` in `None => {}` refers
/// to a variant, `Nope` in `Nope => {}` declares a binding.
impl RsReferenceElementBase for PsiNode<RsPatBinding> {
    /// The name identifier.
    fn reference_name_element(&self, db: &RoverDb) -> Option<SyntaxToken> {
        todo!()
    }

    fn reference_name(&self, db: &RoverDb) -> Option<SmolStr> {
        todo!()
    }
}

impl RsReferenceElement for PsiNode<RsPatBinding> {
    type Reference = dyn RsReference;

    fn reference(&self, db: &RoverDb) -> Option<Box<dyn RsReference>> {
        todo!()
    }
}

impl RsMandatoryReferenceElement for PsiNode<RsPatBinding> {}

pub trait RsPatBindingExt {
    /// The mutability of the bound variable: that of a by-value binding, immutable for a
    /// by-reference one.
    fn mutability(&self, db: &RoverDb) -> Mutability {
        match self.binding_kind(db) {
            RsBindingModeKind::BindByValue(mutability) => mutability,
            RsBindingModeKind::BindByReference(_) => Mutability::Immutable,
        }
    }

    /// Whether the binding is a function parameter.
    fn is_arg(&self, db: &RoverDb) -> bool;

    /// The binding mode, IntelliJ-Rust's `RsPatBinding.kind`.
    fn binding_kind(&self, db: &RoverDb) -> RsBindingModeKind;

    /// The outermost pattern the binding is part of.
    fn top_level_pattern(&self, db: &RoverDb) -> PsiNode<RsPat>;

    /// Whether the binding refers to a constant-like element.
    fn is_reference_to_constant(&self, db: &RoverDb) -> bool;

    fn icon(&self, db: &RoverDb, flags: u32) -> RsIcon;
}

impl RsPatBindingExt for PsiNode<RsPatBinding> {
    fn is_arg(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn binding_kind(&self, db: &RoverDb) -> RsBindingModeKind {
        todo!()
    }

    fn top_level_pattern(&self, db: &RoverDb) -> PsiNode<RsPat> {
        todo!()
    }

    fn is_reference_to_constant(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn icon(&self, db: &RoverDb, flags: u32) -> RsIcon {
        todo!()
    }
}
