//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/changeSignature/RsChangeSignatureUsageProcessor.kt

use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsFunction;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::refactoring::RefactoringConflict;
use crate::refactoring::change_signature::{
    RsChangeFunctionSignatureConfig, RsFunctionUsage, RsSignatureChangeInfo,
};

/// Finds and updates the usages of a function whose signature is changed, and the function
/// itself.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsChangeSignatureUsageProcessor;

impl RsChangeSignatureUsageProcessor {
    /// The usages of the function and, for a trait method, its implementations and their
    /// usages.
    pub fn find_usages(
        &self,
        db: &RoverDb,
        change_info: &RsSignatureChangeInfo,
    ) -> Vec<RsFunctionUsage> {
        todo!()
    }

    /// The name conflicts of the new signature and the usages that will not see the function
    /// with its new visibility.
    pub fn find_conflicts(
        &self,
        db: &RoverDb,
        change_info: &RsSignatureChangeInfo,
        usages: &[RsFunctionUsage],
    ) -> Vec<RefactoringConflict> {
        todo!()
    }

    /// Updates `usage_info`, recording the edits in `editor`, the editor of the file of the
    /// usage. Returns whether the usage was processed; usages are processed only after the
    /// change of the function itself.
    pub fn process_usage(
        &self,
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        change_info: &RsSignatureChangeInfo,
        usage_info: &RsFunctionUsage,
        before_method_change: bool,
        usages: &[RsFunctionUsage],
    ) -> bool {
        todo!()
    }

    /// Changes the function itself, recording the edits in `editor`, the editor of its file.
    pub fn process_primary_method(
        &self,
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        change_info: &RsSignatureChangeInfo,
    ) -> bool {
        todo!()
    }

    pub fn should_preview_usages(
        &self,
        change_info: &RsSignatureChangeInfo,
        usages: &[RsFunctionUsage],
    ) -> bool {
        false
    }

    pub fn setup_default_values(
        &self,
        change_info: &RsSignatureChangeInfo,
        usages: &[RsFunctionUsage],
    ) -> bool {
        true
    }
}

fn find_visibility_conflicts(
    db: &RoverDb,
    function: &PsiNode<RsFunction>,
    config: &RsChangeFunctionSignatureConfig,
    usages: &[RsFunctionUsage],
    conflicts: &mut Vec<RefactoringConflict>,
) {
    todo!()
}

fn find_name_conflicts(
    db: &RoverDb,
    function: &PsiNode<RsFunction>,
    config: &RsChangeFunctionSignatureConfig,
    conflicts: &mut Vec<RefactoringConflict>,
) {
    todo!()
}
