//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/regions/Region.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/regions/ReEarlyBound.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/regions/ReStatic.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/regions/ReUnknown.kt
//!
//! Regions, also known as lifetimes. The name is inspired by the Rust compiler.

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsLifetimeParameter;

use crate::psi::completion_utils::original_or_self;
use crate::psi::element::PsiNode;
use crate::types::ty::ty::{Kind, TypeFlags, TypeFoldable, TypeFolder, TypeVisitable, TypeVisitor};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[allow(clippy::enum_variant_names)]
pub enum Region {
    /// A region bound in a type or fn declaration, substituted "early", i.e. at the same time
    /// as type parameters.
    ReEarlyBound(ReEarlyBound),
    /// Static data that has an "infinite" lifetime. Top in the region lattice.
    ReStatic,
    ReUnknown,
}

impl Region {
    pub fn is_static(&self) -> bool {
        matches!(self, Region::ReStatic)
    }

    pub fn is_unknown(&self) -> bool {
        matches!(self, Region::ReUnknown)
    }
}

impl Kind for Region {
    fn flags(&self) -> TypeFlags {
        match self {
            Region::ReEarlyBound(_) => TypeFlags::HAS_RE_EARLY_BOUND,
            Region::ReStatic | Region::ReUnknown => TypeFlags::empty(),
        }
    }
}

impl TypeVisitable for Region {
    fn super_visit_with<V: TypeVisitor>(&self, visitor: &mut V) -> bool {
        visitor.visit_region(self)
    }
}

impl TypeFoldable for Region {
    fn super_fold_with<F: TypeFolder>(&self, folder: &mut F) -> Region {
        folder.fold_region(self.clone())
    }
}

/// The region of a lifetime parameter, e.g. `'a` in `struct S<'a>`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ReEarlyBound {
    pub parameter: PsiNode<RsLifetimeParameter>,
}

impl ReEarlyBound {
    /// The same parameters from original and copy files (in completion) are treated as equal.
    pub fn new(db: &RoverDb, parameter: &PsiNode<RsLifetimeParameter>) -> ReEarlyBound {
        ReEarlyBound {
            parameter: original_or_self(db, parameter),
        }
    }
}

impl From<ReEarlyBound> for Region {
    fn from(it: ReEarlyBound) -> Region {
        Region::ReEarlyBound(it)
    }
}
