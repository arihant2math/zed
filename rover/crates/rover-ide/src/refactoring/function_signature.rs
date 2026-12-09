//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/functionSignature.kt

use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{RsGenericDeclarationExt, RsTypeDeclarationElement};
use rover_core::types::ExtensionsRsTypeReferenceExt;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsFunction, RsTypeParameter};

/// Stores and formats the parts of the signature of a function shared by the refactorings
/// that rewrite signatures.
pub trait RsFunctionSignatureConfig {
    fn function(&self) -> &PsiNode<RsFunction>;

    /// The type parameters of the signature.
    fn type_parameters(&self, db: &RoverDb) -> Vec<PsiNode<RsTypeParameter>>;

    /// `<T, U>`, or empty without type parameters.
    fn type_parameters_text(&self, db: &RoverDb) -> String {
        let type_params = self.type_parameters(db);
        if type_params.is_empty() {
            return String::new();
        }
        let texts: Vec<String> = type_params.iter().map(|it| it.text(db)).collect();
        format!("<{}>", texts.join(", "))
    }

    /// ` where T: Foo, U: Bar` with the where predicates of the function bounding a type
    /// parameter of the signature, or empty if there are none.
    fn where_clauses_text(&self, db: &RoverDb) -> String {
        let where_pred_list = self.function().where_preds(db);
        if where_pred_list.is_empty() {
            return String::new();
        }
        let type_params: Vec<Ty> = self
            .type_parameters(db)
            .iter()
            .map(|it| it.declared_type(db))
            .collect();
        if type_params.is_empty() {
            return String::new();
        }
        let filtered: Vec<String> = where_pred_list
            .iter()
            .filter(|pred| {
                pred.type_reference(db)
                    .is_some_and(|type_ref| type_params.contains(&type_ref.raw_type(db)))
            })
            .map(|pred| pred.text(db))
            .collect();
        if filtered.is_empty() {
            return String::new();
        }
        format!(" where {}", filtered.join(", "))
    }
}
