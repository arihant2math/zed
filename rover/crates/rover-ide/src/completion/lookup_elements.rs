//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/LookupElements.kt

use std::sync::{Arc, LazyLock};

use rover_base::openapiext::Testmark;
use rover_db::RoverDb;
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiNode, RsElement, RsNode};
use rover_core::psi::ext::{
    AnyOverloadableBinaryOperator, AnyRsFieldsOwner, AnyRsGenericDeclaration,
    OverloadableBinaryOperator,
};
use rover_core::resolve::ref_::{AnyDotExprResolveVariant, FieldResolveVariant, MethodResolveVariant};
use rover_core::resolve::{
    AnyScopeEntry, AssocItemScopeEntry, ImplLookup, KnownItems, Namespaces, ScopeEntry,
    SimpleScopeEntry,
};
use rover_core::types::Substitution;
use rover_core::types::infer::{ExpectedType, RsInferenceContext};
use rover_core::types::ty::Ty;
use rover_syntax::generated::nodes::{RsExpr, RsFunction, RsUseItem};
use rover_syntax::literal::MacroBraces;
use rustc_hash::FxHashSet;

use crate::completion::rs_common_completion_provider::RsCompletionContext;
use crate::completion::rs_lookup_element::{KeywordKind, RsLookupElement, RsLookupElementProperties};
use crate::framework::completion::{InsertHandler, InsertionContext, LookupElement};

pub const DEFAULT_PRIORITY: f64 = 0.0;

/// Something that can be turned into a completion item.
pub trait CompletionEntity {
    fn ret_ty(&self, db: &RoverDb, items: &KnownItems) -> Option<Ty>;

    fn get_base_lookup_element_properties(
        &self,
        db: &RoverDb,
        context: &RsCompletionContext<'_>,
    ) -> RsLookupElementProperties;

    fn create_base_lookup_element(
        &self,
        db: &RoverDb,
        context: &RsCompletionContext<'_>,
    ) -> LookupElement;
}

/// The scope entries completion items are created for: the entries of path completion and the
/// methods and fields of dot expression completion.
#[derive(Debug, Clone)]
pub enum CompletionScopeEntry {
    Scope(AnyScopeEntry),
    DotExpr(AnyDotExprResolveVariant),
}

impl ScopeEntry for CompletionScopeEntry {
    fn name(&self) -> &str {
        match self {
            CompletionScopeEntry::Scope(entry) => entry.name(),
            CompletionScopeEntry::DotExpr(entry) => entry.name(),
        }
    }

    fn element(&self) -> AnyRsElement {
        match self {
            CompletionScopeEntry::Scope(entry) => entry.element(),
            CompletionScopeEntry::DotExpr(entry) => entry.element(),
        }
    }

    fn namespaces(&self) -> Namespaces {
        match self {
            CompletionScopeEntry::Scope(entry) => entry.namespaces(),
            CompletionScopeEntry::DotExpr(entry) => entry.namespaces(),
        }
    }

    fn subst(&self) -> &Substitution {
        match self {
            CompletionScopeEntry::Scope(entry) => entry.subst(),
            CompletionScopeEntry::DotExpr(entry) => entry.subst(),
        }
    }

    fn do_copy_with_ns(&self, namespaces: Namespaces) -> CompletionScopeEntry {
        match self {
            CompletionScopeEntry::Scope(entry) => {
                CompletionScopeEntry::Scope(entry.do_copy_with_ns(namespaces))
            }
            CompletionScopeEntry::DotExpr(entry) => {
                CompletionScopeEntry::DotExpr(entry.do_copy_with_ns(namespaces))
            }
        }
    }
}

impl From<AnyScopeEntry> for CompletionScopeEntry {
    fn from(entry: AnyScopeEntry) -> CompletionScopeEntry {
        CompletionScopeEntry::Scope(entry)
    }
}

impl From<SimpleScopeEntry> for CompletionScopeEntry {
    fn from(entry: SimpleScopeEntry) -> CompletionScopeEntry {
        CompletionScopeEntry::Scope(entry.into())
    }
}

impl From<AssocItemScopeEntry> for CompletionScopeEntry {
    fn from(entry: AssocItemScopeEntry) -> CompletionScopeEntry {
        CompletionScopeEntry::Scope(entry.into())
    }
}

impl From<AnyDotExprResolveVariant> for CompletionScopeEntry {
    fn from(entry: AnyDotExprResolveVariant) -> CompletionScopeEntry {
        CompletionScopeEntry::DotExpr(entry)
    }
}

impl From<FieldResolveVariant> for CompletionScopeEntry {
    fn from(entry: FieldResolveVariant) -> CompletionScopeEntry {
        CompletionScopeEntry::DotExpr(AnyDotExprResolveVariant::Field(entry))
    }
}

impl From<MethodResolveVariant> for CompletionScopeEntry {
    fn from(entry: MethodResolveVariant) -> CompletionScopeEntry {
        CompletionScopeEntry::DotExpr(AnyDotExprResolveVariant::Method(entry))
    }
}

/// The completion entity of an element visible in scope.
#[derive(Debug, Clone)]
pub struct ScopedBaseCompletionEntity {
    scope_entry: CompletionScopeEntry,
    element: AnyRsElement,
}

impl ScopedBaseCompletionEntity {
    pub fn new(scope_entry: CompletionScopeEntry) -> ScopedBaseCompletionEntity {
        let element = scope_entry.element();
        ScopedBaseCompletionEntity {
            scope_entry,
            element,
        }
    }
}

/// The lang item names of the traits of overloadable operators.
static OPERATOR_TRAIT_LANG_ITEMS: LazyLock<FxHashSet<&'static str>> = LazyLock::new(|| {
    AnyOverloadableBinaryOperator::values()
        .iter()
        .map(|op| op.item_name())
        .collect()
});

impl CompletionEntity for ScopedBaseCompletionEntity {
    fn ret_ty(&self, db: &RoverDb, items: &KnownItems) -> Option<Ty> {
        as_ty(db, &self.element, items)
    }

    fn get_base_lookup_element_properties(
        &self,
        db: &RoverDb,
        context: &RsCompletionContext<'_>,
    ) -> RsLookupElementProperties {
        todo!()
    }

    fn create_base_lookup_element(
        &self,
        db: &RoverDb,
        context: &RsCompletionContext<'_>,
    ) -> LookupElement {
        todo!()
    }
}

fn is_mutable_method_on_const_reference(
    db: &RoverDb,
    method: &PsiNode<RsFunction>,
    call: Option<&AnyRsElement>,
) -> bool {
    todo!()
}

fn has_mut_binding(db: &RoverDb, expr: &PsiNode<RsExpr>) -> bool {
    todo!()
}

pub fn create_lookup_element_scope_entry(
    db: &RoverDb,
    scope_entry: CompletionScopeEntry,
    context: &RsCompletionContext<'_>,
    location_string: Option<&str>,
    insert_handler: Arc<dyn InsertHandler>,
) -> LookupElement {
    create_lookup_element_completion_entity(
        db,
        &ScopedBaseCompletionEntity::new(scope_entry),
        context,
        location_string,
        insert_handler,
    )
}

pub fn create_lookup_element_completion_entity(
    db: &RoverDb,
    completion_entity: &dyn CompletionEntity,
    context: &RsCompletionContext<'_>,
    location_string: Option<&str>,
    insert_handler: Arc<dyn InsertHandler>,
) -> LookupElement {
    todo!()
}

pub trait LookupElementsRsInferenceContextExt {
    /// The substitution of the type parameters of the owner of `scope_entry` (an impl or a
    /// trait), with the type variables resolved as far as possible.
    fn get_substitution(&self, scope_entry: &CompletionScopeEntry) -> Substitution;
}

impl LookupElementsRsInferenceContextExt for RsInferenceContext<'_> {
    fn get_substitution(&self, scope_entry: &CompletionScopeEntry) -> Substitution {
        todo!()
    }
}

/// The type of the expression the element is used in, if it's known without inference.
fn as_ty(db: &RoverDb, element: &AnyRsElement, items: &KnownItems) -> Option<Ty> {
    todo!()
}

pub trait LookupElementsLookupElementExt {
    fn to_rs_lookup_element(self, properties: RsLookupElementProperties) -> LookupElement;

    fn to_keyword_element(self, keyword_kind: KeywordKind) -> LookupElement;
}

impl LookupElementsLookupElementExt for LookupElement {
    fn to_rs_lookup_element(self, properties: RsLookupElementProperties) -> LookupElement {
        RsLookupElement::new(self, properties).into()
    }

    fn to_keyword_element(self, keyword_kind: KeywordKind) -> LookupElement {
        self.to_rs_lookup_element(RsLookupElementProperties {
            keyword_kind,
            ..RsLookupElementProperties::default()
        })
    }
}

fn get_lookup_element_builder(
    db: &RoverDb,
    element: &AnyRsElement,
    context: &RsCompletionContext<'_>,
    scope_name: &str,
    subst: &Substitution,
) -> LookupElement {
    todo!()
}

fn get_fields_owner_tail_text(db: &RoverDb, owner: &AnyRsFieldsOwner, subst: &Substitution) -> String {
    todo!()
}

/// Inserts the parts of the completed item that usually follow its name: `()` after functions,
/// `!()` after macros, `<>` after generic types, `::` after `crate`/`self`/`super`, `;` in use
/// items, etc.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsDefaultInsertHandler;

impl InsertHandler for RsDefaultInsertHandler {
    fn handle_insert(&self, context: &mut InsertionContext<'_>, item: &LookupElement) {
        todo!()
    }
}

impl RsDefaultInsertHandler {
    /// Completes the insertion of `element` named `scope_name` by `item`.
    pub fn handle_insert_rs_element(
        &self,
        element: &AnyRsElement,
        scope_name: &str,
        context: &mut InsertionContext<'_>,
        item: &LookupElement,
    ) {
        todo!()
    }

    fn append_macro_braces(
        &self,
        context: &mut InsertionContext<'_>,
        get_braces: impl FnOnce() -> MacroBraces,
    ) {
        todo!()
    }
}

fn append_semicolon(context: &mut InsertionContext<'_>, cur_use_item: Option<&PsiNode<RsUseItem>>) {
    todo!()
}

fn add_generic_type_completion(element: &AnyRsGenericDeclaration, context: &mut InsertionContext<'_>) {
    todo!()
}

/// When a user types `(` while completing, the completion is invoked with the selected item.
/// If `()` is inserted for the item (e.g. a function), the user would get double parentheses.
fn do_not_add_open_paren_completion_char(context: &mut InsertionContext<'_>) {
    todo!()
}

pub trait LookupElementsInsertionContextExt {
    /// The element of type `T` at the end of the inserted text, IntelliJ's
    /// `PsiTreeUtil.findElementOfClassAtOffset` at `tail_offset - 1`.
    fn get_element_of_type<T: FromPsiNode>(&self, strict: bool) -> Option<T>;

    fn already_has_call_parens(&self) -> bool;

    /// Whether `c` follows the inserted text, possibly after spaces and tabs.
    fn next_char_is(&self, c: char) -> bool;
}

impl LookupElementsInsertionContextExt for InsertionContext<'_> {
    fn get_element_of_type<T: FromPsiNode>(&self, strict: bool) -> Option<T> {
        todo!()
    }

    fn already_has_call_parens(&self) -> bool {
        self.next_char_is('(')
    }

    fn next_char_is(&self, c: char) -> bool {
        index_of_skipping_space(self.document().text(), c, usize::from(self.tail_offset())).is_some()
    }
}

fn should_append_double_colon_to_mod(
    db: &RoverDb,
    element: Option<&PsiNode<RsNode>>,
    scope_name: &str,
) -> bool {
    todo!()
}

fn is_in_use_group(context: &InsertionContext<'_>) -> bool {
    todo!()
}

fn already_has_angle_brackets(context: &InsertionContext<'_>) -> bool {
    context.next_char_is('<')
}

fn already_has_struct_braces(context: &InsertionContext<'_>) -> bool {
    context.next_char_is('{')
}

pub trait LookupElementsRsElementExt {
    /// Whether the element is one of the `Fn`, `FnMut` and `FnOnce` traits.
    fn is_fn_like_trait(&self, db: &RoverDb) -> bool;
}

impl<T: RsElement + ?Sized> LookupElementsRsElementExt for T {
    fn is_fn_like_trait(&self, db: &RoverDb) -> bool {
        todo!()
    }
}

/// ` of Trait` for the methods of trait impls.
fn get_extra_tail_text(db: &RoverDb, function: &PsiNode<RsFunction>, subst: &Substitution) -> String {
    todo!()
}

fn index_of_skipping_space(text: &str, c: char, start_index: usize) -> Option<usize> {
    for (i, current) in text.get(start_index..)?.char_indices() {
        if current == c {
            return Some(start_index + i);
        }
        if current != ' ' && current != '\t' {
            return None;
        }
    }
    None
}

/// Whether the element can be exported, i.e. it is not local to a function body or an
/// initializer.
fn can_be_exported(db: &RoverDb, element: &AnyRsElement) -> bool {
    todo!()
}

fn is_compatible_types(
    lookup: &ImplLookup<'_>,
    actual_ty: Option<&Ty>,
    expected_type: Option<&ExpectedType>,
) -> bool {
    todo!()
}

#[derive(Debug, Clone, Copy)]
pub struct LookupElementsTestmarks;

impl LookupElementsTestmarks {
    pub const DO_NOT_ADD_OPEN_PAREN_COMPLETION_CHAR: Testmark =
        Testmark::new("LookupElementsTestmarks.DoNotAddOpenParenCompletionChar");
}
