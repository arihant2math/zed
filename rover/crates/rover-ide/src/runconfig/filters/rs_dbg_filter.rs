//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/filters/RsDbgFilter.kt

use rover_base::vfs::VfsPath;
use rover_db::RoverDb;

use super::{Filter, FilterResult, RegexpFileLinkFilter};

/// Detects source code locations in `dbg!` macro output and adds links to them.
pub struct RsDbgFilter {
    inner: RegexpFileLinkFilter,
}

impl RsDbgFilter {
    pub fn new(cargo_project_dir: VfsPath) -> RsDbgFilter {
        RsDbgFilter {
            inner: RegexpFileLinkFilter::new(
                cargo_project_dir,
                &format!("\\s*\\[{}].*", RegexpFileLinkFilter::FILE_POSITION_RE),
            ),
        }
    }
}

impl Filter for RsDbgFilter {
    fn apply_filter(
        &self,
        db: &RoverDb,
        line: &str,
        entire_length: usize,
    ) -> Option<FilterResult> {
        self.inner.apply_filter(db, line, entire_length)
    }
}
