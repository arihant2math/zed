//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/building/LocalsBuilder.kt

use std::ops::Index;

use crate::mir::schemas::{MirBlockTailInfo, MirLocal, MirLocalInfo, MirPlace, MirSourceInfo};
use crate::types::ty::{Mutability, Ty};

#[derive(Debug, Clone)]
pub struct LocalsBuilder {
    locals: Vec<MirLocal>,
}

impl LocalsBuilder {
    pub fn new(return_ty: Ty, return_source: MirSourceInfo) -> LocalsBuilder {
        let mut builder = LocalsBuilder { locals: Vec::new() };
        builder.allocate_return_local(return_ty, return_source);
        builder
    }

    pub fn return_place(&self) -> MirPlace {
        MirPlace {
            local: self.locals[0].clone(),
            projections: Vec::new(),
        }
    }

    /// Replaces the local stored at `index`.
    pub fn update(
        &mut self,
        index: usize,
        mutability: Mutability,
        source: MirSourceInfo,
        local_info: MirLocalInfo,
    ) {
        self.locals[index] = self.locals[index].copy(mutability, source, local_info);
    }

    pub fn new_local(
        &mut self,
        mutability: Mutability,
        internal: bool,
        local_info: Option<MirLocalInfo>,
        block_tail: Option<MirBlockTailInfo>,
        ty: Ty,
        source: MirSourceInfo,
    ) -> MirLocal {
        let local = MirLocal {
            index: self.locals.len(),
            mutability,
            internal,
            local_info,
            block_tail,
            ty,
            source,
        };
        self.locals.push(local.clone());
        local
    }

    pub fn build(&self) -> Vec<MirLocal> {
        self.locals.clone()
    }

    fn allocate_return_local(&mut self, ty: Ty, source: MirSourceInfo) -> MirLocal {
        self.new_local(Mutability::Mutable, false, None, None, ty, source)
    }
}

impl Index<usize> for LocalsBuilder {
    type Output = MirLocal;

    fn index(&self, index: usize) -> &MirLocal {
        &self.locals[index]
    }
}
