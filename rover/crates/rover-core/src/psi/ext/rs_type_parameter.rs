//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsTypeParameter.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsPath, RsPathType, RsPolybound, RsTypeParameter};

use crate::psi::element::{FromPsiNode, PsiNode};
use crate::psi::ext::{
    AnyRsGenericDeclaration, RsGenericDeclarationExt, RsNamedElement, RsPolyboundExt,
    RsReferenceElement, RsReferenceElementBase, RsTypeReferenceExt,
};

pub trait RsTypeParameterExt {
    /// The declaration the parameter belongs to.
    fn owner(&self, db: &RoverDb) -> Option<AnyRsGenericDeclaration>;

    /// The bounds of the parameter and of the where predicates for it.
    fn bounds(&self, db: &RoverDb) -> Vec<PsiNode<RsPolybound>>;

    /// Whether the parameter has no `?Sized`-like bound, see [`RsPolyboundExt::relaxes_sized`].
    fn is_sized(&self, db: &RoverDb) -> bool;
}

impl RsTypeParameterExt for PsiNode<RsTypeParameter> {
    fn owner(&self, db: &RoverDb) -> Option<AnyRsGenericDeclaration> {
        AnyRsGenericDeclaration::from_psi_node(self.parent(db)?.parent(db)?)
    }

    fn bounds(&self, db: &RoverDb) -> Vec<PsiNode<RsPolybound>> {
        let where_bounds = where_bounds(db, self, |path| {
            let reference = path.reference(db)?;
            let resolved = reference.resolve(db)?;
            Some(resolved.node_key() == self.node_key())
        });
        let mut bounds = own_bounds(db, self);
        bounds.extend(where_bounds);
        bounds
    }

    /// Note that a type parameter can be sized or not sized in different contexts:
    ///
    /// ```ignore
    /// impl<T: ?Sized> Box<T> {
    ///     fn foo() -> Box<T> { Box::default() }
    ///                   //^ `T` is NOT sized
    ///     fn foo() -> Box<T> where T: Sized { Box::default() }
    /// }                 //^ `T` is sized
    /// ```
    fn is_sized(&self, db: &RoverDb) -> bool {
        // Bounds are not resolved: only `Sized` can have the `?` modifier, and the sizedness
        // traits are recognized by name
        let name = self.name(db);
        let where_bounds = where_bounds(db, self, |path| {
            Some(RsReferenceElementBase::reference_name(path, db) == name)
        });
        let mut bounds = own_bounds(db, self);
        bounds.extend(where_bounds);
        bounds.iter().all(|bound| !bound.relaxes_sized(db))
    }
}

fn own_bounds(db: &RoverDb, parameter: &PsiNode<RsTypeParameter>) -> Vec<PsiNode<RsPolybound>> {
    parameter
        .type_param_bounds(db)
        .map(|bounds| bounds.polybound_list(db))
        .unwrap_or_default()
}

/// The bounds of the where predicates of the owner of `parameter` whose bounded type is a path
/// accepted by `is_for_parameter`.
fn where_bounds(
    db: &RoverDb,
    parameter: &PsiNode<RsTypeParameter>,
    is_for_parameter: impl Fn(&PsiNode<RsPath>) -> Option<bool>,
) -> Vec<PsiNode<RsPolybound>> {
    let Some(owner) = parameter.owner(db) else {
        return Vec::new();
    };
    owner
        .where_preds(db)
        .into_iter()
        .filter(|pred| {
            pred.type_reference(db)
                .and_then(|type_reference| type_reference.skip_parens(db).cast::<RsPathType>())
                .and_then(|path_type| path_type.path(db))
                .and_then(|path| is_for_parameter(&path))
                .unwrap_or(false)
        })
        .flat_map(|pred| {
            pred.type_param_bounds(db)
                .map(|bounds| bounds.polybound_list(db))
                .unwrap_or_default()
        })
        .collect()
}
