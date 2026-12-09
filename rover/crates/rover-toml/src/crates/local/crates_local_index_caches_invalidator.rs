//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/crates/local/CratesLocalIndexCachesInvalidator.kt

use super::crates_local_index_service_impl::CratesLocalIndexServiceImpl;

#[derive(Debug, Clone, Copy, Default)]
pub struct CratesLocalIndexCachesInvalidator;

impl CratesLocalIndexCachesInvalidator {
    pub fn invalidate_caches(&self) {
        if let Err(e) = CratesLocalIndexServiceImpl::invalidate_caches() {
            tracing::warn!("{e}");
        }
    }
}
