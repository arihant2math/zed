//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/MirLocal.kt

use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::Deref;
use std::sync::Arc;

use crate::mir::schemas::{MirBlockTailInfo, MirLocalInfo, MirPlace, MirSourceInfo};
use crate::mir::with_index::WithIndex;
use crate::types::ty::{Mutability, Ty};

/// A local variable or temporary of a MIR body: a cheap handle compared by identity.
#[derive(Clone)]
pub struct MirLocal(Arc<MirLocalData>);

#[derive(Debug)]
pub struct MirLocalData {
    pub index: usize,
    pub mutability: Mutability,
    pub internal: bool,
    pub local_info: Option<MirLocalInfo>,
    pub block_tail: Option<MirBlockTailInfo>,
    pub ty: Ty,
    pub source: MirSourceInfo,
}

impl MirLocal {
    pub fn new(
        index: usize,
        mutability: Mutability,
        internal: bool,
        local_info: Option<MirLocalInfo>,
        block_tail: Option<MirBlockTailInfo>,
        ty: Ty,
        source: MirSourceInfo,
    ) -> MirLocal {
        MirLocal(Arc::new(MirLocalData {
            index,
            mutability,
            internal,
            local_info,
            block_tail,
            ty,
            source,
        }))
    }

    /// A placeholder local; its index is `usize::MAX`, so it never names a local of a body.
    pub fn fake() -> MirLocal {
        MirLocal::new(
            usize::MAX,
            Mutability::Mutable,
            true,
            None,
            None,
            Ty::unknown(),
            MirSourceInfo::fake(),
        )
    }

    /// Returns `true` if this is a reference to a thread-local static item that is used to
    /// access that static.
    pub fn is_ref_to_thread_local(&self) -> bool {
        matches!(
            self.local_info,
            Some(MirLocalInfo::StaticRef {
                is_thread_local: true
            })
        )
    }

    /// Returns `true` if this is a reference to a static item that is used to access that static.
    pub fn is_ref_to_static(&self) -> bool {
        matches!(self.local_info, Some(MirLocalInfo::StaticRef { .. }))
    }

    pub fn copy(
        &self,
        mutability: Mutability,
        source: MirSourceInfo,
        local_info: MirLocalInfo,
    ) -> MirLocal {
        MirLocal::new(
            self.index,
            mutability,
            self.internal,
            Some(local_info),
            self.block_tail.clone(),
            self.ty.clone(),
            source,
        )
    }

    pub fn into_place(self) -> MirPlace {
        MirPlace::new(self, Vec::new())
    }
}

impl Deref for MirLocal {
    type Target = MirLocalData;

    fn deref(&self) -> &MirLocalData {
        &self.0
    }
}

impl WithIndex for MirLocal {
    fn index(&self) -> usize {
        self.0.index
    }
}

impl PartialEq for MirLocal {
    fn eq(&self, other: &MirLocal) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for MirLocal {}

impl Hash for MirLocal {
    fn hash<H: Hasher>(&self, state: &mut H) {
        Arc::as_ptr(&self.0).hash(state);
    }
}

impl fmt::Debug for MirLocal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "_{}: {:?}", self.0.index, self.0.ty)
    }
}

impl fmt::Display for MirLocal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}
