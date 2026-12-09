//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/convertStruct/RsConvertToNamedFieldsProcessor.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{AnyRsFieldsOwner, RsFieldsOwner, RsNamedElement};
use rover_core::resolve::ref_::RsReference;
use rover_db::RoverDb;
use rover_db::edit::{PsiTransaction, PsiTransactionError};
use rover_syntax::generated::nodes::RsTupleFieldDecl;

/// A usage of the converted struct or of one of its fields. `field_name` is the new name of the
/// field for field usages, and `None` for usages of the struct itself.
pub struct RsConvertToNamedFieldsUsageInfo {
    pub reference: Box<dyn RsReference>,
    pub field_name: Option<String>,
}

pub struct RsConvertToNamedFieldsProcessor {
    pub element: AnyRsFieldsOwner,
    convert_usages: bool,
    types: Vec<PsiNode<RsTupleFieldDecl>>,
    new_names: Vec<String>,
}

impl RsConvertToNamedFieldsProcessor {
    /// Names the fields `_0`, `_1`, and so on. Returns `None` if `element` has no tuple fields.
    pub fn new(
        db: &RoverDb,
        element: AnyRsFieldsOwner,
        convert_usages: bool,
    ) -> Option<RsConvertToNamedFieldsProcessor> {
        let types = RsFieldsOwner::tuple_fields(&element, db)?.tuple_field_decl_list(db);
        let new_names = (0..=types.len()).map(|it| format!("_{it}")).collect();
        Some(RsConvertToNamedFieldsProcessor {
            element,
            convert_usages,
            types,
            new_names,
        })
    }

    pub fn with_new_names(
        db: &RoverDb,
        element: AnyRsFieldsOwner,
        convert_usages: bool,
        new_names: Vec<String>,
    ) -> Option<RsConvertToNamedFieldsProcessor> {
        let mut processor = RsConvertToNamedFieldsProcessor::new(db, element, convert_usages)?;
        processor.new_names = new_names;
        Some(processor)
    }

    pub fn find_usages(&self, db: &RoverDb) -> Vec<RsConvertToNamedFieldsUsageInfo> {
        todo!()
    }

    pub fn perform_refactoring(
        &self,
        db: &RoverDb,
        usages: &[RsConvertToNamedFieldsUsageInfo],
        transaction: &mut PsiTransaction,
    ) -> Result<(), PsiTransactionError> {
        todo!()
    }

    pub fn get_command_name(&self, db: &RoverDb) -> String {
        RsBundle::message(
            "command.name.converting.to.named.fields",
            &[&self.element.name(db).unwrap_or_default().as_str()],
        )
    }

    pub fn get_refactoring_id(&self) -> &'static str {
        "refactoring.convertToNamedFields"
    }
}
