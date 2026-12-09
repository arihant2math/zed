//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/thir/ThirParam.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsSelfParameter;

use crate::mir::schemas::MirSpan;
use crate::psi::element::PsiNode;
use crate::thir::ThirPat;
use crate::types::ty::Ty;

#[derive(Debug, Clone)]
pub struct ThirParam {
    pub pat: Option<ThirPat>,
    pub ty: Ty,
    pub ty_span: Option<MirSpan>,
    pub self_kind: Option<ImplicitSelfKind>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ImplicitSelfKind {
    /// Represents a `fn x(self);`
    Immutable,
    /// Represents a `fn x(mut self);`
    Mutable,
    /// Represents a `fn x(&self);`
    ImmutableReference,
    /// Represents a `fn x(&mut self);`
    MutableReference,
    /// Represents when a function does not have a self argument or when a function has a
    /// `self: X` argument.
    None,
}

impl ImplicitSelfKind {
    pub fn has_implicit_self(self) -> bool {
        self != ImplicitSelfKind::None
    }

    pub fn from(db: &RoverDb, self_: &PsiNode<RsSelfParameter>) -> ImplicitSelfKind {
        let node = self_.syntax_node(db);
        if node.colon().is_some() {
            return ImplicitSelfKind::None;
        }
        match (node.and().is_some(), node.mut_().is_some()) {
            (true, true) => ImplicitSelfKind::MutableReference,
            (true, false) => ImplicitSelfKind::ImmutableReference,
            (false, true) => ImplicitSelfKind::Mutable,
            (false, false) => ImplicitSelfKind::Immutable,
        }
    }
}
