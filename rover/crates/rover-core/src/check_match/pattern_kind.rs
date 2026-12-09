//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/checkMatch/PatternKind.kt

use rover_syntax::generated::nodes::{RsEnumItem, RsEnumVariant};
use smol_str::SmolStr;

use crate::check_match::pattern::Pattern;
use crate::psi::element::PsiNode;
use crate::types::consts::const_::ConstExprValue;
use crate::types::ty::ty::Ty;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PatternKind {
    Wild,

    /// `x`, `ref x`, `x @ P`, etc
    Binding {
        ty: Ty,
        name: SmolStr,
    },

    /// `Foo(...)` or `Foo{...}` or `Foo`, where `Foo` is a variant name from an adt with >1 variants
    /// (only enums)
    Variant {
        item: PsiNode<RsEnumItem>,
        variant: PsiNode<RsEnumVariant>,
        sub_patterns: Vec<Pattern>,
    },

    /// `(...)`, `Foo(...)`, `Foo{...}`, or `Foo`, where `Foo` is a variant name from an adt with 1
    /// variant (structs or enums)
    Leaf {
        sub_patterns: Vec<Pattern>,
    },

    /// `&P`, `&mut P`, etc
    Deref {
        sub_pattern: Box<Pattern>,
    },

    Const {
        value: ConstExprValue,
    },

    Range {
        lc: ConstExprValue,
        rc: ConstExprValue,
        is_inclusive: bool,
    },

    /// Matches against a slice, checking the length and extracting elements.
    /// Irrefutable when there is a slice pattern and both `prefix` and `suffix` are empty,
    /// e.g. `&[ref xs..]`
    Slice(SliceField),

    /// Fixed match against an array, irrefutable
    Array(SliceField),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SliceField {
    pub prefix: Vec<Pattern>,
    pub slice: Option<Box<Pattern>>,
    pub suffix: Vec<Pattern>,
}
