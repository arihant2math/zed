//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/Namespace.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsUseSpeck;

use crate::crate_::CrateRef;
use crate::psi::element::{AnyRsNamedElement, PsiNode, StubRef};
use crate::psi::ext::RsReferenceElement;
use crate::psi::ext::rs_function::{IS_PROC_MACRO_DEF_PROP, RsFunctionExt};
use crate::resolve::scope_entry::Namespaces;
use crate::stubs::stub_implementations::{RsStubNode, RsStubPayload};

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
        match self {
            AnyRsNamedElement::File(_)
            | AnyRsNamedElement::ModItem(_)
            | AnyRsNamedElement::ModDeclItem(_)
            | AnyRsNamedElement::EnumItem(_)
            | AnyRsNamedElement::TraitItem(_)
            | AnyRsNamedElement::TypeParameter(_)
            | AnyRsNamedElement::TypeAlias(_) => TYPES,

            AnyRsNamedElement::PatBinding(_)
            | AnyRsNamedElement::ConstParameter(_)
            | AnyRsNamedElement::Constant(_) => VALUES,
            AnyRsNamedElement::Function(function) => {
                if function.is_proc_macro_def(db) {
                    MACROS
                } else {
                    VALUES
                }
            }

            AnyRsNamedElement::EnumVariant(_) => ENUM_VARIANT_NS,

            AnyRsNamedElement::StructItem(item) => {
                if item.block_fields(db).is_none() {
                    TYPES_N_VALUES
                } else {
                    TYPES
                }
            }

            AnyRsNamedElement::LifetimeParameter(_) => LIFETIMES,

            AnyRsNamedElement::Macro(_) | AnyRsNamedElement::Macro2(_) => MACROS,

            _ => TYPES_N_VALUES,
        }
    }
}

pub trait NamespaceStubElementExt {
    /// The namespaces of the element the stub belongs to; `crate_` is needed to tell whether a
    /// function is a procedural macro definition.
    fn get_namespaces(&self, db: &RoverDb, crate_: &CrateRef) -> Namespaces;
}

impl NamespaceStubElementExt for StubRef {
    fn get_namespaces(&self, db: &RoverDb, crate_: &CrateRef) -> Namespaces {
        let Some(stub) = RsStubNode::new(self.tree(), self.id()) else {
            return TYPES_N_VALUES;
        };
        match stub.payload() {
            RsStubPayload::ModItem(_)
            | RsStubPayload::ModDeclItem(_)
            | RsStubPayload::EnumItem(_)
            | RsStubPayload::TraitItem(_)
            | RsStubPayload::TypeParameter(_)
            | RsStubPayload::TypeAlias(_) => TYPES,

            RsStubPayload::Constant(_) => VALUES,
            RsStubPayload::Function(_) => {
                if IS_PROC_MACRO_DEF_PROP.get_by_stub(db, stub, Some(crate_)) {
                    MACROS
                } else {
                    VALUES
                }
            }

            RsStubPayload::EnumVariant(_) => ENUM_VARIANT_NS,

            RsStubPayload::StructItem(_) => {
                if stub.block_fields().is_none() {
                    TYPES_N_VALUES
                } else {
                    TYPES
                }
            }

            RsStubPayload::LifetimeParameter(_) => LIFETIMES,

            RsStubPayload::Macro(_) | RsStubPayload::Macro2(_) => MACROS,

            _ => TYPES_N_VALUES,
        }
    }
}

pub trait NamespaceRsUseSpeckExt {
    /// The namespaces of the visible items the path of the use speck resolves to.
    fn namespaces(&self, db: &RoverDb) -> Namespaces;
}

impl NamespaceRsUseSpeckExt for PsiNode<RsUseSpeck> {
    fn namespaces(&self, db: &RoverDb) -> Namespaces {
        let Some(reference) = self.path(db).and_then(|path| path.reference(db)) else {
            return Namespaces::empty();
        };
        reference
            .multi_resolve_if_visible(db)
            .iter()
            .filter_map(|element| element.cast::<AnyRsNamedElement>())
            .fold(Namespaces::empty(), |acc, named| acc | named.namespaces(db))
    }
}
