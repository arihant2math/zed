//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsLookupElement.kt

use std::sync::Arc;

use rover_base::user_data::Key;

use crate::framework::completion::LookupElement;

/// The [`RsLookupElementProperties`] of a lookup element, stored in its user data.
pub static RS_LOOKUP_ELEMENT_PROPERTIES: Key<RsLookupElementProperties> =
    Key::new("RS_LOOKUP_ELEMENT_PROPERTIES");

/// A lookup element decorated with the properties the Rust completion weighers sort by.
#[derive(Debug)]
pub struct RsLookupElement {
    pub delegate: LookupElement,
    pub props: RsLookupElementProperties,
}

impl RsLookupElement {
    pub fn new(delegate: LookupElement, props: RsLookupElementProperties) -> RsLookupElement {
        RsLookupElement { delegate, props }
    }

    /// The properties of `element` if it was created from an [`RsLookupElement`].
    pub fn props_of(element: &LookupElement) -> Option<Arc<RsLookupElementProperties>> {
        element.user_data().get(&RS_LOOKUP_ELEMENT_PROPERTIES)
    }
}

impl From<RsLookupElement> for LookupElement {
    fn from(element: RsLookupElement) -> LookupElement {
        let RsLookupElement { delegate, props } = element;
        delegate
            .user_data()
            .put(&RS_LOOKUP_ELEMENT_PROPERTIES, props);
        delegate
    }
}

/// Some known lookup element properties used in completion sorting, see
/// `crate::completion::sort::RS_COMPLETION_WEIGHERS`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct RsLookupElementProperties {
    /// `true` if the lookup element is created by [`RsImplTraitMemberCompletionProvider`] or
    /// [`RsFnMainCompletionProvider`]. This kind of completion suggests an entire item (e.g. a
    /// trait member).
    ///
    /// [`RsImplTraitMemberCompletionProvider`]: crate::completion::RsImplTraitMemberCompletionProvider
    /// [`RsFnMainCompletionProvider`]: crate::completion::RsFnMainCompletionProvider
    pub is_full_line_completion: bool,

    /// [`KeywordKind::NotAKeyword`] if the lookup element is *not* a keyword, another
    /// [`KeywordKind`] variant if it *is* a keyword.
    pub keyword_kind: KeywordKind,

    /// `false` if the lookup element is a method that has a `self` type incompatible with the
    /// receiver type, for example when `self` has `&mut T` type and the receiver has `&T` type.
    ///
    /// ```rust,ignore
    /// struct S;
    /// impl S {
    ///     fn foo(&mut self) {} // is_self_type_compatible = false
    ///     fn foo(&self) {}     // is_self_type_compatible = true
    /// }
    /// fn foo(a: &S) {
    ///     a. // <-- complete here
    /// }
    /// ```
    pub is_self_type_compatible: bool,

    /// `true` if after insertion of the lookup element it will form an expression with a type
    /// that conforms to the expected type of that expression.
    ///
    /// ```rust,ignore
    /// fn foo() -> String { ... } // is_return_type_conforms_to_expected_type = true
    /// fn bar() -> i32 { ... }    // is_return_type_conforms_to_expected_type = false
    /// fn main() {
    ///     let a: String = // <-- complete here
    /// }
    /// ```
    pub is_return_type_conforms_to_expected_type: bool,

    /// `true` if the lookup element refers to a local declaration, e.g. inside a function body
    /// or a `static` initializer.
    ///
    /// ```rust,ignore
    /// fn foo() {}      // is_local = false
    /// fn main() {
    ///     fn bar()     // is_local = true
    ///     let baz = 1; // is_local = true
    ///     // <-- complete here
    /// }
    /// ```
    pub is_local: bool,

    /// `true` if the lookup element is a member of an inherent impl (an `impl` without a trait).
    ///
    /// ```rust,ignore
    /// struct S
    /// impl S {
    ///     fn foo();           // is_inherent_impl_member = true
    ///     const BAR: i32 = 1; // is_inherent_impl_member = true
    /// }
    /// trait Trait { fn baz(); }
    /// impl Trait for S {
    ///     fn baz() {}         // is_inherent_impl_member = false
    /// }
    /// ```
    pub is_inherent_impl_member: bool,

    /// Whether the lookup element is an associated function that returns its `Self` type.
    ///
    /// ```rust,ignore
    /// impl S {
    ///     fn new() -> Self;          // constructor_kind = Nullary
    ///     fn with(x: i32) -> S;      // constructor_kind = WithParameters
    ///     fn len(&self) -> usize;    // constructor_kind = NotAConstructor
    /// }
    /// ```
    pub constructor_kind: ConstructorKind,

    /// Some classification of the element.
    pub element_kind: ElementKind,

    /// `true` if the lookup element is a method that implements an overloaded operator like
    /// `add`, `eq`, `partial_cmp`, etc.
    ///
    /// ```rust,ignore
    /// use std::ops::Add;
    /// use std::convert::AsRef;
    ///
    /// struct S(i32);
    ///
    /// impl Add for S {
    ///     type Output = S;
    ///     fn add(self, rhs: Self) -> S {       // is_operator_method = true
    ///         S(self.0 + rhs.0)
    ///     }
    /// }
    /// impl AsRef<i32> for S {
    ///     fn as_ref(&self) -> &i32 { &self.0 } // is_operator_method = false
    /// }
    ///
    /// fn main() {
    ///     let a = S(0);
    ///     a.  // <-- complete here
    ///     S:: // <-- complete here
    /// }
    /// ```
    pub is_operator_method: bool,

    /// `true` if the lookup element is a member of a blanket impl, i.e. an impl for a type
    /// parameter.
    ///
    /// ```rust,ignore
    /// impl<T: Bound> Trait for T {
    ///     fn foo(&self) {}    // is_blanket_impl_member = true
    ///     fn bar() {}         // is_blanket_impl_member = true
    ///     const BAZ: i32 = 1; // is_blanket_impl_member = true
    /// }
    /// ```
    pub is_blanket_impl_member: bool,

    /// `true` if the lookup element is a function that requires an `unsafe` block to be called.
    ///
    /// ```rust,ignore
    /// unsafe fn foo() {}     // is_unsafe_fn = true
    /// extern "C" {
    ///     fn bar();          // is_unsafe_fn = true
    /// }
    /// fn baz() {}            // is_unsafe_fn = false
    /// extern "C" fn qux() {} // is_unsafe_fn = false
    /// ```
    pub is_unsafe_fn: bool,

    /// `true` if the lookup element is a function with the `async` modifier.
    ///
    /// ```rust,ignore
    /// async fn foo() {} // is_async_fn = true
    /// fn bar() {}       // is_async_fn = false
    /// ```
    pub is_async_fn: bool,

    /// `true` if the lookup element is a function with the `const` modifier or a `const`.
    ///
    /// ```rust,ignore
    /// const fn foo() {}  // is_const_fn_or_const = true
    /// const C: i32 = 1;  // is_const_fn_or_const = true
    /// fn bar() {}        // is_const_fn_or_const = false
    /// static S: i32 = 1; // is_const_fn_or_const = false
    /// ```
    pub is_const_fn_or_const: bool,

    /// `true` if the lookup element is a function with the `extern` keyword. Not to be confused
    /// with a function inside an `extern` block.
    ///
    /// ```rust,ignore
    /// extern "C" fn foo() {} // is_extern_fn = true
    /// fn bar() {}            // is_extern_fn = false
    /// extern "C" {
    ///     fn baz();          // is_extern_fn = false
    /// }
    /// ```
    pub is_extern_fn: bool,
}

/// Keyword kinds, from the top priority to the least one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum KeywordKind {
    Pub,
    PubCrate,
    PubParens,
    LambdaExpr,
    ElseBranch,
    Await,
    Keyword,
    #[default]
    NotAKeyword,
}

/// Constructor kinds, from the top priority to the least one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum ConstructorKind {
    Nullary,
    WithParameters,
    #[default]
    NotAConstructor,
}

/// Element kinds, from the top priority to the least one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum ElementKind {
    DeriveGroup,
    Derive,
    Lint,
    LintGroup,

    Variable,
    EnumVariant,
    FieldDecl,
    AssocFn,
    #[default]
    Default,
    Macro,
    Deprecated,
    FromUnresolvedImport,
}
