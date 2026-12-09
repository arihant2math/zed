//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/thir/ThirPat.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsEnumItem, RsPat, RsPatBinding, RsSelfParameter};
use smol_str::SmolStr;

use crate::mir::schemas::MirSpan;
use crate::psi::element::{AnyRsElement, PsiNode};
use crate::thir::{LocalVar, MirFieldIndex, MirVariantIndex, ThirBindingMode, ThirError};
use crate::types::ty::{Mutability, Ty};

// https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_middle/src/thir.rs#L585
/// See also [`crate::check_match::PatternKind`].
#[derive(Debug, Clone)]
pub struct ThirPat {
    pub ty: Ty,
    pub source: MirSpan,
    pub kind: ThirPatKind,
}

#[derive(Debug, Clone)]
pub enum ThirPatKind {
    Wild,
    AscribeUserType,
    Binding {
        mutability: Mutability,
        name: SmolStr,
        mode: ThirBindingMode,
        variable: LocalVar,
        var_ty: Ty,
        subpattern: Option<Box<ThirPat>>,
        is_primary: bool,
    },
    Variant {
        item: PsiNode<RsEnumItem>,
        variant_index: MirVariantIndex,
        subpatterns: Vec<ThirFieldPat>,
    },
    /// `(...)`, `Foo(...)`, `Foo{...}`, or `Foo`, where `Foo` is a variant name from an ADT with
    /// a single variant.
    Leaf {
        subpatterns: Vec<ThirFieldPat>,
    },
    Deref {
        subpattern: Box<ThirPat>,
    },
    Const,
    Range,
    Slice,
    Array,
    Or,
}

impl ThirPat {
    pub fn new(kind: ThirPatKind, ty: Ty, source: MirSpan) -> ThirPat {
        ThirPat { ty, source, kind }
    }

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/thir/pattern/mod.rs#L211
    /// See also `pat_kind` in [`crate::check_match::check_match_utils`].
    pub fn from_rs_pat(db: &RoverDb, pattern: &PsiNode<RsPat>) -> Result<ThirPat, ThirError> {
        todo!()
    }

    pub fn from_rs_self_parameter(db: &RoverDb, self_: &PsiNode<RsSelfParameter>) -> ThirPat {
        todo!()
    }

    fn lower_pat_ident(
        db: &RoverDb,
        binding: &PsiNode<RsPatBinding>,
        ty: Ty,
        span: MirSpan,
    ) -> Result<ThirPat, ThirError> {
        todo!()
    }

    fn lower_tuple_subpats(
        db: &RoverDb,
        pats: &[PsiNode<RsPat>],
        expected_len: usize,
    ) -> Result<Vec<ThirFieldPat>, ThirError> {
        todo!()
    }

    fn lower_variant_or_leaf(
        db: &RoverDb,
        item: &AnyRsElement,
        span: MirSpan,
        ty: Ty,
        subpatterns: Vec<ThirFieldPat>,
    ) -> Result<ThirPat, ThirError> {
        todo!()
    }
}

#[derive(Debug, Clone)]
pub struct ThirFieldPat {
    pub field: MirFieldIndex,
    pub pattern: ThirPat,
}

pub trait ThirPatExt {
    fn simple_ident(&self) -> Option<SmolStr>;
}

impl ThirPatExt for ThirPat {
    fn simple_ident(&self) -> Option<SmolStr> {
        match &self.kind {
            ThirPatKind::Binding {
                name,
                mode: ThirBindingMode::ByValue,
                subpattern: None,
                ..
            } => Some(name.clone()),
            _ => None,
        }
    }
}
