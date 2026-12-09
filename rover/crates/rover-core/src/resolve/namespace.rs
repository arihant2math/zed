//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/Namespace.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsUseSpeck;

use crate::crate_::CrateRef;
use crate::psi::element::{AnyRsNamedElement, PsiNode, StubRef};
use crate::resolve::scope_entry::Namespaces;

pub const TYPES: Namespaces = Namespaces::TYPES;
pub const VALUES: Namespaces = Namespaces::VALUES;
pub const LIFETIMES: Namespaces = Namespaces::LIFETIMES;
pub const MACROS: Namespaces = Namespaces::MACROS;
pub const TYPES_N_VALUES: Namespaces = Namespaces::TYPES_N_VALUES;
pub const TYPES_N_VALUES_N_MACROS: Namespaces = Namespaces::TYPES_N_VALUES_N_MACROS;

/// See <https://rust-lang.github.io/rfcs/0234-variants-namespace.html>
pub const ENUM_VARIANT_NS: Namespaces = TYPES_N_VALUES;

pub trait NamespaceRsNamedElementExt {
    /// The namespaces the element is declared in.
    fn namespaces(&self, db: &RoverDb) -> Namespaces;
}

impl NamespaceRsNamedElementExt for AnyRsNamedElement {
    fn namespaces(&self, db: &RoverDb) -> Namespaces {
        todo!()
    }
}

pub trait NamespaceStubElementExt {
    /// The namespaces of the element the stub belongs to; `crate_` is needed to tell whether a
    /// function is a procedural macro definition.
    fn get_namespaces(&self, db: &RoverDb, crate_: &CrateRef) -> Namespaces;
}

impl NamespaceStubElementExt for StubRef {
    fn get_namespaces(&self, db: &RoverDb, crate_: &CrateRef) -> Namespaces {
        todo!()
    }
}

pub trait NamespaceRsUseSpeckExt {
    /// The namespaces of the visible items the path of the use speck resolves to.
    fn namespaces(&self, db: &RoverDb) -> Namespaces;
}

impl NamespaceRsUseSpeckExt for PsiNode<RsUseSpeck> {
    fn namespaces(&self, db: &RoverDb) -> Namespaces {
        todo!()
    }
}
