//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsPat.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsPat, RsPatBinding, RsPath};

use crate::psi::element::PsiNode;

pub trait RsPatExt {
    /// Whether the pattern matches any value of its type.
    fn is_irrefutable(&self, db: &RoverDb) -> bool;

    /// The pattern inside any number of single-element tuple patterns.
    fn skip_unnecessary_tup_down(&self, db: &RoverDb) -> PsiNode<RsPat>;
}

impl RsPatExt for PsiNode<RsPat> {
    fn is_irrefutable(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn skip_unnecessary_tup_down(&self, db: &RoverDb) -> PsiNode<RsPat> {
        todo!()
    }
}

/// Whether the path of a struct or tuple struct pattern refers to a struct or to the only
/// variant of an enum.
fn is_path_irrefutable(db: &RoverDb, path: &PsiNode<RsPath>) -> bool {
    todo!()
}

/// Whether a binding pattern is not a constant and not a variant of an enum with several
/// variants.
fn is_binding_irrefutable(db: &RoverDb, binding: &PsiNode<RsPatBinding>) -> bool {
    todo!()
}
