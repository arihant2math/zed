//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/RsDefaultValueBuilder.kt

use rover_core::psi::element::{AnyRsMod, PsiNode};
use rover_core::psi::ext::AnyRsFieldDecl;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::KnownItems;
use rover_core::types::ty::{Ty, TyAdt};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsExpr, RsPatBinding, RsStructLiteralBody, RsStructLiteralField,
};
use rover_syntax::syntax_editor::SyntaxEditor;
use rustc_hash::FxHashMap;

/// Builds default value expressions for types, e.g. to fill in missing struct fields or
/// function arguments. With `recursive`, the fields of structs are filled in as well.
pub struct RsDefaultValueBuilder<'db> {
    db: &'db RoverDb,
    items: KnownItems,
    mod_: AnyRsMod,
    psi_factory: RsPsiFactory,
    recursive: bool,
}

impl<'db> RsDefaultValueBuilder<'db> {
    pub fn new(
        db: &'db RoverDb,
        items: KnownItems,
        mod_: AnyRsMod,
        psi_factory: RsPsiFactory,
        recursive: bool,
    ) -> RsDefaultValueBuilder<'db> {
        RsDefaultValueBuilder {
            db,
            items,
            mod_,
            psi_factory,
            recursive,
        }
    }

    fn default_value(&self) -> RsExpr {
        self.psi_factory.create_expression("()")
    }

    fn build_for_smart_ptr(
        &self,
        ty: &TyAdt,
        bindings: &FxHashMap<String, PsiNode<RsPatBinding>>,
    ) -> RsExpr {
        todo!()
    }

    /// A default value of type `ty`. Local variables in `bindings` are used for struct fields
    /// of the same name and a matching type.
    pub fn build_for(
        &self,
        ty: &Ty,
        bindings: &FxHashMap<String, PsiNode<RsPatBinding>>,
    ) -> RsExpr {
        todo!()
    }

    /// Adds `fields_to_add` to `struct_literal` with `editor`, placing every field next to the
    /// fields it is declared next to among `declared_fields` where possible. Returns the added
    /// fields.
    pub fn fill_struct(
        &self,
        editor: &mut SyntaxEditor,
        struct_literal: &RsStructLiteralBody,
        declared_fields: &[AnyRsFieldDecl],
        fields_to_add: &[AnyRsFieldDecl],
        bindings: &FxHashMap<String, PsiNode<RsPatBinding>>,
    ) -> Vec<RsStructLiteralField> {
        todo!()
    }

    fn find_local_binding(
        &self,
        field_decl: &AnyRsFieldDecl,
        bindings: &FxHashMap<String, PsiNode<RsPatBinding>>,
    ) -> Option<RsStructLiteralField> {
        todo!()
    }

    /// Whether `container` is `type_` behind zero or more references.
    fn is_ref_container(&self, container: &Ty, type_: &Ty) -> bool {
        todo!()
    }

    /// `expr` behind the references of `type_`.
    fn build_reference(&self, type_: &Ty, expr: RsExpr) -> RsExpr {
        todo!()
    }

    /// The existing field to add `field_to_add` before, or `None` to add it last.
    fn find_place_to_add(
        &self,
        field_to_add: &RsStructLiteralField,
        existing_fields: &[RsStructLiteralField],
        declared_fields: &[AnyRsFieldDecl],
    ) -> Option<RsStructLiteralField> {
        todo!()
    }

    fn specialized_create_struct_literal_field(
        &self,
        field_decl: &AnyRsFieldDecl,
        bindings: &FxHashMap<String, PsiNode<RsPatBinding>>,
    ) -> Option<RsStructLiteralField> {
        todo!()
    }
}
