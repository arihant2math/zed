//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/convertStruct/RsConvertToTupleProcessor.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{AnyRsFieldsOwner, RsFieldsOwner, RsNamedElement};
use rover_core::resolve::ref_::RsReference;
use rover_db::RoverDb;
use rover_db::edit::{PsiTransaction, PsiTransactionError};
use rover_syntax::generated::nodes::RsNamedFieldDecl;

/// A usage of the converted struct or of one of its fields. `position` is the index of the field
/// for field usages, and `None` for usages of the struct itself.
pub struct RsConvertToTupleUsageInfo {
    pub reference: Box<dyn RsReference>,
    pub position: Option<usize>,
}

pub struct RsConvertToTupleProcessor {
    pub element: AnyRsFieldsOwner,
    convert_usages: bool,
    field_decl_list: Vec<PsiNode<RsNamedFieldDecl>>,
}

impl RsConvertToTupleProcessor {
    /// Returns `None` if `element` has no named fields.
    pub fn new(
        db: &RoverDb,
        element: AnyRsFieldsOwner,
        convert_usages: bool,
    ) -> Option<RsConvertToTupleProcessor> {
        let field_decl_list = RsFieldsOwner::block_fields(&element, db)?.named_field_decl_list(db);
        Some(RsConvertToTupleProcessor {
            element,
            convert_usages,
            field_decl_list,
        })
    }

    pub fn find_usages(&self, db: &RoverDb) -> Vec<RsConvertToTupleUsageInfo> {
        todo!()
    }

    pub fn perform_refactoring(
        &self,
        db: &RoverDb,
        usages: &[RsConvertToTupleUsageInfo],
        transaction: &mut PsiTransaction,
    ) -> Result<(), PsiTransactionError> {
        todo!()
    }

    pub fn get_command_name(&self, db: &RoverDb) -> String {
        RsBundle::message(
            "command.name.converting.to.tuple",
            &[&self.element.name(db).unwrap_or_default().as_str()],
        )
    }

    pub fn get_refactoring_id(&self) -> &'static str {
        "refactoring.convertToTuple"
    }
}
