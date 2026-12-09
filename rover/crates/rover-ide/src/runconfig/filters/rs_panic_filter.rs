//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/filters/RsPanicFilter.kt

use rover_base::vfs::VfsPath;
use rover_db::RoverDb;

use super::{Filter, FilterResult, RegexpFileLinkFilter};

/// Detects messages about panics and adds source code links to them.
pub struct RsPanicFilter {
    inner: RegexpFileLinkFilter,
}

impl RsPanicFilter {
    pub fn new(cargo_project_dir: VfsPath) -> RsPanicFilter {
        RsPanicFilter {
            inner: RegexpFileLinkFilter::new(
                cargo_project_dir,
                &format!(
                    "\\s*thread '.+' panicked at '.+', {}",
                    RegexpFileLinkFilter::FILE_POSITION_RE
                ),
            ),
        }
    }
}

impl Filter for RsPanicFilter {
    fn apply_filter(
        &self,
        db: &RoverDb,
        line: &str,
        entire_length: usize,
    ) -> Option<FilterResult> {
        self.inner.apply_filter(db, line, entire_length)
    }
}
