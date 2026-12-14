//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/RsExpandedElement.kt

use std::iter;
use std::sync::Arc;

use rover_base::text::{TextRange, TextSize};
use rover_base::user_data::Key;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    self, RsAlias, RsConstParameter, RsConstant, RsEnumItem, RsEnumVariant, RsExternCrateItem,
    RsFunction, RsLabelDecl, RsLifetime, RsLifetimeParameter, RsMacro, RsMacro2, RsMacroArgument,
    RsMacroBinding, RsMacroCall, RsMetaItem, RsModDeclItem, RsModItem, RsNamedFieldDecl,
    RsPatBinding, RsSelfParameter, RsStructItem, RsTraitAlias, RsTraitItem, RsTypeAlias,
    RsTypeParameter,
};
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};

use crate::macros::macro_expansion::{MacroExpansion, MacroExpansionRsPossibleMacroCallExt};
use crate::macros::macro_expansion_manager::macro_expansion_manager;
use crate::macros::range_map::{MappedTextRange, RangeMap, StickTo};
use crate::psi::attr_cache::AttrCache;
use crate::psi::element::{
    AnyRsElement, AnyRsItemElement, FromPsiNode, PsiElement, PsiNode, RsElement, RsNode,
    TREE_CONTEXT, element_context, is_expanded_element_kind, set_element_context, set_tree_context,
};
use crate::psi::ext::{
    AnyRsAttrProcMacroOwner, AnyRsPossibleMacroCall, PsiElementExt, RsMetaItemExt,
    RsMetaItemRsMetaItemPsiOrStubExt, RsNameIdentifierOwner, RsPossibleMacroCall,
    RsPossibleMacroCallBodyExt, RsPossibleMacroCallExt,
};
use crate::psi::rs_file::{RsFile, RsFileBase};
use crate::resolve2::facade_resolve::is_failed_attr_macro_call;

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
        let psi = self.psi();
        if !is_index_access_forbidden {
            return psi.context(db);
        }
        if let Some(node) = psi.as_ast() {
            let syntax = node.syntax();
            if let Some(context) = element_context(syntax) {
                return Some(context);
            }
            let is_top_level = match syntax.parent() {
                None => true,
                Some(parent) => parent.is_root() && is_expanded_element_kind(syntax.kind()),
            };
            if is_top_level && let Some(context) = syntax.tree_root().user_data().get(&TREE_CONTEXT)
            {
                return Some(context.psi());
            }
        }
        psi.parent(db)
    }

    /// Places the element (and its containing file) into `context`.
    fn set_context(&self, db: &RoverDb, context: &AnyRsElement) {
        if let Some(RsFileBase::File(file)) = self.containing_file(db) {
            file.set_rs_file_context(db, context, false);
        }
        self.set_expanded_element_context(db, context);
    }

    /// Internal. Use [`RsExpandedElement::set_context`].
    fn set_expanded_element_context(&self, db: &RoverDb, context: &AnyRsElement) {
        set_element_context(&self.syntax(db), context.clone());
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
        let mut call = self.expanded_from(db)?;
        while let Some(parent) = call.expanded_from(db) {
            call = parent;
        }
        Some(call)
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
        self.expanded_from(db).or_else(|| {
            self.included_from(db)
                .map(AnyRsPossibleMacroCall::MacroCall)
        })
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
        _is_in_memory_macro_expansion: bool,
    ) {
        let has_context_file = context
            .containing_file(db)
            .and_then(|file| file.rs_file_skipping_code_fragments(db))
            .is_some();
        if has_context_file {
            set_tree_context(&self.syntax(db), context.clone());
        }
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
        let file = RsFile::from_psi_node(self.stub_parent(db)?)?;
        macro_expansion_manager(db).get_included_from(db, &file)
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
        macro_call_expanded_from_non_recursive(db, &self.psi())
    }

    fn is_expanded_from_macro(&self, db: &RoverDb) -> bool {
        self.find_macro_call_expanded_from_non_recursive(db)
            .is_some()
    }

    fn is_expanded_from_include_macro(&self, db: &RoverDb) -> bool {
        self.included_from(db).is_some()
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
        element_expanded_from(db, &self.psi(), self.text_range().start(), strict)
    }

    /// Whether the first token of this element is mapped to the body of the macro call it is
    /// directly expanded from.
    fn came_from_macro_call(&self, db: &RoverDb) -> bool {
        came_from_macro_call(db, &self.psi(), self.text_range().start())
    }

    /// Like [`RsExpandedElementPsiElementExt::find_element_expanded_from`] with
    /// `strict = false`, but returns the macro call instead of a leaf inside it. Does not load
    /// the syntax tree of stub-backed paths. Very specific to hygiene.
    fn find_macro_call_from_which_leaf_is_expanded(
        &self,
        db: &RoverDb,
    ) -> Option<AnyRsPossibleMacroCall> {
        find_macro_call_and_offset_expanded_from_unchecked(
            db,
            &self.psi(),
            self.text_range().start(),
            StickTo::Right,
        )
        .map(|found| found.call)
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
        expansion_elements(db, &self.psi(), self.text_range().start(), cache)
    }

    /// The only leaf of the expansion this element is expanded to, or the element itself.
    fn find_expansion_element_or_self(&self, db: &RoverDb) -> SyntaxElement {
        let single = self
            .find_expansion_elements(db, &AttrCache::NoCache)
            .and_then(single);
        match single {
            Some(token) => token.into(),
            None => self.syntax(db).into(),
        }
    }

    /// If this element is inside a macro expansion, the element inside the macro call to
    /// navigate to: the leaf the name of the element is expanded from, or the path of the macro
    /// call. `None` if the element isn't inside a macro expansion.
    fn find_navigation_target_if_macro_expansion(&self, db: &RoverDb) -> Option<SyntaxElement> {
        let expanded_from = match name_identifier(db, &self.psi()) {
            Some(identifier) => identifier.find_element_expanded_from(db, true),
            None => self.find_element_expanded_from(db, true),
        };
        expanded_from.map(SyntaxElement::from).or_else(|| {
            let path = self.find_macro_call_expanded_from(db)?.path(db)?;
            Some(path.syntax(db).into())
        })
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
        let found = self.find_macro_call_expanded_from_non_recursive(db)?;
        Some(found.find_macro_call_expanded_from(db).unwrap_or(found))
    }

    fn find_macro_call_expanded_from_non_recursive(
        &self,
        db: &RoverDb,
    ) -> Option<AnyRsPossibleMacroCall> {
        macro_call_expanded_from_non_recursive(db, &token_parent(self)?)
    }

    fn is_expanded_from_macro(&self, db: &RoverDb) -> bool {
        self.find_macro_call_expanded_from_non_recursive(db)
            .is_some()
    }

    fn find_element_expanded_from(&self, db: &RoverDb, strict: bool) -> Option<SyntaxToken> {
        element_expanded_from(db, &token_parent(self)?, self.text_range().start(), strict)
    }

    fn came_from_macro_call(&self, db: &RoverDb) -> bool {
        token_parent(self)
            .is_some_and(|parent| came_from_macro_call(db, &parent, self.text_range().start()))
    }

    fn find_macro_call_from_which_leaf_is_expanded(
        &self,
        db: &RoverDb,
    ) -> Option<AnyRsPossibleMacroCall> {
        find_macro_call_and_offset_expanded_from_unchecked(
            db,
            &token_parent(self)?,
            self.text_range().start(),
            StickTo::Right,
        )
        .map(|found| found.call)
    }

    fn find_expansion_elements(&self, db: &RoverDb, cache: &AttrCache) -> Option<Vec<SyntaxToken>> {
        expansion_elements(db, &token_parent(self)?, self.text_range().start(), cache)
    }

    fn find_expansion_element_or_self(&self, db: &RoverDb) -> SyntaxToken {
        self.find_expansion_elements(db, &AttrCache::NoCache)
            .and_then(single)
            .unwrap_or_else(|| self.clone())
    }

    fn find_navigation_target_if_macro_expansion(&self, db: &RoverDb) -> Option<SyntaxElement> {
        self.find_element_expanded_from(db, true)
            .map(SyntaxElement::from)
            .or_else(|| {
                let path = self.find_macro_call_expanded_from(db)?.path(db)?;
                Some(path.syntax(db).into())
            })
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
    fn map_range_from_expansion_to_call_body(
        &self,
        db: &RoverDb,
        range: TextRange,
    ) -> Vec<TextRange>;
}

impl RsExpandedElementRsPossibleMacroCallExt for AnyRsPossibleMacroCall {
    fn map_range_from_expansion_to_call_body_strict(
        &self,
        db: &RoverDb,
        range: TextRange,
    ) -> Option<TextRange> {
        let mut ranges = self.map_range_from_expansion_to_call_body(db, range);
        if ranges.len() != 1 {
            return None;
        }
        ranges.pop().filter(|mapped| mapped.len() == range.len())
    }

    fn map_range_from_expansion_to_call_body(
        &self,
        db: &RoverDb,
        range: TextRange,
    ) -> Vec<TextRange> {
        match self.expansion(db) {
            Some(expansion) => map_range_from_expansion_to_call_body(db, &expansion, self, range),
            None => Vec::new(),
        }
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
    if let Some(ranges) = forced_reduced_range_map(anchor) {
        let mapped_offset =
            ranges.map_offset_from_expansion_to_call_body(start_offset.raw(), stick_to)?;
        let call = anchor.find_macro_call_expanded_from(db)?;
        let absolute_offset = from_body_relative_offset(db, &call, mapped_offset)?;
        return Some(MacroCallAndOffset {
            call,
            absolute_offset,
        });
    }
    let mapped = find_macro_call_and_offset_expanded_from_non_recursive(
        db,
        &anchor.psi(),
        start_offset,
        stick_to,
    )?;
    let recursive = find_macro_call_and_offset_expanded_from_unchecked(
        db,
        &mapped.call,
        mapped.absolute_offset,
        stick_to,
    );
    recursive.or(Some(mapped))
}

fn find_macro_call_and_offset_expanded_from_non_recursive(
    db: &RoverDb,
    anchor: &PsiNode<RsNode>,
    start_offset: TextSize,
    stick_to: StickTo,
) -> Option<MacroCallAndOffset> {
    let call = macro_call_expanded_from_non_recursive(db, anchor)?;
    let relative =
        map_offset_from_expansion_to_call_body_relative(db, &call, start_offset, stick_to)?;
    let absolute_offset = from_body_relative_offset(db, &call, relative)?;
    Some(MacroCallAndOffset {
        call,
        absolute_offset,
    })
}

fn map_offset_from_expansion_to_call_body_relative(
    db: &RoverDb,
    call: &AnyRsPossibleMacroCall,
    offset: TextSize,
    stick_to: StickTo,
) -> Option<u32> {
    let expansion = call.expansion(db)?;
    let file_offset = call.expansion_context(db).expansion_file_start_offset();
    let offset_in_expansion = offset.checked_sub(file_offset)?;
    expansion
        .ranges(db)
        .map_offset_from_expansion_to_call_body(offset_in_expansion.raw(), stick_to)
}

fn macro_call_expanded_from_non_recursive(
    db: &RoverDb,
    anchor: &PsiNode<RsNode>,
) -> Option<AnyRsPossibleMacroCall> {
    anchor
        .stub_ancestors(db)
        .filter_map(AnyRsExpandedElement::from_psi_node)
        .find_map(|element| element.expanded_from(db))
}

fn token_parent(token: &SyntaxToken) -> Option<PsiNode<RsNode>> {
    token
        .parent()
        .map(|parent| PsiNode::new(RsNode::from(parent)))
}

fn forced_reduced_range_map(anchor: &impl PsiElement) -> Option<Arc<RangeMap>> {
    let psi = anchor.psi();
    let node = psi.as_ast()?;
    node.syntax()
        .tree_root()
        .user_data()
        .get(&RS_FORCED_REDUCED_RANGE_MAP)
}

fn single<T>(mut items: Vec<T>) -> Option<T> {
    if items.len() == 1 { items.pop() } else { None }
}

fn element_expanded_from(
    db: &RoverDb,
    anchor: &PsiNode<RsNode>,
    start_offset: TextSize,
    strict: bool,
) -> Option<SyntaxToken> {
    let found = find_macro_call_and_offset_expanded_from_unchecked(
        db,
        anchor,
        start_offset,
        StickTo::Right,
    )
    .and_then(|found| leaf_starting_at(&found.call.syntax(db).root(), found.absolute_offset))?;
    if strict && found.is_expanded_from_macro(db) {
        return None;
    }
    Some(found)
}

fn leaf_starting_at(root: &SyntaxNode, offset: TextSize) -> Option<SyntaxToken> {
    root.token_at_offset(offset)
        .right_biased()
        .filter(|token| token.text_range().start() == offset)
}

fn came_from_macro_call(db: &RoverDb, anchor: &PsiNode<RsNode>, start_offset: TextSize) -> bool {
    let Some(call @ AnyRsPossibleMacroCall::MacroCall(_)) =
        macro_call_expanded_from_non_recursive(db, anchor)
    else {
        return false;
    };
    map_offset_from_expansion_to_call_body_relative(db, &call, start_offset, StickTo::Right)
        .is_some()
}

fn expansion_elements(
    db: &RoverDb,
    element: &PsiNode<RsNode>,
    start_offset: TextSize,
    cache: &AttrCache,
) -> Option<Vec<SyntaxToken>> {
    let mapped = expansion_elements_non_recursive(db, element, start_offset, cache)?;
    let cache = cache.for_expansions();
    Some(
        mapped
            .into_iter()
            .flat_map(|token| match token.find_expansion_elements(db, cache) {
                Some(expanded) if !expanded.is_empty() => expanded,
                _ => vec![token],
            })
            .collect(),
    )
}

fn expansion_elements_non_recursive(
    db: &RoverDb,
    element: &PsiNode<RsNode>,
    start_offset: TextSize,
    cache: &AttrCache,
) -> Option<Vec<SyntaxToken>> {
    let call = outermost_macro_call(db, element, cache)?;

    if let AnyRsPossibleMacroCall::MetaItem(meta) = &call {
        let path = meta.path(db).map(|path| path.node_key());
        let is_attribute_on_macro = element.ancestors(db).any(|ancestor| {
            if Some(ancestor.node_key()) == path {
                return true;
            }
            PsiNode::<RsMetaItem>::from_psi_node(ancestor).is_some_and(|meta| {
                meta.is_root_meta_item(db, None)
                    && RsMetaItemRsMetaItemPsiOrStubExt::name(&meta, db).as_deref() == Some("cfg")
            })
        });
        if is_attribute_on_macro {
            return None;
        }
    }

    let Some(expansion) = call.expansion(db) else {
        return Some(Vec::new());
    };
    let Some(mapped_offsets) =
        map_offset_from_call_body_to_expansion(db, &call, &expansion, start_offset)
    else {
        return Some(Vec::new());
    };
    let root = expansion.file.syntax(db);
    Some(
        mapped_offsets
            .into_iter()
            .filter_map(|offset| leaf_starting_at(&root, offset))
            .collect(),
    )
}

/// The outermost of the ancestors of `element` (itself included) that is a macro argument or
/// an item with an attribute macro: the macro call of the argument, or the attribute macro.
fn outermost_macro_call(
    db: &RoverDb,
    element: &PsiNode<RsNode>,
    cache: &AttrCache,
) -> Option<AnyRsPossibleMacroCall> {
    let mut unknown = Vec::new();
    let mut outermost = None;
    for ancestor in element.ancestors(db) {
        if let Some(known) = cache.outermost_macro_call(&ancestor) {
            outermost = known;
            break;
        }
        unknown.push(ancestor);
    }
    for node in unknown.iter().rev() {
        if outermost.is_none() {
            outermost = own_macro_call(db, node, cache);
        }
        cache.remember_outermost_macro_call(node, outermost.clone());
    }
    outermost
}

/// The macro call of `node` if it is a macro argument, or its attribute macro.
fn own_macro_call(
    db: &RoverDb,
    node: &PsiNode<RsNode>,
    cache: &AttrCache,
) -> Option<AnyRsPossibleMacroCall> {
    if let Some(argument) = PsiNode::<RsMacroArgument>::from_psi_node(node.clone()) {
        argument
            .ancestor_strict::<PsiNode<RsMacroCall>>(db)
            .map(AnyRsPossibleMacroCall::MacroCall)
    } else if let Some(owner) = AnyRsAttrProcMacroOwner::from_psi_node(node.clone()) {
        cache
            .cached_get_proc_macro_attribute(db, &owner)
            .filter(|_| !is_failed_attr_macro_call(db, &owner))
            .map(AnyRsPossibleMacroCall::MetaItem)
    } else {
        None
    }
}

fn map_offset_from_call_body_to_expansion(
    db: &RoverDb,
    call: &AnyRsPossibleMacroCall,
    expansion: &MacroExpansion,
    abs_offset_in_call_body: TextSize,
) -> Option<Vec<TextSize>> {
    let relative = to_body_relative_offset(db, call, abs_offset_in_call_body)?;
    let file_offset = call.expansion_context(db).expansion_file_start_offset();
    Some(
        expansion
            .ranges(db)
            .map_offset_from_call_body_to_expansion(relative)
            .into_iter()
            .map(|offset| TextSize::new(offset) + file_offset)
            .collect(),
    )
}

fn to_body_relative_offset(
    db: &RoverDb,
    call: &AnyRsPossibleMacroCall,
    offset: TextSize,
) -> Option<u32> {
    let body = call.body_text_range(db)?;
    if !body.contains(offset) {
        return None;
    }
    Some((offset - body.start()).raw())
}

fn from_body_relative_offset(
    db: &RoverDb,
    call: &AnyRsPossibleMacroCall,
    offset: u32,
) -> Option<TextSize> {
    let body = call.body_text_range(db)?;
    let absolute = body.start() + TextSize::new(offset);
    debug_assert!(absolute <= body.end());
    Some(absolute)
}

fn from_body_relative_range(
    db: &RoverDb,
    call: &AnyRsPossibleMacroCall,
    range: MappedTextRange,
) -> Option<MappedTextRange> {
    let src_offset = from_body_relative_offset(db, call, range.src_offset)?;
    Some(MappedTextRange::new(
        src_offset.raw(),
        range.dst_offset,
        range.length,
    ))
}

/// The ranges of the body of `call` the range `range` of its `expansion` is expanded from,
/// following the macro calls `call` is expanded from.
pub fn map_range_from_expansion_to_call_body(
    db: &RoverDb,
    expansion: &MacroExpansion,
    call: &AnyRsPossibleMacroCall,
    range: TextRange,
) -> Vec<TextRange> {
    if range.is_empty() {
        return Vec::new();
    }
    let start = range.start().raw();
    let mapped = map_mapped_range_from_expansion_to_call_body(
        db,
        expansion,
        call,
        MappedTextRange::new(start, start, range.len().raw()),
    );
    mapped
        .into_iter()
        .map(|mapped| mapped.src_range())
        .collect()
}

fn map_mapped_range_from_expansion_to_call_body(
    db: &RoverDb,
    expansion: &MacroExpansion,
    call: &AnyRsPossibleMacroCall,
    range: MappedTextRange,
) -> Vec<MappedTextRange> {
    let file_offset = call
        .expansion_context(db)
        .expansion_file_start_offset()
        .raw();
    if range.src_offset < file_offset {
        return Vec::new();
    }
    let mapped: Vec<_> = expansion
        .ranges(db)
        .map_mapped_text_range_from_expansion_to_call_body(range.src_shift_left(file_offset))
        .into_iter()
        .filter_map(|mapped| from_body_relative_range(db, call, mapped))
        .collect();
    let Some(parent_call) = call.find_macro_call_expanded_from_non_recursive(db) else {
        return mapped;
    };
    let Some(parent_expansion) = parent_call.expansion(db) else {
        return Vec::new();
    };
    mapped
        .into_iter()
        .flat_map(|mapped| {
            map_mapped_range_from_expansion_to_call_body(
                db,
                &parent_expansion,
                &parent_call,
                mapped,
            )
        })
        .collect()
}

/// The range of the macro call body the range `range` of the expansion containing `anchor`
/// is expanded from, if it maps to exactly one range of the same length.
pub fn map_range_from_expansion_to_call_body_strict(
    db: &RoverDb,
    anchor: &impl PsiElement,
    range: TextRange,
) -> Option<TextRange> {
    if let Some(ranges) = forced_reduced_range_map(anchor) {
        return single(ranges.map_text_range_from_expansion_to_call_body(range))
            .map(|mapped| mapped.src_range())
            .filter(|mapped| mapped.len() == range.len());
    }
    let call = anchor.find_macro_call_expanded_from_non_recursive(db)?;
    call.map_range_from_expansion_to_call_body_strict(db, range)
}

/// The `IDENTIFIER` token of `element` if it is a [`RsNameIdentifierOwner`] with one.
pub fn name_identifier(db: &RoverDb, element: &PsiNode<RsNode>) -> Option<SyntaxToken> {
    macro_rules! name_identifier_of {
        ($($node:ty),+ $(,)?) => {
            $(
                if let Some(owner) = PsiNode::<$node>::from_psi_node(element.clone()) {
                    return RsNameIdentifierOwner::name_identifier(&owner, db);
                }
            )+
        };
    }
    name_identifier_of!(
        RsLifetime,
        RsSelfParameter,
        RsLifetimeParameter,
        RsTypeParameter,
        RsConstParameter,
        RsFunction,
        RsPatBinding,
        RsConstant,
        RsAlias,
        RsExternCrateItem,
        RsModItem,
        RsModDeclItem,
        RsStructItem,
        RsEnumItem,
        RsEnumVariant,
        RsNamedFieldDecl,
        RsTraitItem,
        RsTraitAlias,
        RsTypeAlias,
        RsLabelDecl,
        RsMacro,
        RsMacroBinding,
        RsMacro2,
    );
    None
}
