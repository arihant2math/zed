//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsGenericParameter.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsConstParameter, RsLifetimeParameter, RsTypeParameter};
use rover_syntax::red::SyntaxToken;
use rover_syntax::syntax_editor::SyntaxEditor;
use smol_str::SmolStr;

use crate::psi::element::PsiNode;
use crate::psi::ext::{RsNameIdentifierOwner, RsNamedElement};

/// A lifetime, type or const parameter.
pub trait RsGenericParameter: RsNameIdentifierOwner {}

any_rs_enum! {
    $ dispatch_generic_parameter;
    /// An IntelliJ-Rust `RsGenericParameter`.
    AnyRsGenericParameter {
        LifetimeParameter(RsLifetimeParameter) = LIFETIME_PARAMETER,
        TypeParameter(RsTypeParameter) = TYPE_PARAMETER,
        ConstParameter(RsConstParameter) = CONST_PARAMETER,
    }
}

impl RsGenericParameter for PsiNode<RsLifetimeParameter> {}

impl RsGenericParameter for PsiNode<RsTypeParameter> {}

impl RsGenericParameter for PsiNode<RsConstParameter> {}

impl RsNamedElement for AnyRsGenericParameter {
    fn name(&self, db: &RoverDb) -> Option<SmolStr> {
        dispatch_generic_parameter!(self, |it| it.name(db))
    }

    fn set_name(&self, db: &RoverDb, editor: &mut SyntaxEditor, name: &str) {
        dispatch_generic_parameter!(self, |it| it.set_name(db, editor, name))
    }
}

impl RsNameIdentifierOwner for AnyRsGenericParameter {
    fn name_identifier(&self, db: &RoverDb) -> Option<SyntaxToken> {
        dispatch_generic_parameter!(self, |it| it.name_identifier(db))
    }
}

impl RsGenericParameter for AnyRsGenericParameter {}
