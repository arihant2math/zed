//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/changeSignature/RsChangeSignatureProcessor.kt

use rover_db::RoverDb;
use rover_db::edit::{PsiTransaction, PsiTransactionError};

use crate::framework::refactoring::RefactoringUi;
use crate::refactoring::change_signature::{
    RsChangeFunctionSignatureConfig, RsChangeSignatureUsageProcessor, RsFunctionUsage,
    RsSignatureChangeInfo,
};

/// Runs the change signature refactoring: finds the usages, checks for conflicts and changes
/// the function and its usages through [`RsChangeSignatureUsageProcessor`].
#[derive(Debug, Clone)]
pub struct RsChangeSignatureProcessor {
    pub change_info: RsSignatureChangeInfo,
    usage_processor: RsChangeSignatureUsageProcessor,
}

impl RsChangeSignatureProcessor {
    pub fn new(change_info: RsSignatureChangeInfo) -> RsChangeSignatureProcessor {
        RsChangeSignatureProcessor {
            change_info,
            usage_processor: RsChangeSignatureUsageProcessor,
        }
    }

    pub fn find_usages(&self, db: &RoverDb) -> Vec<RsFunctionUsage> {
        self.usage_processor.find_usages(db, &self.change_info)
    }

    /// Collects the conflicts of the refactoring and asks `ui` whether to proceed despite
    /// them. Without a UI, the refactoring proceeds only if there are no conflicts.
    pub fn preprocess_usages(
        &self,
        db: &RoverDb,
        usages: &[RsFunctionUsage],
        ui: Option<&mut dyn RefactoringUi>,
    ) -> bool {
        todo!()
    }

    /// Changes the function and `usages`, adding the edits to `transaction`.
    pub fn perform_refactoring(
        &self,
        db: &RoverDb,
        transaction: &mut PsiTransaction,
        usages: &[RsFunctionUsage],
    ) -> Result<(), PsiTransactionError> {
        todo!()
    }

    /// Finds the usages, checks for conflicts and performs the refactoring.
    pub fn run(
        &self,
        db: &RoverDb,
        transaction: &mut PsiTransaction,
        ui: Option<&mut dyn RefactoringUi>,
    ) -> Result<(), PsiTransactionError> {
        todo!()
    }
}

pub fn run_change_signature_refactoring(
    db: &RoverDb,
    transaction: &mut PsiTransaction,
    ui: Option<&mut dyn RefactoringUi>,
    config: RsChangeFunctionSignatureConfig,
) -> Result<(), PsiTransactionError> {
    RsChangeSignatureProcessor::new(config.create_change_info(true)).run(db, transaction, ui)
}
