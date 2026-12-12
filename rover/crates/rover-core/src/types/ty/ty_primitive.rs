//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/ty/TyPrimitive.kt
//!
//! Primitive ("atomic") types. Unlike the reference, tuples and arrays are not primitive.

use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsPath, RsPathType};
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::red::SyntaxToken;

use crate::psi::element::{AnyRsElement, AnyRsMod, PsiElement, PsiNode};
use crate::psi::ext::{RsPathExt, RsReferenceElement, RsReferenceElementBase};
use crate::resolve::ref_::RsPathReference;
use crate::resolve::rs_path_resolve_result::RsPathResolveResult;
use crate::types::ty::ty::{Ty, TyFloat, TyInteger, TyKind};

/// The kind of a primitive type, ignoring the type alias it may be written through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TyPrimitive {
    Bool,
    Char,
    Unit,
    /// The `!` type, e.g. of a diverging call.
    Never,
    Str,
    Integer(TyInteger),
    Float(TyFloat),
}

impl TyPrimitive {
    pub fn name(self) -> &'static str {
        match self {
            TyPrimitive::Bool => "bool",
            TyPrimitive::Char => "char",
            TyPrimitive::Unit => "unit",
            TyPrimitive::Never => "never",
            TyPrimitive::Str => "str",
            TyPrimitive::Integer(it) => it.name(),
            TyPrimitive::Float(it) => it.name(),
        }
    }

    /// Whether this is an integer or a float (IntelliJ-Rust's `TyNumeric`).
    pub fn is_numeric(self) -> bool {
        matches!(self, TyPrimitive::Integer(_) | TyPrimitive::Float(_))
    }

    pub fn to_ty(self) -> Ty {
        match self {
            TyPrimitive::Bool => Ty::bool(),
            TyPrimitive::Char => Ty::char(),
            TyPrimitive::Unit => Ty::unit(),
            TyPrimitive::Never => Ty::never(),
            TyPrimitive::Str => Ty::str(),
            TyPrimitive::Integer(it) => Ty::integer(it),
            TyPrimitive::Float(it) => Ty::float(it),
        }
    }

    /// The primitive type `path` refers to, if it is an unqualified primitive type name used as
    /// a type or a path qualifier.
    ///
    /// With `check_resolve`, the path must not resolve to anything else, e.g. to `struct u8;`
    /// (or, when used as a type, to anything but a module). `given_resolve_result` is used
    /// instead of resolving the path if present.
    pub fn from_path(
        db: &RoverDb,
        path: &PsiNode<RsPath>,
        check_resolve: bool,
        given_resolve_result: Option<&[RsPathResolveResult<AnyRsElement>]>,
    ) -> Option<TyPrimitive> {
        let name = RsReferenceElementBase::reference_name(path, db)?;
        let result = TyPrimitive::from_name(&name)?;

        if RsPathExt::has_colon_colon(path, db) || path.type_qual(db).is_some() {
            return None;
        }
        let parent = path.parent(db)?;
        let is_type = RsPathType::can_cast(parent.raw_kind());
        if !is_type && !RsPath::can_cast(parent.raw_kind()) {
            return None;
        }

        if check_resolve {
            let resolved_to = match given_resolve_result {
                Some(it) => it.to_vec(),
                None => path.reference(db)?.raw_multi_resolve(db),
            };
            // A type argument path is also resolved in the value namespace, whose items don't
            // shadow primitive types: `usize` is a type in `Result<usize, ()>` even next to
            // `fn usize()`
            if is_type
                && resolved_to.iter().any(|it| {
                    let kind = it.element.raw_kind();
                    !AnyRsMod::can_cast(kind) && !is_value_item(kind)
                })
            {
                return None;
            }
            if !is_type && !resolved_to.is_empty() {
                return None;
            }
        }

        Some(result)
    }

    fn from_name(name: &str) -> Option<TyPrimitive> {
        if let Some(it) = TyInteger::from_name(name) {
            return Some(TyPrimitive::Integer(it));
        }
        if let Some(it) = TyFloat::from_name(name) {
            return Some(TyPrimitive::Float(it));
        }
        match name {
            "bool" => Some(TyPrimitive::Bool),
            "char" => Some(TyPrimitive::Char),
            "str" => Some(TyPrimitive::Str),
            _ => None,
        }
    }
}

impl From<TyPrimitive> for Ty {
    fn from(it: TyPrimitive) -> Ty {
        it.to_ty()
    }
}

impl Ty {
    /// The primitive kind of this type, if it is primitive.
    pub fn as_primitive(&self) -> Option<TyPrimitive> {
        match self.kind() {
            TyKind::Bool(_) => Some(TyPrimitive::Bool),
            TyKind::Char(_) => Some(TyPrimitive::Char),
            TyKind::Unit(_) => Some(TyPrimitive::Unit),
            TyKind::Never => Some(TyPrimitive::Never),
            TyKind::Str(_) => Some(TyPrimitive::Str),
            TyKind::Integer(it, _) => Some(TyPrimitive::Integer(*it)),
            TyKind::Float(it, _) => Some(TyPrimitive::Float(*it)),
            _ => None,
        }
    }
}

impl TyInteger {
    /// The type named by the suffix of an integer literal, e.g. `u8` for `1u8`.
    pub fn from_suffixed_literal(literal: &SyntaxToken) -> Option<TyInteger> {
        let text = literal.text();
        TyInteger::VALUES
            .into_iter()
            .find(|it| text.ends_with(it.name()))
    }
}

impl TyFloat {
    /// The type named by the suffix of a float literal, e.g. `f32` for `1.0f32`.
    pub fn from_suffixed_literal(literal: &SyntaxToken) -> Option<TyFloat> {
        let text = literal.text();
        TyFloat::VALUES
            .into_iter()
            .find(|it| text.ends_with(it.name()))
    }
}

/// Whether an item of the kind is in the value namespace only.
fn is_value_item(kind: RawSyntaxKind) -> bool {
    matches!(
        SyntaxKind::from_raw(kind),
        Some(SyntaxKind::FUNCTION | SyntaxKind::CONSTANT | SyntaxKind::CONST_PARAMETER)
    )
}
