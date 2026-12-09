//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsValueParameter.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsPat, RsPatField, RsValueParameter};
use smol_str::SmolStr;

use crate::psi::element::PsiNode;

pub trait RsValueParameterExt {
    /// A short presentation of the pattern, from the stub when available.
    fn pat_text(&self, db: &RoverDb) -> Option<SmolStr>;
}

impl RsValueParameterExt for PsiNode<RsValueParameter> {
    fn pat_text(&self, db: &RoverDb) -> Option<SmolStr> {
        todo!()
    }
}

/// A short presentation of a pattern: nested patterns presented recursively, bindings by
/// name.
fn presentable_text(db: &RoverDb, pat: &PsiNode<RsPat>) -> String {
    todo!()
}

fn pat_field_presentable_text(db: &RoverDb, field: &PsiNode<RsPatField>) -> String {
    todo!()
}
