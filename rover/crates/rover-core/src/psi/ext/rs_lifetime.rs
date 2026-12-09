//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsLifetime.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsLifetime;
use rover_syntax::names_validator::RsNamesValidator;
use rover_syntax::red::SyntaxToken;
use smol_str::SmolStr;

use crate::psi::element::PsiNode;
use crate::psi::ext::{
    PsiElementPsiNodeExt, RsMandatoryReferenceElement, RsReferenceElement, RsReferenceElementBase,
};
use crate::resolve::ref_::RsReference;
use crate::resolve::ref_::rs_lifetime_reference_impl::RsLifetimeReferenceImpl;

impl RsReferenceElementBase for PsiNode<RsLifetime> {
    /// The quote identifier.
    fn reference_name_element(&self, db: &RoverDb) -> Option<SyntaxToken> {
        self.syntax_node(db).quote_identifier()
    }

    /// The name, from the stub when available.
    fn reference_name(&self, db: &RoverDb) -> Option<SmolStr> {
        if let Some(name) = self.green_stub(db).and_then(|stub| stub.name.clone()) {
            return Some(name);
        }
        Some(SmolStr::new(self.reference_name_element(db)?.text()))
    }
}

impl RsReferenceElement for PsiNode<RsLifetime> {
    type Reference = dyn RsReference;

    fn reference(&self, _db: &RoverDb) -> Option<Box<dyn RsReference>> {
        Some(Box::new(RsLifetimeReferenceImpl::new(self.clone())))
    }
}

impl RsMandatoryReferenceElement for PsiNode<RsLifetime> {}

pub trait RsLifetimeExt {
    /// Whether the lifetime is a reserved one, like `'static` or `'_`.
    fn is_predefined(&self, db: &RoverDb) -> bool;
}

impl RsLifetimeExt for PsiNode<RsLifetime> {
    fn is_predefined(&self, db: &RoverDb) -> bool {
        self.reference_name(db)
            .is_some_and(|name| RsNamesValidator::RESERVED_LIFETIME_NAMES.contains(&name.as_str()))
    }
}

/// The meaning of a lifetime: a lifetime parameter, `'static`, `'_` or no lifetime at all.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum LifetimeName {
    Parameter(SmolStr),
    Implicit,
    Underscore,
    Static,
}

impl LifetimeName {
    /// Whether the lifetime is left for inference: implicit or `'_`.
    pub fn is_elided(&self) -> bool {
        matches!(self, LifetimeName::Implicit | LifetimeName::Underscore)
    }
}

/// Extensions of optional lifetimes: no lifetime means an implicit one.
pub trait RsLifetimeOptionExt {
    fn typed_name(&self, db: &RoverDb) -> LifetimeName;

    fn is_elided(&self, db: &RoverDb) -> bool {
        self.typed_name(db).is_elided()
    }
}

impl RsLifetimeOptionExt for Option<PsiNode<RsLifetime>> {
    fn typed_name(&self, db: &RoverDb) -> LifetimeName {
        let Some(lifetime) = self else {
            return LifetimeName::Implicit;
        };
        match lifetime.reference_name(db) {
            None => LifetimeName::Implicit,
            Some(name) if name == "'_" => LifetimeName::Underscore,
            Some(name) if name == "'static" => LifetimeName::Static,
            Some(name) => LifetimeName::Parameter(name),
        }
    }
}
