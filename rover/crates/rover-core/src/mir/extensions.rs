//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/Extensions.kt

use std::sync::Arc;

use rover_db::RoverDb;
use rover_db::cache::{CacheKey, CacheNs};

use crate::mir::mir_builder::MirBuilder;
use crate::mir::schemas::impls::MirBodyImpl;
use crate::psi::element::AnyRsInferenceContextOwner;
use crate::psi::ext::RsInferenceContextOwnerExt;

const MIR_KEY: CacheNs = CacheNs::new("org.rust.lang.core.mir.MIR_KEY");

pub trait ExtensionsExt {
    /// The MIR of a function or a constant, or `None` if it can't be built.
    fn mir_body(&self, db: &RoverDb) -> Option<Arc<MirBodyImpl>>;
}

impl ExtensionsExt for AnyRsInferenceContextOwner {
    fn mir_body(&self, db: &RoverDb) -> Option<Arc<MirBodyImpl>> {
        let key = CacheKey::new(MIR_KEY, self.node_key());
        let deps = self.create_cached_result(db, ()).1;
        db.cached(key, deps, || {
            let body = match self {
                AnyRsInferenceContextOwner::Function(function) => {
                    MirBuilder::build_rs_function(db, function)
                }
                AnyRsInferenceContextOwner::Constant(constant) => {
                    MirBuilder::build_rs_constant(db, constant)
                }
                _ => return None,
            };
            body.ok().map(Arc::new)
        })
    }
}
