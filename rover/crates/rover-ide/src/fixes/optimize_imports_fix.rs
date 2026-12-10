//! The "Optimize imports" fix of unused imports.

use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_core::psi::rs_file::RsFile;

use crate::framework::action::{ActionContext, LocalQuickFix};
use crate::refactoring::rs_import_optimizer::RsImportOptimizer;

/// Optimizes the imports of a file, which removes all its unused imports at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OptimizeImportsFix {
    file_id: FileId,
}

impl OptimizeImportsFix {
    pub fn new(file_id: FileId) -> OptimizeImportsFix {
        OptimizeImportsFix { file_id }
    }
}

impl LocalQuickFix for OptimizeImportsFix {
    fn family_name(&self) -> String {
        RsBundle::message("intention.name.optimize.imports", &[])
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        let Some(file) = RsFile::from_file_id(ctx.db, self.file_id) else {
            return;
        };
        RsImportOptimizer.process_file(ctx, &file);
    }

    /// Optimizing the file once fixes all the problems: the fix is not repeated per problem.
    fn available_in_batch_mode(&self) -> bool {
        false
    }
}
