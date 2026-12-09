//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/thir/LocalVar.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsPatBinding, RsSelfParameter};
use smol_str::SmolStr;

use crate::psi::element::PsiNode;
use crate::psi::ext::*;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum LocalVar {
    FromPatBinding(PsiNode<RsPatBinding>),
    FromSelfParameter(PsiNode<RsSelfParameter>),
}

impl LocalVar {
    /// The name of the variable, used for better internal error reporting.
    pub fn name(&self, db: &RoverDb) -> SmolStr {
        match self {
            LocalVar::FromPatBinding(pat) => pat.name(db).unwrap_or_default(),
            LocalVar::FromSelfParameter(_) => SmolStr::new_static("self"),
        }
    }
}

impl From<PsiNode<RsPatBinding>> for LocalVar {
    fn from(pat: PsiNode<RsPatBinding>) -> LocalVar {
        LocalVar::FromPatBinding(pat)
    }
}

impl From<PsiNode<RsSelfParameter>> for LocalVar {
    fn from(self_: PsiNode<RsSelfParameter>) -> LocalVar {
        LocalVar::FromSelfParameter(self_)
    }
}
