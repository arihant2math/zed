//! Scope entries: the named elements visible in some code scope, as reported to resolve
//! processors.

use std::fmt;
use std::sync::Arc;

use bitflags::bitflags;
use rover_db::RoverDb;
use smol_str::SmolStr;

use crate::psi::element::AnyRsElement;
use crate::types::substitution::{EMPTY_SUBSTITUTION, Substitution};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Namespace {
    Types,
    Values,
    Lifetimes,
    Macros,
}

impl Namespace {
    pub const ALL: [Namespace; 4] = [
        Namespace::Types,
        Namespace::Values,
        Namespace::Lifetimes,
        Namespace::Macros,
    ];

    pub fn item_name(self) -> &'static str {
        match self {
            Namespace::Types => "type",
            Namespace::Values => "value",
            Namespace::Lifetimes => "lifetime",
            Namespace::Macros => "macro",
        }
    }
}

bitflags! {
    /// A set of [`Namespace`]s (IntelliJ-Rust `Set<Namespace>`).
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
    pub struct Namespaces: u8 {
        const TYPES = 1;
        const VALUES = 2;
        const LIFETIMES = 4;
        const MACROS = 8;
        const TYPES_N_VALUES = Self::TYPES.bits() | Self::VALUES.bits();
        const TYPES_N_VALUES_N_MACROS = Self::TYPES_N_VALUES.bits() | Self::MACROS.bits();
    }
}

impl Namespaces {
    pub fn contains_ns(self, namespace: Namespace) -> bool {
        self.contains(Namespaces::from(namespace))
    }

    pub fn namespaces(self) -> impl Iterator<Item = Namespace> {
        Namespace::ALL
            .into_iter()
            .filter(move |&ns| self.contains_ns(ns))
    }
}

impl From<Namespace> for Namespaces {
    fn from(namespace: Namespace) -> Namespaces {
        match namespace {
            Namespace::Types => Namespaces::TYPES,
            Namespace::Values => Namespaces::VALUES,
            Namespace::Lifetimes => Namespaces::LIFETIMES,
            Namespace::Macros => Namespaces::MACROS,
        }
    }
}

impl FromIterator<Namespace> for Namespaces {
    fn from_iter<I: IntoIterator<Item = Namespace>>(iter: I) -> Namespaces {
        iter.into_iter()
            .fold(Namespaces::empty(), |acc, ns| acc | Namespaces::from(ns))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VisibilityStatus {
    Visible,
    Invisible,
    CfgDisabled,
}

/// Checks whether an item is visible from the given element (usually an `RsPath`), i.e. from
/// the containing module of that element.
pub type VisibilityCheck = dyn Fn(&RoverDb, &AnyRsElement) -> VisibilityStatus + Send + Sync;

#[derive(Clone)]
pub struct VisibilityFilter(pub Arc<VisibilityCheck>);

impl VisibilityFilter {
    pub fn new(
        filter: impl Fn(&RoverDb, &AnyRsElement) -> VisibilityStatus + Send + Sync + 'static,
    ) -> VisibilityFilter {
        VisibilityFilter(Arc::new(filter))
    }

    pub fn check(&self, db: &RoverDb, context: &AnyRsElement) -> VisibilityStatus {
        (self.0)(db, context)
    }
}

impl fmt::Debug for VisibilityFilter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("VisibilityFilter")
    }
}

/// An element visible in some code scope. Entries have their own [`ScopeEntry::name`] because
/// of aliases (`use foo as bar`).
pub trait ScopeEntry {
    fn name(&self) -> &str;

    fn element(&self) -> AnyRsElement;

    fn namespaces(&self) -> Namespaces;

    fn subst(&self) -> &Substitution {
        &EMPTY_SUBSTITUTION
    }

    fn do_copy_with_ns(&self, namespaces: Namespaces) -> Self
    where
        Self: Sized;

    fn get_visibility_status_from(
        &self,
        _db: &RoverDb,
        _context: &AnyRsElement,
    ) -> VisibilityStatus {
        VisibilityStatus::Visible
    }

    fn is_visible_from(&self, db: &RoverDb, context: &AnyRsElement) -> bool {
        self.get_visibility_status_from(db, context) == VisibilityStatus::Visible
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SimpleScopeEntry {
    pub name: SmolStr,
    pub element: AnyRsElement,
    pub namespaces: Namespaces,
    pub subst: Substitution,
}

impl SimpleScopeEntry {
    pub fn new(name: SmolStr, element: AnyRsElement, namespaces: Namespaces) -> SimpleScopeEntry {
        SimpleScopeEntry {
            name,
            element,
            namespaces,
            subst: Substitution::empty(),
        }
    }
}

impl ScopeEntry for SimpleScopeEntry {
    fn name(&self) -> &str {
        &self.name
    }

    fn element(&self) -> AnyRsElement {
        self.element.clone()
    }

    fn namespaces(&self) -> Namespaces {
        self.namespaces
    }

    fn subst(&self) -> &Substitution {
        &self.subst
    }

    fn do_copy_with_ns(&self, namespaces: Namespaces) -> SimpleScopeEntry {
        SimpleScopeEntry {
            namespaces,
            ..self.clone()
        }
    }
}

#[derive(Debug, Clone)]
pub struct ScopeEntryWithVisibility {
    pub name: SmolStr,
    pub element: AnyRsElement,
    pub namespaces: Namespaces,
    pub visibility_filter: VisibilityFilter,
    pub subst: Substitution,
}

impl ScopeEntryWithVisibility {
    pub fn new(
        name: SmolStr,
        element: AnyRsElement,
        namespaces: Namespaces,
        visibility_filter: VisibilityFilter,
    ) -> ScopeEntryWithVisibility {
        ScopeEntryWithVisibility {
            name,
            element,
            namespaces,
            visibility_filter,
            subst: Substitution::empty(),
        }
    }
}

impl ScopeEntry for ScopeEntryWithVisibility {
    fn name(&self) -> &str {
        &self.name
    }

    fn element(&self) -> AnyRsElement {
        self.element.clone()
    }

    fn namespaces(&self) -> Namespaces {
        self.namespaces
    }

    fn subst(&self) -> &Substitution {
        &self.subst
    }

    fn do_copy_with_ns(&self, namespaces: Namespaces) -> ScopeEntryWithVisibility {
        ScopeEntryWithVisibility {
            namespaces,
            ..self.clone()
        }
    }

    fn get_visibility_status_from(&self, db: &RoverDb, context: &AnyRsElement) -> VisibilityStatus {
        self.visibility_filter.check(db, context)
    }
}
