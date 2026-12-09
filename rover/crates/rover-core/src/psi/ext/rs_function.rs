//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsFunction.kt

use std::sync::Arc;

use rover_base::icons::RsIcon;
use rover_base::mod_tracker::AtomicModificationCounter;
use rover_db::{GlobalSearchScope, RoverDb};
use rover_syntax::ast_traits::{AstNode, support};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsBlock, RsCallExpr, RsExternAbi, RsFunction, RsMethodCall, RsPath, RsSelfParameter,
    RsValueParameter,
};
use rover_syntax::literal::MacroBraces;
use rover_syntax::red::SyntaxToken;
use rover_syntax::token_set::TokenSet;
use smol_str::SmolStr;

use crate::psi::element::{AnyRsElement, PsiNode, RsNode};
use crate::psi::ext::{
    QueryAttributes, RsAbstractable, RsModificationTrackerOwner, RsUnsafetyOwner,
    StubbedAttributeProperty,
};
use crate::stubs::common::RsMetaItemPsiOrStub;
use crate::stubs::stub_implementations::{RsFunctionStub, RsStubNode};
use crate::types::ty::Ty;

impl RsAbstractable for PsiNode<RsFunction> {
    fn is_abstract(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn icon(&self, db: &RoverDb, flags: u32, allow_name_resolution: bool) -> RsIcon {
        todo!()
    }
}

impl RsUnsafetyOwner for PsiNode<RsFunction> {
    fn unsafe_(&self, db: &RoverDb) -> Option<SyntaxToken> {
        todo!()
    }

    fn is_unsafe(&self, db: &RoverDb) -> bool {
        todo!()
    }
}

impl RsModificationTrackerOwner for PsiNode<RsFunction> {
    fn modification_tracker(&self, db: &RoverDb) -> Arc<AtomicModificationCounter> {
        todo!()
    }

    /// Increments the local counter if `element` is inside the body and contains no items or
    /// macros.
    fn inc_modification_count(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
        todo!()
    }
}

pub trait RsFunctionExt {
    fn block(&self, db: &RoverDb) -> Option<PsiNode<RsBlock>>;

    /// Whether the function is an associated function without a `self` parameter.
    fn is_assoc_fn(&self, db: &RoverDb) -> bool;

    /// Whether the function is an associated function with a `self` parameter.
    fn is_method(&self, db: &RoverDb) -> bool;

    fn is_test(&self, db: &RoverDb) -> bool;

    /// Whether the function is the entry point of a binary crate.
    fn is_main(&self, db: &RoverDb) -> bool;

    fn is_bench(&self, db: &RoverDb) -> bool;

    fn is_const(&self, db: &RoverDb) -> bool;

    /// Whether the function is `extern` or declared in an `extern` block.
    fn is_actually_extern(&self, db: &RoverDb) -> bool;

    fn is_extern(&self, db: &RoverDb) -> bool;

    fn is_variadic(&self, db: &RoverDb) -> bool;

    /// The ABI string literal of the function or of its `extern` block.
    fn literal_abi_name(&self, db: &RoverDb) -> Option<SmolStr>;

    /// The ABI of the function: the literal one, `C` for `extern` without a literal, `Rust`
    /// otherwise.
    fn actual_abi_name(&self, db: &RoverDb) -> SmolStr;

    fn is_c_or_cdecl_abi(&self, db: &RoverDb) -> bool {
        matches!(self.actual_abi_name(db).as_str(), "C" | "cdecl")
    }

    /// The value parameters that exist after cfg expansion.
    fn value_parameters(&self, db: &RoverDb) -> Vec<PsiNode<RsValueParameter>>;

    fn raw_value_parameters(&self, db: &RoverDb) -> Vec<PsiNode<RsValueParameter>>;

    fn self_parameter(&self, db: &RoverDb) -> Option<PsiNode<RsSelfParameter>>;

    /// The `default` keyword.
    fn default(&self, db: &RoverDb) -> Option<SyntaxToken>;

    fn is_async(&self, db: &RoverDb) -> bool;

    fn has_self_parameters(&self, db: &RoverDb) -> bool;

    /// A description of the function for messages, like ``Method `foo` ``.
    fn title(&self, db: &RoverDb) -> String;

    /// The return type without normalization, `()` if there is none.
    fn raw_return_type(&self, db: &RoverDb) -> Ty;

    /// The normalized return type, `()` if there is none.
    fn norm_return_type(&self, db: &RoverDb) -> Ty;

    /// The `extern` ABI of the function or of its `extern` block.
    fn abi(&self, db: &RoverDb) -> Option<PsiNode<RsExternAbi>>;

    /// The signature of the function: `const`, name, generic parameters, parameters and
    /// return type.
    fn declaration(&self, db: &RoverDb) -> String;

    /// Whether the function is unsafe or is an unsafe function of an `extern` block.
    fn is_actually_unsafe(&self, db: &RoverDb) -> bool;

    /// Whether the function is declared in an `extern "rust-intrinsic"` block.
    fn is_intrinsic(&self, db: &RoverDb) -> bool;

    /// `#[proc_macro]`
    fn is_bang_proc_macro_def(&self, db: &RoverDb) -> bool;

    /// `#[proc_macro_attribute]`
    fn is_attribute_proc_macro_def(&self, db: &RoverDb) -> bool;

    /// `#[proc_macro_derive]`
    fn is_custom_derive_proc_macro_def(&self, db: &RoverDb) -> bool;

    fn is_proc_macro_def(&self, db: &RoverDb) -> bool;

    /// The name of the procedural macro the function defines: the function name for bang and
    /// attribute macros, the derive name for custom derives.
    fn proc_macro_name(&self, db: &RoverDb) -> Option<SmolStr>;

    /// The braces a procedural macro defined by the function is called with in its docs.
    fn preferred_braces(&self, db: &RoverDb) -> MacroBraces;

    /// The calls `foo(...)` of the function.
    fn find_function_calls(
        &self,
        db: &RoverDb,
        scope: Option<GlobalSearchScope>,
    ) -> Vec<PsiNode<RsCallExpr>>;

    /// The method calls `x.foo(...)` of the function.
    fn find_method_calls(
        &self,
        db: &RoverDb,
        scope: Option<GlobalSearchScope>,
    ) -> Vec<PsiNode<RsMethodCall>>;

    /// The paths referring to the function outside of calls.
    fn find_reference_usages(
        &self,
        db: &RoverDb,
        scope: Option<GlobalSearchScope>,
    ) -> Vec<PsiNode<RsPath>>;

    /// The function calls, method calls and other references.
    fn find_usages(&self, db: &RoverDb, scope: Option<GlobalSearchScope>) -> Vec<AnyRsElement>;

    /// The name of the function itself, even if it defines a custom derive with another name.
    fn function_name(&self, db: &RoverDb) -> Option<SmolStr>;

    /// The first keyword of the function, the visibility or `fn`.
    fn first_keyword(&self, db: &RoverDb) -> rover_syntax::red::SyntaxElement;

    /// The `async` keyword.
    fn async_(&self, db: &RoverDb) -> Option<SyntaxToken>;
}

impl RsFunctionExt for PsiNode<RsFunction> {
    fn block(&self, db: &RoverDb) -> Option<PsiNode<RsBlock>> {
        self.stub_child(db, |node| support::child(node.syntax()))
    }

    fn is_assoc_fn(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn is_method(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn is_test(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn is_main(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn is_bench(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn is_const(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn is_actually_extern(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn is_extern(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn is_variadic(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn literal_abi_name(&self, db: &RoverDb) -> Option<SmolStr> {
        todo!()
    }

    fn actual_abi_name(&self, db: &RoverDb) -> SmolStr {
        todo!()
    }

    fn value_parameters(&self, db: &RoverDb) -> Vec<PsiNode<RsValueParameter>> {
        todo!()
    }

    fn raw_value_parameters(&self, db: &RoverDb) -> Vec<PsiNode<RsValueParameter>> {
        self.value_parameter_list(db)
            .map(|list| list.value_parameter_list(db))
            .unwrap_or_default()
    }

    fn self_parameter(&self, db: &RoverDb) -> Option<PsiNode<RsSelfParameter>> {
        self.value_parameter_list(db)?.self_parameter(db)
    }

    fn default(&self, db: &RoverDb) -> Option<SyntaxToken> {
        todo!()
    }

    fn is_async(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn has_self_parameters(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn title(&self, db: &RoverDb) -> String {
        todo!()
    }

    fn raw_return_type(&self, db: &RoverDb) -> Ty {
        todo!()
    }

    fn norm_return_type(&self, db: &RoverDb) -> Ty {
        todo!()
    }

    fn abi(&self, db: &RoverDb) -> Option<PsiNode<RsExternAbi>> {
        todo!()
    }

    fn declaration(&self, db: &RoverDb) -> String {
        todo!()
    }

    fn is_actually_unsafe(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn is_intrinsic(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn is_bang_proc_macro_def(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn is_attribute_proc_macro_def(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn is_custom_derive_proc_macro_def(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn is_proc_macro_def(&self, db: &RoverDb) -> bool {
        IS_PROC_MACRO_DEF_PROP.get_by_psi(db, self)
    }

    fn proc_macro_name(&self, db: &RoverDb) -> Option<SmolStr> {
        todo!()
    }

    fn preferred_braces(&self, db: &RoverDb) -> MacroBraces {
        todo!()
    }

    fn find_function_calls(
        &self,
        db: &RoverDb,
        scope: Option<GlobalSearchScope>,
    ) -> Vec<PsiNode<RsCallExpr>> {
        todo!()
    }

    fn find_method_calls(
        &self,
        db: &RoverDb,
        scope: Option<GlobalSearchScope>,
    ) -> Vec<PsiNode<RsMethodCall>> {
        todo!()
    }

    fn find_reference_usages(
        &self,
        db: &RoverDb,
        scope: Option<GlobalSearchScope>,
    ) -> Vec<PsiNode<RsPath>> {
        todo!()
    }

    fn find_usages(&self, db: &RoverDb, scope: Option<GlobalSearchScope>) -> Vec<AnyRsElement> {
        todo!()
    }

    fn function_name(&self, db: &RoverDb) -> Option<SmolStr> {
        todo!()
    }

    fn first_keyword(&self, db: &RoverDb) -> rover_syntax::red::SyntaxElement {
        todo!()
    }

    fn async_(&self, db: &RoverDb) -> Option<SyntaxToken> {
        todo!()
    }
}

/// The name identifier of a custom derive: `Foo` in `#[proc_macro_derive(Foo)]`.
fn derive_proc_macro_name_identifier(
    db: &RoverDb,
    function: &PsiNode<RsFunction>,
) -> Option<SyntaxToken> {
    todo!()
}

/// The intrinsics that are safe to call, hardcoded in the compiler.
const SAFE_INTRINSICS: &[&str] = &[
    "abort",
    "size_of",
    "min_align_of",
    "needs_drop",
    "caller_location",
    "add_with_overflow",
    "sub_with_overflow",
    "mul_with_overflow",
    "wrapping_add",
    "wrapping_sub",
    "wrapping_mul",
    "saturating_add",
    "saturating_sub",
    "rotate_left",
    "rotate_right",
    "ctpop",
    "ctlz",
    "cttz",
    "bswap",
    "bitreverse",
    "discriminant_value",
    "type_id",
    "likely",
    "unlikely",
    "ptr_guaranteed_eq",
    "ptr_guaranteed_ne",
    "minnumf32",
    "minnumf64",
    "maxnumf32",
    "rustc_peek",
    "maxnumf64",
    "type_name",
    "forget",
    "black_box",
    "variant_count",
];

/// The tokens a function can start with before `fn`.
const RS_FN_KEYWORDS: TokenSet = TokenSet::new(&[
    SyntaxKind::VIS.raw(),
    SyntaxKind::DEFAULT.raw(),
    SyntaxKind::ASYNC.raw(),
    SyntaxKind::CONST.raw(),
    SyntaxKind::UNSAFE.raw(),
    SyntaxKind::EXTERN_ABI.raw(),
]);

pub static IS_PROC_MACRO_DEF_PROP: StubbedAttributeProperty<RsFunction> =
    StubbedAttributeProperty::new(
        is_proc_macro_def_psi,
        is_proc_macro_def_stub,
        RsFunctionStub::may_be_proc_macro_def,
    );

fn is_proc_macro_def_psi(
    db: &RoverDb,
    attrs: &QueryAttributes<PsiNode<rover_syntax::generated::nodes::RsMetaItem>>,
) -> bool {
    attrs.is_proc_macro_def(db)
}

fn is_proc_macro_def_stub(db: &RoverDb, attrs: &QueryAttributes<RsStubNode<'_>>) -> bool {
    attrs.is_proc_macro_def(db)
}

pub trait RsFunctionQueryAttributesExt {
    /// `#[proc_macro_derive]`
    fn is_custom_derive_proc_macro_def(&self, db: &RoverDb) -> bool;

    /// `#[proc_macro]`, `#[proc_macro_attribute]` or `#[proc_macro_derive]`
    fn is_proc_macro_def(&self, db: &RoverDb) -> bool;
}

impl<T: RsMetaItemPsiOrStub + Clone> RsFunctionQueryAttributesExt for QueryAttributes<T> {
    fn is_custom_derive_proc_macro_def(&self, db: &RoverDb) -> bool {
        self.has_attribute(db, "proc_macro_derive")
    }

    fn is_proc_macro_def(&self, db: &RoverDb) -> bool {
        self.has_any_of_attributes(
            db,
            &["proc_macro", "proc_macro_attribute", "proc_macro_derive"],
        )
    }
}

/// Whether the attributes are those of a test: an attribute whose path mentions `test`, or
/// `#[quickcheck]`.
fn is_test_attrs<T: RsMetaItemPsiOrStub + Clone>(db: &RoverDb, attrs: &QueryAttributes<T>) -> bool {
    todo!()
}
