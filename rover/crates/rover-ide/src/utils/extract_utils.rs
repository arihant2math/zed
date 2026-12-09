//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/ExtractUtils.kt
//!
//! Tools for extracting the subset of type and const parameters, lifetimes and their
//! constraints that a given set of types needs.

use std::collections::{BTreeMap, BTreeSet};

use rover_core::psi::element::{FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsGenericDeclaration, RsAbstractableExt, RsAbstractableOwner, RsGenericDeclaration,
    RsGenericDeclarationExt, RsNamedElement, RsTypeParameterExt,
};
use rover_core::psi::rs_recursive_visitor::RsRecursiveVisitor;
use rover_core::types::ExtensionsRsTypeReferenceExt;
use rover_core::types::consts::const_::{Const, ConstKind};
use rover_core::types::ty::{Ty, TyKind, TypeFlags, TypeParameter, TypeVisitable, TypeVisitor};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsConstParameter, RsLifetime, RsLifetimeParamBounds, RsLifetimeParameter, RsTypeParameter,
    RsTypeReference, RsWhereClause, RsWherePred,
};
use rover_syntax::red::{SyntaxElement, SyntaxNode};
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
        let types: Vec<Ty> = references.iter().map(|it| it.raw_type(db)).collect();
        let type_parameters = gather_type_parameters(db, &types, &self.type_parameters);
        let lifetimes = gather_lifetimes_from_type_references(
            db,
            references,
            &self.lifetimes,
            &type_parameters,
        );
        let const_parameters = self
            .const_parameters
            .iter()
            .filter(|param| types.iter().any(|it| matches_const_parameter(it, param)))
            .cloned()
            .collect();
        GenericConstraints::new(
            lifetimes,
            type_parameters,
            const_parameters,
            self.where_clauses.clone(),
        )
    }

    pub fn filter_by_types(&self, db: &RoverDb, types: &[Ty]) -> GenericConstraints {
        let type_parameters = gather_type_parameters(db, types, &self.type_parameters);
        let const_parameters = self
            .const_parameters
            .iter()
            .filter(|param| types.iter().any(|it| matches_const_parameter(it, param)))
            .cloned()
            .collect();
        let lifetimes =
            gather_lifetimes_from_type_parameters(db, &self.lifetimes, &type_parameters);
        GenericConstraints::new(
            lifetimes,
            type_parameters,
            const_parameters,
            self.where_clauses.clone(),
        )
    }

    /// `<'a, T: Bound, const N: usize>`, or an empty string if there are no parameters.
    pub fn build_type_parameters(&self, db: &RoverDb) -> String {
        let all: Vec<String> = self
            .lifetimes
            .iter()
            .map(|it| it.text(db))
            .chain(self.type_parameters.iter().map(|it| it.text(db)))
            .chain(self.const_parameters.iter().map(|it| it.text(db)))
            .collect();
        all.join_to_generic_list_string(|it| it.clone())
    }

    /// `<'a, T, N>`, or an empty string if there are no parameters.
    pub fn build_type_arguments(&self, db: &RoverDb) -> String {
        let all: Vec<String> = self
            .lifetimes
            .iter()
            .map(|it| it.name(db))
            .chain(self.type_parameters.iter().map(|it| it.name(db)))
            .chain(self.const_parameters.iter().map(|it| it.name(db)))
            .map(|name| name.map(String::from).unwrap_or_default())
            .collect();
        all.join_to_generic_list_string(|it| it.clone())
    }

    /// ` where T: Bound, 'a: 'b` with the predicates of the where clauses that constrain the
    /// type parameters and lifetimes, or an empty string if there are none.
    pub fn build_where_clause(&self, db: &RoverDb) -> String {
        let where_preds: Vec<PsiNode<RsWherePred>> = self
            .where_clauses
            .iter()
            .flat_map(|it| it.where_pred_list(db))
            .collect();

        let parameter_map = type_parameter_map(db, &self.type_parameters);
        let lifetime_map = lifetime_parameter_map(db, &self.lifetimes);
        let mut parameter_to_bounds: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut lifetime_to_bounds: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

        for predicate in &where_preds {
            let type_ref = predicate.type_reference(db);
            let lifetime = predicate.lifetime(db);
            if let Some(type_ref) = type_ref
                .as_ref()
                .filter(|it| has_type_parameter(db, it, &parameter_map))
            {
                let for_lifetimes = predicate
                    .for_lifetimes(db)
                    .map(|it| format!("{} ", it.text(db)))
                    .unwrap_or_default();
                let parameter_text = format!("{for_lifetimes}{}", type_ref.text(db));
                let bounds = parameter_to_bounds.entry(parameter_text).or_default();
                if let Some(type_param_bounds) = predicate.type_param_bounds(db) {
                    for bound in type_param_bounds.polybound_list(db) {
                        bounds.insert(bound.text(db));
                    }
                }
            } else if let Some(lifetime) = lifetime {
                let lifetime_param_bounds = predicate
                    .syntax_node(db)
                    .lifetime_param_bounds()
                    .map(PsiNode::new);
                let Some(lifetime_predicate) = create_lifetime_predicate(
                    db,
                    predicate,
                    &lifetime,
                    lifetime_param_bounds.as_ref(),
                    &lifetime_map,
                ) else {
                    continue;
                };
                let Some(name) = lifetime.name(db) else {
                    continue;
                };
                lifetime_to_bounds
                    .entry(name.to_string())
                    .or_default()
                    .insert(normalize_predicate(&lifetime_predicate, &name));
            }
        }

        let bounds: Vec<String> = join_bounds(&lifetime_to_bounds)
            .chain(join_bounds(&parameter_to_bounds))
            .collect();
        if bounds.is_empty() {
            String::new()
        } else {
            format!(" where {}", bounds.join(","))
        }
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
        let mut type_parameters = Vec::new();
        let mut lifetimes = Vec::new();
        let mut const_parameters = Vec::new();
        let mut where_clauses = Vec::new();

        let mut generic_decl = AnyRsGenericDeclaration::from_psi_node(context.psi())
            .or_else(|| context.context_strict::<AnyRsGenericDeclaration>(db));
        while let Some(decl) = generic_decl {
            extend_unique(&mut type_parameters, decl.type_parameters(db));
            extend_unique(&mut lifetimes, decl.lifetime_parameters(db));
            extend_unique(&mut const_parameters, decl.const_parameters(db));
            where_clauses.extend(decl.where_clause(db));

            let owner = match &decl {
                AnyRsGenericDeclaration::Function(it) => Some(it.owner(db)),
                AnyRsGenericDeclaration::TypeAlias(it) => Some(it.owner(db)),
                _ => None,
            };
            if owner.is_some_and(|owner| !is_transitive_generic_owner(&owner)) {
                break;
            }

            generic_decl = decl.context_strict::<AnyRsGenericDeclaration>(db);
        }

        GenericConstraints::new(lifetimes, type_parameters, const_parameters, where_clauses)
    }
}

fn extend_unique<T: PartialEq>(target: &mut Vec<T>, items: impl IntoIterator<Item = T>) {
    for item in items {
        if !target.contains(&item) {
            target.push(item);
        }
    }
}

fn type_parameter_map(
    db: &RoverDb,
    parameters: &[PsiNode<RsTypeParameter>],
) -> FxHashMap<SmolStr, PsiNode<RsTypeParameter>> {
    parameters
        .iter()
        .filter_map(|it| Some((it.name(db)?, it.clone())))
        .collect()
}

fn lifetime_parameter_map(
    db: &RoverDb,
    lifetimes: &[PsiNode<RsLifetimeParameter>],
) -> FxHashMap<SmolStr, PsiNode<RsLifetimeParameter>> {
    lifetimes
        .iter()
        .filter_map(|it| Some((it.name(db)?, it.clone())))
        .collect()
}

fn normalize_predicate(text: &str, name: &str) -> String {
    text.strip_prefix(name)
        .and_then(|it| it.strip_prefix(':'))
        .unwrap_or(text)
        .trim()
        .to_owned()
}

fn join_bounds(map: &BTreeMap<String, BTreeSet<String>>) -> impl Iterator<Item = String> + '_ {
    map.iter().filter_map(|(key, bounds)| {
        if bounds.is_empty() {
            return None;
        }
        let bounds: Vec<&str> = bounds.iter().map(String::as_str).collect();
        Some(format!("{key}: {}", bounds.join(" + ")))
    })
}

fn node_psi(node: &SyntaxNode) -> PsiNode<RsNode> {
    PsiNode::new(RsNode::from(node.clone()))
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
    let parameter_map = type_parameter_map(db, parameters);
    let mut collected = FxHashSet::default();
    let mut visitor = CollectTypeParametersTypeVisitor {
        db,
        parameters: &parameter_map,
        collected: &mut collected,
    };
    for ty in types {
        ty.visit_with(&mut visitor);
    }
    parameters
        .iter()
        .filter(|it| collected.contains(*it))
        .cloned()
        .collect()
}

struct CollectLifetimesVisitor<'a> {
    db: &'a RoverDb,
    parameters: &'a FxHashMap<SmolStr, PsiNode<RsTypeParameter>>,
    lifetime_map: &'a FxHashMap<SmolStr, PsiNode<RsLifetimeParameter>>,
    collected: &'a mut FxHashSet<PsiNode<RsLifetimeParameter>>,
    visited_parameters: FxHashSet<PsiNode<RsTypeParameter>>,
}

impl CollectLifetimesVisitor<'_> {
    fn visit_type_reference(&mut self, ref_: &PsiNode<RsTypeReference>) {
        let ty = ref_.raw_type(self.db);
        let TyKind::TypeParameter(type_parameter) = ty.kind() else {
            return;
        };
        let Some(name) = type_parameter.name(self.db) else {
            return;
        };
        let Some(parameter) = self.parameters.get(&name) else {
            return;
        };
        if !self.visited_parameters.insert(parameter.clone()) {
            return;
        }
        for bound in parameter.bounds(self.db) {
            self.visit_element(&SyntaxElement::Node(bound.syntax(self.db)));
        }
    }

    fn visit_lifetime(&mut self, lifetime: &PsiNode<RsLifetime>) {
        let Some(name) = lifetime.name(self.db) else {
            return;
        };
        let Some(parameter) = self.lifetime_map.get(&name) else {
            return;
        };
        if self.collected.insert(parameter.clone()) {
            self.visit_element(&SyntaxElement::Node(parameter.syntax(self.db)));
        }
    }
}

impl RsRecursiveVisitor for CollectLifetimesVisitor<'_> {
    fn visit_element(&mut self, element: &SyntaxElement) {
        self.visit_children(element);
        let SyntaxElement::Node(node) = element else {
            return;
        };
        let psi = node_psi(node);
        if let Some(ref_) = psi.cast::<RsTypeReference>() {
            self.visit_type_reference(&ref_);
        } else if let Some(lifetime) = psi.cast::<RsLifetime>() {
            self.visit_lifetime(&lifetime);
        }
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
    let parameter_map = type_parameter_map(db, parameters);
    let lifetime_map = lifetime_parameter_map(db, lifetimes);
    let mut collected = FxHashSet::default();

    for element in elements {
        CollectLifetimesVisitor {
            db,
            parameters: &parameter_map,
            lifetime_map: &lifetime_map,
            collected: &mut collected,
            visited_parameters: FxHashSet::default(),
        }
        .visit_element(&SyntaxElement::Node(element.syntax(db)));
    }

    lifetimes
        .iter()
        .filter(|it| collected.contains(*it))
        .cloned()
        .collect()
}

struct CollectTypeParametersTypeVisitor<'a> {
    db: &'a RoverDb,
    parameters: &'a FxHashMap<SmolStr, PsiNode<RsTypeParameter>>,
    collected: &'a mut FxHashSet<PsiNode<RsTypeParameter>>,
}

impl TypeVisitor for CollectTypeParametersTypeVisitor<'_> {
    fn visit_ty(&mut self, ty: &Ty) -> bool {
        if let TyKind::TypeParameter(type_parameter) = ty.kind() {
            let Some(name) = type_parameter.name(self.db) else {
                return false;
            };
            let parameters = self.parameters;
            let Some(parameter) = parameters.get(&name) else {
                return false;
            };
            if self.collected.insert(parameter.clone()) {
                let db = self.db;
                for bound in parameter.bounds(db) {
                    let bound = SyntaxElement::Node(bound.syntax(db));
                    CollectTypeParametersVisitor { type_visitor: self }.visit_element(&bound);
                }
            }
            false
        } else if ty.flags().contains(TypeFlags::HAS_TY_TYPE_PARAMETER) {
            ty.super_visit_with(self)
        } else {
            false
        }
    }
}

struct CollectTypeParametersVisitor<'v, 'a> {
    type_visitor: &'v mut CollectTypeParametersTypeVisitor<'a>,
}

impl RsRecursiveVisitor for CollectTypeParametersVisitor<'_, '_> {
    fn visit_element(&mut self, element: &SyntaxElement) {
        if let SyntaxElement::Node(node) = element
            && let Some(ref_) = node_psi(node).cast::<RsTypeReference>()
        {
            ref_.raw_type(self.type_visitor.db)
                .visit_with(&mut *self.type_visitor);
        }
        self.visit_children(element);
    }
}

struct HasConstParameterVisitor<'a> {
    parameter: &'a PsiNode<RsConstParameter>,
}

impl TypeVisitor for HasConstParameterVisitor<'_> {
    fn visit_ty(&mut self, ty: &Ty) -> bool {
        if ty.flags().contains(TypeFlags::HAS_CT_PARAMETER) {
            ty.super_visit_with(self)
        } else {
            false
        }
    }

    fn visit_const(&mut self, const_: &Const) -> bool {
        match const_.kind() {
            ConstKind::ConstParameter(it) => it.parameter == *self.parameter,
            _ if const_.flags().contains(TypeFlags::HAS_CT_PARAMETER) => {
                const_.super_visit_with(self)
            }
            _ => false,
        }
    }
}

struct HasTypeParameterVisitor<'a> {
    db: &'a RoverDb,
    parameters: &'a FxHashMap<SmolStr, PsiNode<RsTypeParameter>>,
}

impl TypeVisitor for HasTypeParameterVisitor<'_> {
    fn visit_ty(&mut self, ty: &Ty) -> bool {
        match ty.kind() {
            TyKind::TypeParameter(it) => it
                .name(self.db)
                .is_some_and(|name| self.parameters.contains_key(&name)),
            _ if ty.flags().contains(TypeFlags::HAS_TY_TYPE_PARAMETER) => ty.super_visit_with(self),
            _ => false,
        }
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
    let in_map = |lifetime: &PsiNode<RsLifetime>| {
        lifetime
            .name(db)
            .is_some_and(|name| lifetime_map.contains_key(&name))
    };
    if !in_map(lifetime) {
        return None;
    }
    let Some(lifetime_param_bounds) = lifetime_param_bounds else {
        return Some(predicate.text(db));
    };
    let bounds: Vec<String> = lifetime_param_bounds
        .syntax_node(db)
        .lifetime_list()
        .map(PsiNode::new)
        .filter(|it| in_map(it))
        .map(|it| it.text(db))
        .collect();
    if bounds.is_empty() {
        None
    } else {
        Some(format!("{}: {}", lifetime.text(db), bounds.join(" + ")))
    }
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
