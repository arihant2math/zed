//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/RsPsiFileInternals.kt

use std::sync::Arc;

use rover_db::RoverDb;
use rover_db::stubs::StubTree;

use crate::psi::rs_file::RsFile;

pub struct RsPsiFileInternals;

impl RsPsiFileInternals {
    /// Forces `stub` to be the stub tree of `file`, a file without a stub tree of its own.
    /// Returns `false` if the stub tree can't be set.
    pub fn set_stub_tree(db: &RoverDb, file: &RsFile, stub: Arc<StubTree>) -> bool {
        file.file_id()
            .and_then(|file_id| db.file_stub(file_id))
            .is_some_and(|current| Arc::ptr_eq(&current, &stub))
    }
}
