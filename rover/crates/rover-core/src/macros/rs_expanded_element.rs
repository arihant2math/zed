//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/RsExpandedElement.kt

use std::iter;

use rover_base::text::{TextRange, TextSize};
use rover_base::user_data::Key;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{self, RsMacroCall};
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::red::{SyntaxElement, SyntaxToken};

use crate::macros::macro_expansion::MacroExpansion;
use crate::macros::macro_expansion_manager::macro_expansion_manager;
use crate::macros::range_map::{RangeMap, StickTo};
use crate::psi::attr_cache::AttrCache;
use crate::psi::element::{
    AnyRsElement, AnyRsItemElement, FromPsiNode, PsiElement, PsiNode, RsElement, RsNode,
    is_expanded_element_kind,
};
use crate::psi::ext::AnyRsPossibleMacroCall;
use crate::psi::rs_file::RsFile;

static RS_FORCED_REDUCED_RANGE_MAP: Key<RangeMap> =
    Key::new("org.rust.lang.core.psi.RS_FORCED_REDUCED_RANGE_MAP");

/// An element that can be produced by a macro expansion: an item, a statement, an expression,
/// a pattern, a type, a macro or a macro call.
///
/// Expanded elements live in in-memory or macro expansion files, but the rest of the engine
/// sees them as children of their context: the context of the macro call they are expanded
/// from (see [`RsExpandedElement::get_context_impl`]).
pub trait RsExpandedElement: RsElement {
    /// The context of the element: the context set with [`RsExpandedElement::set_context`],
    /// the context of the macro call the containing expansion file is expanded from, the
    /// module an `include!`d file is included into, or the parent. Index access (needed to
    /// find the macro call of an expansion file) is skipped with `is_index_access_forbidden`.
    fn get_context_impl(
        &self,
        db: &RoverDb,
        is_index_access_forbidden: bool,
    ) -> Option<PsiNode<RsNode>> {
        todo!()
    }

    /// Places the element (and its containing file) into `context`.
    fn set_context(&self, db: &RoverDb, context: &AnyRsElement) {
        todo!()
    }

    /// Internal. Use [`RsExpandedElement::set_context`].
    fn set_expanded_element_context(&self, db: &RoverDb, context: &AnyRsElement) {
        todo!()
    }

    /// The macro call that directly expanded to this element, or `None` if this element is
    /// not directly produced by a macro. Doesn't support `include!` (see
    /// [`RsExpandedElement::expanded_or_included_from`]).
    fn expanded_from(&self, db: &RoverDb) -> Option<AnyRsPossibleMacroCall> {
        let element = AnyRsExpandedElement::from_psi_node(self.psi())?;
        macro_expansion_manager(db).get_expanded_from(db, &element)
    }

    /// The outermost macro call this element is (transitively) expanded from.
    fn expanded_from_recursively(&self, db: &RoverDb) -> Option<AnyRsPossibleMacroCall> {
        todo!()
    }

    /// The function-like macro call this element is expanded from, the macro call that call is
    /// expanded from, and so on.
    fn expanded_from_sequence<'db>(
        &self,
        db: &'db RoverDb,
    ) -> impl Iterator<Item = PsiNode<RsMacroCall>> + 'db {
        let first = self
            .expanded_from(db)
            .and_then(|call| call.psi().cast::<RsMacroCall>());
        iter::successors(first, move |call| {
            call.expanded_from(db)
                .and_then(|call| call.psi().cast::<RsMacroCall>())
        })
    }

    fn expanded_or_included_from(&self, db: &RoverDb) -> Option<AnyRsPossibleMacroCall> {
        todo!()
    }
}

impl<N: AstNode> RsExpandedElement for PsiNode<N> {}

impl RsExpandedElement for AnyRsExpandedElement {}

impl RsExpandedElement for AnyRsItemElement {}

impl RsExpandedElement for AnyRsPossibleMacroCall {}

/// Any [`RsExpandedElement`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AnyRsExpandedElement(PsiNode<RsNode>);

impl AnyRsExpandedElement {
    pub fn can_cast(kind: RawSyntaxKind) -> bool {
        is_expanded_element_kind(kind)
    }

    /// The handle of the element as a `T`, e.g. a typed `PsiNode`.
    pub fn cast<T: FromPsiNode>(&self) -> Option<T> {
        T::from_psi_node(self.0.clone())
    }
}

impl PsiElement for AnyRsExpandedElement {
    fn psi(&self) -> PsiNode<RsNode> {
        self.0.clone()
    }
}

impl RsElement for AnyRsExpandedElement {}

impl FromPsiNode for AnyRsExpandedElement {
    fn from_psi_node(node: PsiNode<RsNode>) -> Option<AnyRsExpandedElement> {
        AnyRsExpandedElement::can_cast(node.raw_kind()).then_some(AnyRsExpandedElement(node))
    }
}

impl<N: nodes::RsExpandedElement> From<PsiNode<N>> for AnyRsExpandedElement {
    fn from(node: PsiNode<N>) -> AnyRsExpandedElement {
        AnyRsExpandedElement(node.upcast())
    }
}

impl From<AnyRsItemElement> for AnyRsExpandedElement {
    fn from(item: AnyRsItemElement) -> AnyRsExpandedElement {
        AnyRsExpandedElement(item.psi())
    }
}

impl From<AnyRsExpandedElement> for AnyRsElement {
    fn from(element: AnyRsExpandedElement) -> AnyRsElement {
        AnyRsElement::from_psi_node(element.0)
            .expect("invariant: every expanded element is an AnyRsElement")
    }
}

pub trait RsExpandedElementRsFileExt {
    /// Internal. Use [`RsExpandedElement::set_context`].
    fn set_rs_file_context(
        &self,
        db: &RoverDb,
        context: &AnyRsElement,
        is_in_memory_macro_expansion: bool,
    );

    /// Makes the file map its ranges to the macro call with `ranges` instead of the range map
    /// of the expansion (used for files built from parts of an expansion).
    fn set_forced_reduced_range_map(&self, db: &RoverDb, ranges: RangeMap);
}

impl RsExpandedElementRsFileExt for RsFile {
    fn set_rs_file_context(
        &self,
        db: &RoverDb,
        context: &AnyRsElement,
        is_in_memory_macro_expansion: bool,
    ) {
        todo!()
    }

    fn set_forced_reduced_range_map(&self, db: &RoverDb, ranges: RangeMap) {
        self.syntax(db)
            .tree_root()
            .user_data()
            .put(&RS_FORCED_REDUCED_RANGE_MAP, ranges);
    }
}

/// The navigation from elements of macro expansions to the macro calls they are expanded from
/// and back.
pub trait RsExpandedElementPsiElementExt: PsiElement {
    /// The `include!` macro call the file of this element is included by.
    fn included_from(&self, db: &RoverDb) -> Option<PsiNode<RsMacroCall>> {
        todo!()
    }

    /// The outermost macro call this element is (transitively) expanded from.
    fn find_macro_call_expanded_from(&self, db: &RoverDb) -> Option<AnyRsPossibleMacroCall> {
        let found = self.find_macro_call_expanded_from_non_recursive(db)?;
        Some(found.find_macro_call_expanded_from(db).unwrap_or(found))
    }

    /// The macro call that directly expanded to the nearest expanded (stub) ancestor of this
    /// element.
    fn find_macro_call_expanded_from_non_recursive(
        &self,
        db: &RoverDb,
    ) -> Option<AnyRsPossibleMacroCall> {
        todo!()
    }

    fn is_expanded_from_macro(&self, db: &RoverDb) -> bool {
        self.find_macro_call_expanded_from_non_recursive(db)
            .is_some()
    }

    fn is_expanded_from_include_macro(&self, db: &RoverDb) -> bool {
        todo!()
    }

    /// The macro call this element is directly expanded from, the macro call that call is
    /// expanded from, and so on.
    fn macro_call_expanded_from_sequence<'db>(
        &self,
        db: &'db RoverDb,
    ) -> impl Iterator<Item = AnyRsPossibleMacroCall> + 'db {
        let first = self.find_macro_call_expanded_from_non_recursive(db);
        iter::successors(first, move |call| {
            call.find_macro_call_expanded_from_non_recursive(db)
        })
    }

    /// If this element is inside a macro expansion, the leaf inside a macro call from which
    /// the first token of this element is expanded. `None` if the element is not inside a
    /// macro expansion or the source token is not a part of a macro call (e.g. it is a part of
    /// a macro definition).
    ///
    /// If `strict` is set, the result is always a leaf of a root macro call (outside of any
    /// expansion), or `None` otherwise.
    ///
    /// ```rust,ignore
    /// macro_rules! foo {
    ///     ($i:ident) => { struct $i; }
    /// }
    /// // Source code    // Expansion
    /// foo!(Bar);        // struct Bar;
    /// //     \____________________/
    ///                           //^ For this element returns `Bar` element in the macro call.
    ///                           // It works the same regardless the `strict` value
    /// ```
    ///
    /// ```rust,ignore
    /// macro_rules! foo {
    ///     ($i:item) => { $i }
    /// }
    /// macro_rules! bar {
    ///     ($i:ident) => { struct $i; }
    /// }
    /// // Source code       // Expansion step 1    // Expansion step 2
    /// foo! { bar!(Baz); }  // bar!(Baz);          // struct Baz;
    /// //            \_______________________________________/
    ///                                                     //^ For this element returns `Baz` element in the macro call.
    ///                                                     // It works the same regardless the `strict` value
    /// ```
    ///
    /// ```rust,ignore
    /// macro_rules! foo {
    ///     () => { bar!(Baz); }
    /// }
    /// macro_rules! bar {
    ///     ($i:ident) => { struct $i; }
    /// }
    /// // Source code  // Expansion step 1    // Expansion step 2
    /// foo!();         // bar!(Baz);          // struct Baz;
    /// //                        \______________________/
    ///                                                //^ For this element returns `Baz` element in the intermediate
    ///                                                // macro call ONLY if the `strict` value is `false`.
    ///                                                // Returns `None` otherwise
    /// ```
    fn find_element_expanded_from(&self, db: &RoverDb, strict: bool) -> Option<SyntaxToken> {
        todo!()
    }

    /// Whether the first token of this element is mapped to the body of the macro call it is
    /// directly expanded from.
    fn came_from_macro_call(&self, db: &RoverDb) -> bool {
        todo!()
    }

    /// Like [`RsExpandedElementPsiElementExt::find_element_expanded_from`] with
    /// `strict = false`, but returns the macro call instead of a leaf inside it. Does not load
    /// the syntax tree of stub-backed paths. Very specific to hygiene.
    fn find_macro_call_from_which_leaf_is_expanded(
        &self,
        db: &RoverDb,
    ) -> Option<AnyRsPossibleMacroCall> {
        todo!()
    }

    /// If this element is inside the body of a (function-like or attribute) macro call that is
    /// successfully expanded, the leaves of the expansion this element is expanded to: several
    /// leaves if the element is placed into the expansion several times, none if the expansion
    /// failed or the element is not placed into it. `None` if this element is not inside a
    /// macro call body. Works for both declarative and procedural macros.
    ///
    /// ```rust,ignore
    /// macro_rules foo { (bar) => { fn baz(){} } }
    /// foo!(bar); // This `bar` is matched with the `bar` in the pattern and is not placed to the expansion
    ///
    /// macro_rules foo { ($i:ident) => { fn $i(){} } }
    /// foo!(bar); // This `bar` is placed to the expansion as a function name
    ///
    /// macro_rules foo { ($i:ident) => { fn $i(){} struct $i{} } }
    /// foo!(bar); // This `bar` is placed to the expansion as a function name AND as a struct name
    ///
    /// #[foo]
    /// fn bar() {} // Maps each token with a corresponding token in the macro expansion
    /// ```
    fn find_expansion_elements(&self, db: &RoverDb, cache: &AttrCache) -> Option<Vec<SyntaxToken>> {
        todo!()
    }

    /// The only leaf of the expansion this element is expanded to, or the element itself.
    fn find_expansion_element_or_self(&self, db: &RoverDb) -> SyntaxElement {
        todo!()
    }

    /// If this element is inside a macro expansion, the element inside the macro call to
    /// navigate to: the leaf the name of the element is expanded from, or the path of the macro
    /// call. `None` if the element isn't inside a macro expansion.
    fn find_navigation_target_if_macro_expansion(&self, db: &RoverDb) -> Option<SyntaxElement> {
        todo!()
    }
}

impl<T: PsiElement + ?Sized> RsExpandedElementPsiElementExt for T {}

/// [`RsExpandedElementPsiElementExt`] for leaves.
pub trait RsExpandedElementSyntaxTokenExt {
    fn find_macro_call_expanded_from(&self, db: &RoverDb) -> Option<AnyRsPossibleMacroCall>;

    fn find_macro_call_expanded_from_non_recursive(
        &self,
        db: &RoverDb,
    ) -> Option<AnyRsPossibleMacroCall>;

    fn is_expanded_from_macro(&self, db: &RoverDb) -> bool;

    /// See [`RsExpandedElementPsiElementExt::find_element_expanded_from`].
    fn find_element_expanded_from(&self, db: &RoverDb, strict: bool) -> Option<SyntaxToken>;

    fn came_from_macro_call(&self, db: &RoverDb) -> bool;

    fn find_macro_call_from_which_leaf_is_expanded(
        &self,
        db: &RoverDb,
    ) -> Option<AnyRsPossibleMacroCall>;

    /// See [`RsExpandedElementPsiElementExt::find_expansion_elements`].
    fn find_expansion_elements(&self, db: &RoverDb, cache: &AttrCache) -> Option<Vec<SyntaxToken>>;

    fn find_expansion_element_or_self(&self, db: &RoverDb) -> SyntaxToken;

    fn find_navigation_target_if_macro_expansion(&self, db: &RoverDb) -> Option<SyntaxElement>;
}

impl RsExpandedElementSyntaxTokenExt for SyntaxToken {
    fn find_macro_call_expanded_from(&self, db: &RoverDb) -> Option<AnyRsPossibleMacroCall> {
        todo!()
    }

    fn find_macro_call_expanded_from_non_recursive(
        &self,
        db: &RoverDb,
    ) -> Option<AnyRsPossibleMacroCall> {
        todo!()
    }

    fn is_expanded_from_macro(&self, db: &RoverDb) -> bool {
        self.find_macro_call_expanded_from_non_recursive(db)
            .is_some()
    }

    fn find_element_expanded_from(&self, db: &RoverDb, strict: bool) -> Option<SyntaxToken> {
        todo!()
    }

    fn came_from_macro_call(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn find_macro_call_from_which_leaf_is_expanded(
        &self,
        db: &RoverDb,
    ) -> Option<AnyRsPossibleMacroCall> {
        todo!()
    }

    fn find_expansion_elements(&self, db: &RoverDb, cache: &AttrCache) -> Option<Vec<SyntaxToken>> {
        todo!()
    }

    fn find_expansion_element_or_self(&self, db: &RoverDb) -> SyntaxToken {
        todo!()
    }

    fn find_navigation_target_if_macro_expansion(&self, db: &RoverDb) -> Option<SyntaxElement> {
        todo!()
    }
}

pub trait RsExpandedElementRsPossibleMacroCallExt {
    /// The range of the macro call body `range` of the expansion is expanded from, if the
    /// range maps to exactly one range of the same length.
    fn map_range_from_expansion_to_call_body_strict(
        &self,
        db: &RoverDb,
        range: TextRange,
    ) -> Option<TextRange>;

    /// The ranges of the macro call body `range` of the expansion is expanded from, following
    /// the macro calls this call is expanded from.
    fn map_range_from_expansion_to_call_body(&self, db: &RoverDb, range: TextRange)
    -> Vec<TextRange>;
}

impl RsExpandedElementRsPossibleMacroCallExt for AnyRsPossibleMacroCall {
    fn map_range_from_expansion_to_call_body_strict(
        &self,
        db: &RoverDb,
        range: TextRange,
    ) -> Option<TextRange> {
        todo!()
    }

    fn map_range_from_expansion_to_call_body(
        &self,
        db: &RoverDb,
        range: TextRange,
    ) -> Vec<TextRange> {
        todo!()
    }
}

/// A macro call and an absolute offset in its file.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MacroCallAndOffset {
    pub call: AnyRsPossibleMacroCall,
    pub absolute_offset: TextSize,
}

/// The macro call (outside of any expansion, if possible) and the offset in it the offset
/// `start_offset` of the expansion `anchor` belongs to is expanded from.
pub fn find_macro_call_and_offset_expanded_from_unchecked(
    db: &RoverDb,
    anchor: &impl PsiElement,
    start_offset: TextSize,
    stick_to: StickTo,
) -> Option<MacroCallAndOffset> {
    todo!()
}

/// The ranges of the body of `call` the range `range` of its `expansion` is expanded from,
/// following the macro calls `call` is expanded from.
pub fn map_range_from_expansion_to_call_body(
    db: &RoverDb,
    expansion: &MacroExpansion,
    call: &AnyRsPossibleMacroCall,
    range: TextRange,
) -> Vec<TextRange> {
    todo!()
}

/// The range of the macro call body the range `range` of the expansion containing `anchor`
/// is expanded from, if it maps to exactly one range of the same length.
pub fn map_range_from_expansion_to_call_body_strict(
    db: &RoverDb,
    anchor: &impl PsiElement,
    range: TextRange,
) -> Option<TextRange> {
    todo!()
}
