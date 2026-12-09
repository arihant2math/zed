//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/ExtractUtils.kt
//!
//! Tools for extracting the subset of type and const parameters, lifetimes and their
//! constraints that a given set of types needs.

use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::RsAbstractableOwner;
use rover_core::psi::rs_recursive_visitor::RsRecursiveVisitor;
use rover_core::types::ExtensionsRsTypeReferenceExt;
use rover_core::types::consts::const_::Const;
use rover_core::types::ty::{Ty, TypeVisitable, TypeVisitor};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsConstParameter, RsLifetime, RsLifetimeParamBounds, RsLifetimeParameter, RsTypeParameter,
    RsTypeReference, RsWhereClause, RsWherePred,
};
use rover_syntax::red::SyntaxElement;
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;

/// Type parameters, lifetimes, const parameters and where clauses of several
/// `RsGenericDeclaration`s combined.
///
/// Can be filtered by a set of types or type references to only keep the parameters and
/// constraints these types or type references need.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct GenericConstraints {
    pub lifetimes: Vec<PsiNode<RsLifetimeParameter>>,
    pub type_parameters: Vec<PsiNode<RsTypeParameter>>,
    pub const_parameters: Vec<PsiNode<RsConstParameter>>,
    pub where_clauses: Vec<PsiNode<RsWhereClause>>,
}

impl GenericConstraints {
    pub fn new(
        lifetimes: Vec<PsiNode<RsLifetimeParameter>>,
        type_parameters: Vec<PsiNode<RsTypeParameter>>,
        const_parameters: Vec<PsiNode<RsConstParameter>>,
        where_clauses: Vec<PsiNode<RsWhereClause>>,
    ) -> GenericConstraints {
        GenericConstraints {
            lifetimes,
            type_parameters,
            const_parameters,
            where_clauses,
        }
    }

    pub fn filter_by_type_references(
        &self,
        db: &RoverDb,
        references: &[PsiNode<RsTypeReference>],
    ) -> GenericConstraints {
        todo!()
    }

    pub fn filter_by_types(&self, db: &RoverDb, types: &[Ty]) -> GenericConstraints {
        todo!()
    }

    /// `<'a, T: Bound, const N: usize>`, or an empty string if there are no parameters.
    pub fn build_type_parameters(&self, db: &RoverDb) -> String {
        todo!()
    }

    /// `<'a, T, N>`, or an empty string if there are no parameters.
    pub fn build_type_arguments(&self, db: &RoverDb) -> String {
        todo!()
    }

    /// ` where T: Bound, 'a: 'b` with the predicates of the where clauses that constrain the
    /// type parameters and lifetimes, or an empty string if there are none.
    pub fn build_where_clause(&self, db: &RoverDb) -> String {
        todo!()
    }

    pub fn without_types(&self, params: &[PsiNode<RsTypeParameter>]) -> GenericConstraints {
        GenericConstraints {
            type_parameters: self
                .type_parameters
                .iter()
                .filter(|it| !params.contains(it))
                .cloned()
                .collect(),
            ..self.clone()
        }
    }

    /// Collects the type parameters and constraints of the `RsGenericDeclaration`s `context` is
    /// in, going up through impls and traits.
    pub fn create(db: &RoverDb, context: &impl PsiElement) -> GenericConstraints {
        todo!()
    }
}

/// Whether the generic parameters of an owner of associated items are in scope of the items.
fn is_transitive_generic_owner(owner: &RsAbstractableOwner) -> bool {
    matches!(
        owner,
        RsAbstractableOwner::Impl { .. } | RsAbstractableOwner::Trait(_)
    )
}

fn gather_type_parameters(
    db: &RoverDb,
    types: &[Ty],
    parameters: &[PsiNode<RsTypeParameter>],
) -> Vec<PsiNode<RsTypeParameter>> {
    todo!()
}

struct CollectLifetimesVisitor<'a> {
    db: &'a RoverDb,
    parameters: &'a FxHashMap<SmolStr, PsiNode<RsTypeParameter>>,
    lifetime_map: &'a FxHashMap<SmolStr, PsiNode<RsLifetimeParameter>>,
    collected: &'a mut FxHashSet<PsiNode<RsLifetimeParameter>>,
}

impl CollectLifetimesVisitor<'_> {
    fn visit_type_reference(&mut self, ref_: &PsiNode<RsTypeReference>) {
        todo!()
    }

    fn visit_lifetime(&mut self, lifetime: &PsiNode<RsLifetime>) {
        todo!()
    }
}

impl RsRecursiveVisitor for CollectLifetimesVisitor<'_> {
    fn visit_element(&mut self, element: &SyntaxElement) {
        todo!()
    }
}

fn gather_lifetimes_from_type_references(
    db: &RoverDb,
    references: &[PsiNode<RsTypeReference>],
    lifetimes: &[PsiNode<RsLifetimeParameter>],
    parameters: &[PsiNode<RsTypeParameter>],
) -> Vec<PsiNode<RsLifetimeParameter>> {
    let elements: Vec<PsiNode<RsNode>> = references.iter().map(PsiNode::upcast).collect();
    gather_lifetimes(db, lifetimes, parameters, &elements)
}

fn gather_lifetimes_from_type_parameters(
    db: &RoverDb,
    lifetimes: &[PsiNode<RsLifetimeParameter>],
    parameters: &[PsiNode<RsTypeParameter>],
) -> Vec<PsiNode<RsLifetimeParameter>> {
    let elements: Vec<PsiNode<RsNode>> = parameters.iter().map(PsiNode::upcast).collect();
    gather_lifetimes(db, lifetimes, parameters, &elements)
}

fn gather_lifetimes(
    db: &RoverDb,
    lifetimes: &[PsiNode<RsLifetimeParameter>],
    parameters: &[PsiNode<RsTypeParameter>],
    elements: &[PsiNode<RsNode>],
) -> Vec<PsiNode<RsLifetimeParameter>> {
    todo!()
}

struct CollectTypeParametersTypeVisitor<'a> {
    db: &'a RoverDb,
    parameters: &'a FxHashMap<SmolStr, PsiNode<RsTypeParameter>>,
    collected: &'a mut FxHashSet<PsiNode<RsTypeParameter>>,
}

impl TypeVisitor for CollectTypeParametersTypeVisitor<'_> {
    fn visit_ty(&mut self, ty: &Ty) -> bool {
        todo!()
    }
}

struct CollectTypeParametersVisitor<'v, 'a> {
    type_visitor: &'v mut CollectTypeParametersTypeVisitor<'a>,
}

impl RsRecursiveVisitor for CollectTypeParametersVisitor<'_, '_> {
    fn visit_element(&mut self, element: &SyntaxElement) {
        todo!()
    }
}

struct HasConstParameterVisitor<'a> {
    parameter: &'a PsiNode<RsConstParameter>,
}

impl TypeVisitor for HasConstParameterVisitor<'_> {
    fn visit_ty(&mut self, ty: &Ty) -> bool {
        todo!()
    }

    fn visit_const(&mut self, const_: &Const) -> bool {
        todo!()
    }
}

struct HasTypeParameterVisitor<'a> {
    db: &'a RoverDb,
    parameters: &'a FxHashMap<SmolStr, PsiNode<RsTypeParameter>>,
}

impl TypeVisitor for HasTypeParameterVisitor<'_> {
    fn visit_ty(&mut self, ty: &Ty) -> bool {
        todo!()
    }
}

fn matches_const_parameter(type_: &Ty, parameter: &PsiNode<RsConstParameter>) -> bool {
    type_.visit_with(&mut HasConstParameterVisitor { parameter })
}

fn has_type_parameter(
    db: &RoverDb,
    ref_: &PsiNode<RsTypeReference>,
    map: &FxHashMap<SmolStr, PsiNode<RsTypeParameter>>,
) -> bool {
    HasTypeParameterVisitor {
        db,
        parameters: map,
    }
    .visit_ty(&ref_.raw_type(db))
}

/// The text of a predicate for `lifetime` if it is in `lifetime_map` and at least one of its
/// bounds is in the map. Bounds that are not in the map are dropped.
fn create_lifetime_predicate(
    db: &RoverDb,
    predicate: &PsiNode<RsWherePred>,
    lifetime: &PsiNode<RsLifetime>,
    lifetime_param_bounds: Option<&PsiNode<RsLifetimeParamBounds>>,
    lifetime_map: &FxHashMap<SmolStr, PsiNode<RsLifetimeParameter>>,
) -> Option<String> {
    todo!()
}

pub trait ExtractUtilsExt<T> {
    /// `<a, b, c>` with the transformed items, or an empty string if there are none.
    fn join_to_generic_list_string(&self, transform: impl FnMut(&T) -> String) -> String;
}

impl<T> ExtractUtilsExt<T> for [T] {
    fn join_to_generic_list_string(&self, transform: impl FnMut(&T) -> String) -> String {
        if self.is_empty() {
            return String::new();
        }
        let items: Vec<String> = self.iter().map(transform).collect();
        format!("<{}>", items.join(", "))
    }
}
