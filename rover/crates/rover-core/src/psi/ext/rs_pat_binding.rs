//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsPatBinding.kt

use rover_base::icons::{RsIcon, RsIcons};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsPat, RsPatBinding};
use rover_syntax::red::SyntaxToken;
use smol_str::SmolStr;

use crate::psi::element::{FromPsiNode, PsiElement, PsiNode};
use crate::psi::ext::{
    RsElementExt, RsMandatoryReferenceElement, RsNameIdentifierOwner, RsNamedElement,
    RsReferenceElement, RsReferenceElementBase,
};
use crate::resolve::ref_::{RsPatBindingReferenceImpl, RsReference};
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
        self.name_identifier(db)
    }

    fn reference_name(&self, db: &RoverDb) -> Option<SmolStr> {
        self.name(db)
    }
}

impl RsReferenceElement for PsiNode<RsPatBinding> {
    type Reference = dyn RsReference;

    fn reference(&self, _db: &RoverDb) -> Option<Box<dyn RsReference>> {
        Some(Box::new(RsPatBindingReferenceImpl::new(self.clone())))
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
        self.parent(db)
            .and_then(|parent| parent.parent(db))
            .is_some_and(|grandparent| grandparent.kind() == SyntaxKind::VALUE_PARAMETER)
    }

    fn binding_kind(&self, db: &RoverDb) -> RsBindingModeKind {
        let binding_mode = self.syntax_node(db).binding_mode();
        let is_ref = binding_mode.as_ref().is_some_and(|it| it.ref_().is_some());
        let mutability = Mutability::value_of(binding_mode.is_some_and(|it| it.mut_().is_some()));
        if is_ref {
            RsBindingModeKind::BindByReference(mutability)
        } else {
            RsBindingModeKind::BindByValue(mutability)
        }
    }

    fn top_level_pattern(&self, db: &RoverDb) -> PsiNode<RsPat> {
        self.ancestors(db)
            .skip_while(|it| {
                matches!(it.kind(), SyntaxKind::PAT_FIELD) || RsPat::can_cast(it.raw_kind())
            })
            .filter_map(PsiNode::<RsPat>::from_psi_node)
            .last()
            .expect("invariant: a binding is inside a pattern")
    }

    fn is_reference_to_constant(&self, db: &RoverDb) -> bool {
        RsPatBindingReferenceImpl::new(self.clone())
            .resolve(db)
            .is_some_and(|resolved| resolved.is_constant_like(db))
    }

    fn icon(&self, db: &RoverDb, _flags: u32) -> RsIcon {
        let is_mut = self.mutability(db).is_mut();
        match (self.is_arg(db), is_mut) {
            (true, true) => RsIcons::MUT_ARGUMENT,
            (true, false) => RsIcons::ARGUMENT,
            (false, true) => RsIcons::MUT_BINDING,
            (false, false) => RsIcons::BINDING,
        }
    }
}
