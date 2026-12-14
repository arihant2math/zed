//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/LookupElements.kt

use std::iter;
use std::sync::{Arc, LazyLock};

use rover_base::icons::{RsIcon, RsIcons};
use rover_base::ids::TreeId;
use rover_base::openapiext::Testmark;
use rover_base::text::TextSize;
use rover_base::user_data::Key;
use rover_core::doc::psi::RsDocPathLinkParent;
use rover_core::presentation::{
    RsPsiRendererRsExprExt, RsPsiRendererRsTraitRefExt, RsPsiRendererRsTypeReferenceExt,
    RsPsiRendererRsValueParameterListExt, TypeRenderingExt,
};
use rover_core::psi::element::{
    AnyRsElement, AnyRsItemElement, AnyRsMod, AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode,
    RsElement, RsNode,
};
use rover_core::psi::ext::*;
use rover_core::resolve::ref_::{
    AnyDotExprResolveVariant, FieldResolveVariant, MethodResolveVariant,
};
use rover_core::resolve::{
    AnyScopeEntry, AssocItemScopeEntry, ImplLookup, KnownItems, KnownItemsRsElementExt, KnownMacro,
    Namespaces, ScopeEntry, SimpleScopeEntry, TraitImplSource,
};
use rover_core::types::Substitution;
use rover_core::types::extensions::{
    ExtensionsRsExprExt, ExtensionsRsPatBindingExt, ExtensionsRsTypeReferenceExt,
};
use rover_core::types::infer::{ExpectedType, RsInferenceContext};
use rover_core::types::ty::{Ty, TyKind, TypeFoldable, TypeFolder};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsConstParameter, RsConstant, RsEnumItem, RsEnumVariant, RsExpr, RsExternCrateItem,
    RsFieldLookup, RsFunction, RsImplItem, RsMacro2, RsMacroBinding, RsModDeclItem, RsModItem,
    RsNamedFieldDecl, RsPatBinding, RsPath, RsPathExpr, RsSelfParameter, RsStructItem,
    RsTraitAlias, RsTraitItem, RsTupleFieldDecl, RsTypeAlias, RsTypeReference, RsUseGroup,
    RsUseItem,
};
use rover_syntax::literal::{MacroBraces, RS_RAW_PREFIX, can_be_escaped};
use rover_syntax::names_validator::RsNamesValidator;
use rover_syntax::parser::parse_file_with_origin;
use rover_syntax::red::{SyntaxNode, TreeOrigin};
use rustc_hash::FxHashSet;

use crate::completion::rs_common_completion_provider::RsCompletionContext;
use crate::completion::rs_keyword_completion_provider::RsKeywordCompletionProviderExt;
use crate::completion::rs_lookup_element::{
    ConstructorKind, ElementKind, KeywordKind, RsLookupElement, RsLookupElementProperties,
};
use crate::framework::action::find_element_at;
use crate::framework::completion::{InsertHandler, InsertionContext, LookupElement};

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
        let element = &self.element;
        let function = element.cast::<PsiNode<RsFunction>>();

        let is_method_self_type_incompatible = function.as_ref().is_some_and(|function| {
            function.is_method(db)
                && is_mutable_method_on_const_reference(db, function, context.context.as_ref())
        });

        // It's visible and can't be exported = it's local
        let is_local = context.is_simple_path && !can_be_exported(db, element);

        let element_kind = if is_deprecated(db, element) {
            ElementKind::Deprecated
        } else {
            match element.kind() {
                SyntaxKind::MACRO => ElementKind::Macro,
                SyntaxKind::PAT_BINDING => ElementKind::Variable,
                SyntaxKind::ENUM_VARIANT => ElementKind::EnumVariant,
                SyntaxKind::NAMED_FIELD_DECL | SyntaxKind::TUPLE_FIELD_DECL => {
                    ElementKind::FieldDecl
                }
                SyntaxKind::FUNCTION if function.as_ref().is_some_and(|it| it.is_assoc_fn(db)) => {
                    ElementKind::AssocFn
                }
                _ => ElementKind::Default,
            }
        };

        let is_inherent_impl_member = AnyRsAbstractable::from_psi_node(element.psi())
            .is_some_and(|it| it.owner(db).is_inherent_impl());

        let source = assoc_item_source(&self.scope_entry);

        let is_operator_method = function.is_some()
            && source
                .and_then(|source| source.implemented_trait(db))
                .and_then(|trait_| trait_.element.lang_attribute(db))
                .is_some_and(|lang| OPERATOR_TRAIT_LANG_ITEMS.contains(lang.as_str()));

        let is_blanket_impl_member = source.is_some_and(|source| {
            matches!(source, TraitImplSource::ExplicitImpl(_))
                && source
                    .type_(db)
                    .is_some_and(|ty| matches!(ty.kind(), TyKind::TypeParameter(_)))
        });

        // `impl<T> Trait for T { fn make(..) -> Self }` constructs every type, not this one
        let constructor_kind = match &function {
            Some(function) if !is_blanket_impl_member => constructor_kind(db, function),
            _ => ConstructorKind::NotAConstructor,
        };

        let constant = element.cast::<PsiNode<RsConstant>>();
        RsLookupElementProperties {
            is_self_type_compatible: !is_method_self_type_incompatible,
            is_local,
            element_kind,
            is_inherent_impl_member,
            constructor_kind,
            is_operator_method,
            is_blanket_impl_member,
            is_unsafe_fn: function
                .as_ref()
                .is_some_and(|it| it.is_actually_unsafe(db)),
            is_async_fn: function.as_ref().is_some_and(|it| it.is_async(db)),
            is_const_fn_or_const: function.as_ref().is_some_and(|it| it.is_const(db))
                || constant.is_some_and(|it| it.is_const(db)),
            is_extern_fn: function.as_ref().is_some_and(|it| it.is_extern(db)),
            ..RsLookupElementProperties::default()
        }
    }

    fn create_base_lookup_element(
        &self,
        db: &RoverDb,
        context: &RsCompletionContext<'_>,
    ) -> LookupElement {
        let subst = context
            .lookup()
            .map(|lookup| scope_entry_substitution(lookup.ctx(), lookup, &self.scope_entry))
            .unwrap_or_default();
        get_lookup_element_builder(db, &self.element, context, self.scope_entry.name(), &subst)
    }
}

/// Whether `function` is an associated function returning the type of its impl or trait.
fn constructor_kind(db: &RoverDb, function: &PsiNode<RsFunction>) -> ConstructorKind {
    if function.has_self_parameters(db) {
        return ConstructorKind::NotAConstructor;
    }
    let ret = function.raw_return_type(db);
    let returns_self = match function.owner(db) {
        RsAbstractableOwner::Trait(_) => ret.is_self(),
        RsAbstractableOwner::Impl { impl_, .. } => {
            ret.is_self()
                || impl_
                    .type_reference(db)
                    .is_some_and(|it| same_type_constructor(&ret, &it.raw_type(db)))
        }
        RsAbstractableOwner::Free | RsAbstractableOwner::Foreign => false,
    };
    if !returns_self {
        ConstructorKind::NotAConstructor
    } else if function.value_parameters(db).is_empty() {
        ConstructorKind::Nullary
    } else {
        ConstructorKind::WithParameters
    }
}

fn same_type_constructor(ty: &Ty, other: &Ty) -> bool {
    match (ty.kind(), other.kind()) {
        (TyKind::Adt(a), TyKind::Adt(b)) => a.item == b.item,
        (TyKind::Unknown, _) | (_, TyKind::Unknown) => false,
        _ => ty == other,
    }
}

/// The source of the associated item a scope entry refers to, IntelliJ-Rust's
/// `AssocItemScopeEntryBase.source`.
fn assoc_item_source(scope_entry: &CompletionScopeEntry) -> Option<&TraitImplSource> {
    match scope_entry {
        CompletionScopeEntry::Scope(AnyScopeEntry::AssocItem(entry)) => Some(&entry.source),
        CompletionScopeEntry::DotExpr(AnyDotExprResolveVariant::Method(entry)) => {
            Some(&entry.source)
        }
        _ => None,
    }
}

fn is_deprecated(db: &RoverDb, element: &AnyRsElement) -> bool {
    AnyRsDocAndAttributeOwner::from_psi_node(element.psi()).is_some_and(|owner| {
        owner
            .query_attributes(db)
            .deprecated_attribute(db)
            .is_some()
    })
}

fn is_mutable_method_on_const_reference(
    db: &RoverDb,
    method: &PsiNode<RsFunction>,
    call: Option<&AnyRsElement>,
) -> bool {
    let Some(call) = call else {
        return false;
    };
    let Some(self_) = method.self_parameter(db) else {
        return false;
    };
    if !self_.is_ref(db) || !self_.mutability(db).is_mut() {
        return false;
    }

    // now we know that the method takes &mut self
    let Some(field_lookup) = call.cast::<PsiNode<RsFieldLookup>>() else {
        return false;
    };
    let expr = field_lookup.receiver(db);

    let is_mutable = match expr.type_(db).kind() {
        TyKind::Reference(reference) => reference.mutability.is_mut(),
        _ => has_mut_binding(db, &expr),
    };

    !is_mutable
}

fn has_mut_binding(db: &RoverDb, expr: &PsiNode<RsExpr>) -> bool {
    let Some(path_expr) = expr.cast::<RsPathExpr>() else {
        return true;
    };
    let Some(binding) = path_expr
        .path(db)
        .and_then(|path| path.reference(db))
        .and_then(|reference| reference.resolve(db))
        .and_then(|resolved| resolved.cast::<PsiNode<RsPatBinding>>())
    else {
        return true;
    };
    binding.mutability(db).is_mut()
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
    let mut lookup = completion_entity
        .create_base_lookup_element(db, context)
        .with_shared_insert_handler(insert_handler);
    if let Some(location_string) = location_string {
        lookup = append_tail_text(lookup, &format!(" ({location_string})"), true);
    }

    let is_compatible_types = context.lookup().is_some_and(|lookup| {
        is_compatible_types(
            lookup,
            completion_entity.ret_ty(db, lookup.items()).as_ref(),
            context.expected_ty.as_ref(),
        )
    });

    let properties = RsLookupElementProperties {
        is_return_type_conforms_to_expected_type: is_compatible_types,
        ..completion_entity.get_base_lookup_element_properties(db, context)
    };

    lookup.to_rs_lookup_element(properties)
}

pub trait LookupElementsRsInferenceContextExt {
    /// The substitution of the type parameters of the owner of `scope_entry` (an impl or a
    /// trait), with the type variables resolved as far as possible.
    fn get_substitution(&self, scope_entry: &CompletionScopeEntry) -> Substitution;
}

impl LookupElementsRsInferenceContextExt for RsInferenceContext<'_> {
    fn get_substitution(&self, scope_entry: &CompletionScopeEntry) -> Substitution {
        let lookup = ImplLookup::relative_to(self.db, &scope_entry.element());
        scope_entry_substitution(self, &lookup, scope_entry)
    }
}

fn scope_entry_substitution<'db>(
    ctx: &RsInferenceContext<'db>,
    lookup: &ImplLookup<'db>,
    scope_entry: &CompletionScopeEntry,
) -> Substitution {
    let owner_substitution = match scope_entry {
        CompletionScopeEntry::Scope(AnyScopeEntry::AssocItem(entry)) => ctx
            .instantiate_method_owner_substitution_assoc_item_scope_entry_base(lookup, entry, None),
        CompletionScopeEntry::DotExpr(AnyDotExprResolveVariant::Method(entry)) => {
            let entry = AssocItemScopeEntry::new(
                entry.name.clone(),
                AnyRsAbstractable::from(entry.element.clone()),
                Namespaces::VALUES,
                Substitution::empty(),
                entry.self_ty.clone(),
                entry.source.clone(),
            );
            ctx.instantiate_method_owner_substitution_assoc_item_scope_entry_base(
                lookup, &entry, None,
            )
        }
        CompletionScopeEntry::DotExpr(AnyDotExprResolveVariant::Field(entry)) => {
            return entry.self_ty.type_parameter_values(ctx.db);
        }
        CompletionScopeEntry::Scope(_) => return Substitution::empty(),
    };
    owner_substitution
        .map_type_values(|_, value| ctx.resolve_type_vars_if_possible(value))
        .map_const_values(|_, value| ctx.resolve_type_vars_if_possible(value))
}

/// The type of the expression the element is used in, if it's known without inference.
fn as_ty(db: &RoverDb, element: &AnyRsElement, items: &KnownItems) -> Option<Ty> {
    let psi = element.psi();
    match element.kind() {
        SyntaxKind::CONSTANT => psi
            .cast::<RsConstant>()?
            .type_reference(db)
            .map(|it| it.norm_type(db)),
        SyntaxKind::CONST_PARAMETER => psi
            .cast::<RsConstParameter>()?
            .type_reference(db)
            .map(|it| it.norm_type(db)),
        SyntaxKind::NAMED_FIELD_DECL | SyntaxKind::TUPLE_FIELD_DECL => {
            AnyRsFieldDecl::from_psi_node(psi)?
                .type_reference(db)
                .map(|it| it.norm_type(db))
        }
        SyntaxKind::FUNCTION => psi
            .cast::<RsFunction>()?
            .ret_type(db)?
            .type_reference(db)
            .map(|it| it.norm_type(db)),
        SyntaxKind::STRUCT_ITEM => Some(psi.cast::<RsStructItem>()?.declared_type(db)),
        SyntaxKind::ENUM_VARIANT => Some(
            psi.cast::<RsEnumVariant>()?
                .parent_enum(db)
                .declared_type(db),
        ),
        SyntaxKind::PAT_BINDING => Some(psi.cast::<RsPatBinding>()?.type_(db)),
        SyntaxKind::MACRO | SyntaxKind::MACRO_2 => {
            let macro_ = AnyRsMacroDefinitionBase::from_psi_node(psi)?;
            Some(KnownMacro::of(db, &macro_)?.ret_ty(db, items))
        }
        _ => None,
    }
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

/// The element a lookup element was created for, kept alongside the [`NodeKey`] of the element
/// so that elements of non-physical trees (e.g. locals of the completion copy) are available to
/// insert handlers.
///
/// [`NodeKey`]: rover_syntax::ptr::NodeKey
static LOOKUP_ELEMENT_PSI: Key<AnyRsElement> = Key::new("LOOKUP_ELEMENT_PSI");

/// The element `item` was created for, IntelliJ's `LookupElement.getPsiElement`.
fn lookup_element_psi(db: &RoverDb, item: &LookupElement) -> Option<AnyRsElement> {
    if let Some(element) = item.user_data().get(&LOOKUP_ELEMENT_PSI) {
        return Some(AnyRsElement::clone(&element));
    }
    let key = item.psi_element()?;
    let node = PsiNode::<RsNode>::from_file_ptr(db, key.tree_id.file_id()?, key.ptr)?;
    AnyRsElement::from_psi_node(node)
}

/// IntelliJ's `LookupElementBuilder.appendTailText`: the grayness of an existing tail text is
/// kept.
fn append_tail_text(item: LookupElement, text: &str, grayed: bool) -> LookupElement {
    match item.tail_text() {
        Some(tail_text) => {
            let tail_text = format!("{tail_text}{text}");
            let grayed = item.is_tail_text_grayed();
            item.with_tail_text(tail_text, grayed)
        }
        None => item.with_tail_text(text, grayed),
    }
}

fn with_type_text(item: LookupElement, text: Option<String>) -> LookupElement {
    match text {
        Some(text) => item.with_type_text(text),
        None => item,
    }
}

fn get_lookup_element_builder(
    db: &RoverDb,
    element: &AnyRsElement,
    context: &RsCompletionContext<'_>,
    scope_name: &str,
    subst: &Substitution,
) -> LookupElement {
    let psi = element.psi();
    let base = LookupElement::create(scope_name).with_psi_element(element.node_key());
    base.user_data().put(&LOOKUP_ELEMENT_PSI, element.clone());
    let icon = if element.kind() == SyntaxKind::FILE {
        Some(RsIcons::MODULE)
    } else {
        element_icon(db, &psi)
    };
    let base = match icon {
        Some(icon) => base.with_icon(icon),
        None => base,
    };
    let base = if is_deprecated(db, element) {
        base.strikeout()
    } else {
        base
    };

    match element.kind() {
        SyntaxKind::FILE | SyntaxKind::MOD_ITEM => {
            let context_psi = context.context.as_ref().map(PsiElement::psi);
            if should_append_double_colon_to_mod(db, context_psi.as_ref(), scope_name) {
                base.with_tail_text("::", false)
            } else {
                base
            }
        }

        SyntaxKind::CONSTANT => {
            let Some(constant) = psi.cast::<RsConstant>() else {
                return base;
            };
            let type_reference = constant.type_reference(db);
            let tail_text = constant.expr(db).and_then(|expr| {
                let expected_ty = type_reference
                    .as_ref()
                    .map_or_else(|| expr.type_(db), |it| it.norm_type(db));
                let text = expr.get_stub_only_text(db, subst, Some(&expected_ty));
                (text != "{}").then(|| format!(" = {text}"))
            });
            let base = with_type_text(
                base,
                type_reference.map(|it| it.get_stub_only_text(db, subst, true, true)),
            );
            match tail_text {
                Some(tail_text) => base.with_tail_text(tail_text, false),
                None => base,
            }
        }
        SyntaxKind::CONST_PARAMETER => with_type_text(
            base,
            psi.cast::<RsConstParameter>()
                .and_then(|it| it.type_reference(db))
                .map(|it| it.get_stub_only_text(db, subst, true, true)),
        ),
        SyntaxKind::NAMED_FIELD_DECL | SyntaxKind::TUPLE_FIELD_DECL => with_type_text(
            base.bold(),
            AnyRsFieldDecl::from_psi_node(psi)
                .and_then(|it| it.type_reference(db))
                .map(|it| it.get_stub_only_text(db, subst, true, true)),
        ),
        SyntaxKind::TRAIT_ITEM => base,

        SyntaxKind::FUNCTION => {
            let Some(function) = psi.cast::<RsFunction>() else {
                return base;
            };
            if !function.is_proc_macro_def(db) {
                let type_text = function
                    .ret_type(db)
                    .and_then(|it| it.type_reference(db))
                    .map_or_else(
                        || "()".to_owned(),
                        |it| it.get_stub_only_text(db, subst, true, true),
                    );
                let tail_text = function.value_parameter_list(db).map_or_else(
                    || "()".to_owned(),
                    |it| it.get_stub_only_text(db, subst, true),
                );
                let base = base
                    .with_type_text(type_text)
                    .with_tail_text(tail_text, false);
                append_tail_text(base, &get_extra_tail_text(db, &function, subst), true)
            } else if function.is_bang_proc_macro_def(db) {
                base.with_tail_text("!", false)
            } else {
                // attr proc macro
                base
            }
        }

        SyntaxKind::STRUCT_ITEM => {
            let Some(owner) = AnyRsFieldsOwner::from_psi_node(psi) else {
                return base;
            };
            base.with_tail_text(get_fields_owner_tail_text(db, &owner, subst), false)
        }

        SyntaxKind::ENUM_VARIANT => {
            let Some(variant) = psi.cast::<RsEnumVariant>() else {
                return base;
            };
            let enum_name = variant
                .stub_ancestor_strict::<PsiNode<RsEnumItem>>(db)
                .and_then(|it| it.name(db))
                .unwrap_or_default();
            let owner = AnyRsFieldsOwner::from(variant);
            base.with_type_text(enum_name)
                .with_tail_text(get_fields_owner_tail_text(db, &owner, subst), false)
        }

        SyntaxKind::PAT_BINDING => {
            let Some(binding) = psi.cast::<RsPatBinding>() else {
                return base;
            };
            let ty = binding.type_(db);
            let type_text = if ty.is_unknown() {
                String::new()
            } else {
                render_ty(db, &ty)
            };
            base.with_type_text(type_text)
        }

        SyntaxKind::MACRO_BINDING => with_type_text(
            base,
            psi.cast::<RsMacroBinding>()
                .and_then(|it| it.fragment_specifier(db))
                .map(String::from),
        ),

        SyntaxKind::MACRO | SyntaxKind::MACRO_2 => base.with_tail_text("!", false),

        _ => base,
    }
}

/// `Ty.toString()`: the type rendered without type alias names.
fn render_ty(db: &RoverDb, ty: &Ty) -> String {
    ty.render(
        db,
        None,
        usize::MAX,
        "<unknown>",
        "<anonymous>",
        "'<unknown>",
        "<unknown>",
        "{integer}",
        "{float}",
        &FxHashSet::default(),
        true,
        false,
        false,
        false,
    )
}

/// The icon of the element, IntelliJ's `PsiElement.getIcon(0)`.
/// Elements without an icon of their own get the icon of their file type.
fn element_icon(db: &RoverDb, psi: &PsiNode<RsNode>) -> Option<RsIcon> {
    let icon = match psi.kind() {
        SyntaxKind::CONSTANT => RsAbstractable::icon(&psi.cast::<RsConstant>()?, db, 0, true),
        SyntaxKind::FUNCTION => RsAbstractable::icon(&psi.cast::<RsFunction>()?, db, 0, true),
        SyntaxKind::TYPE_ALIAS => RsAbstractable::icon(&psi.cast::<RsTypeAlias>()?, db, 0, true),
        SyntaxKind::ENUM_ITEM => psi.cast::<RsEnumItem>()?.icon(db, 0),
        SyntaxKind::ENUM_VARIANT => psi.cast::<RsEnumVariant>()?.icon(db, 0),
        SyntaxKind::EXTERN_CRATE_ITEM => psi.cast::<RsExternCrateItem>()?.icon(db, 0),
        SyntaxKind::IMPL_ITEM => psi.cast::<RsImplItem>()?.icon(db, 0),
        SyntaxKind::MACRO => RsIcons::MACRO,
        SyntaxKind::MACRO_2 => psi
            .cast::<RsMacro2>()?
            .icon_with_visibility(db, 0, RsIcons::MACRO2),
        SyntaxKind::MOD_DECL_ITEM => psi.cast::<RsModDeclItem>()?.icon(db, 0),
        SyntaxKind::MOD_ITEM => psi.cast::<RsModItem>()?.icon(db, 0),
        SyntaxKind::NAMED_FIELD_DECL => psi.cast::<RsNamedFieldDecl>()?.icon(db, 0),
        SyntaxKind::PAT_BINDING => psi.cast::<RsPatBinding>()?.icon(db, 0),
        SyntaxKind::SELF_PARAMETER => psi.cast::<RsSelfParameter>()?.icon(db, 0),
        SyntaxKind::STRUCT_ITEM => psi.cast::<RsStructItem>()?.icon(db, 0),
        SyntaxKind::TRAIT_ALIAS => psi.cast::<RsTraitAlias>()?.icon(db, 0),
        SyntaxKind::TRAIT_ITEM => psi.cast::<RsTraitItem>()?.icon(db, 0),
        SyntaxKind::TUPLE_FIELD_DECL => psi.cast::<RsTupleFieldDecl>()?.icon(db, 0),
        _ => RsIcons::RUST_FILE,
    };
    Some(icon)
}

fn get_fields_owner_tail_text(
    db: &RoverDb,
    owner: &AnyRsFieldsOwner,
    subst: &Substitution,
) -> String {
    if owner.block_fields(db).is_some() {
        " { ... }".to_owned()
    } else if owner.tuple_fields(db).is_some() {
        let fields = owner
            .positional_fields(db)
            .into_iter()
            .map(|field| {
                field
                    .type_reference(db)
                    .map(|it| it.get_stub_only_text(db, subst, true, true))
                    .unwrap_or_default()
            })
            .collect::<Vec<_>>();
        format!("({})", fields.join(", "))
    } else {
        String::new()
    }
}

/// Inserts the parts of the completed item that usually follow its name: `()` after functions,
/// `!()` after macros, `<>` after generic types, `::` after `crate`/`self`/`super`, `;` in use
/// items, etc.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsDefaultInsertHandler;

impl InsertHandler for RsDefaultInsertHandler {
    fn handle_insert(&self, context: &mut InsertionContext<'_>, item: &LookupElement) {
        let Some(element) = lookup_element_psi(context.db, item) else {
            return;
        };
        self.handle_insert_rs_element(&element, item.lookup_string(), context, item);
    }
}

impl RsDefaultInsertHandler {
    /// Completes the insertion of `element` named `scope_name` by `item`.
    pub fn handle_insert_rs_element(
        &self,
        element: &AnyRsElement,
        scope_name: &str,
        context: &mut InsertionContext<'_>,
        _item: &LookupElement,
    ) {
        let db = context.db;
        let psi = element.psi();

        let should_escape_name = is_name_identifier_owner(element.kind())
            && !RsNamesValidator::is_identifier(scope_name)
            && can_be_escaped(scope_name)
            // Hack for `RsCommonCompletionProvider::add_iterator_methods`
            && !scope_name.starts_with("iter().");
        if should_escape_name {
            let start_offset = context.start_offset();
            insert_string(context, start_offset, RS_RAW_PREFIX);
            // Fixed PSI element escape
            if let Err(error) = context.commit_document() {
                tracing::error!("failed to commit the escaped completion item: {error:?}");
            }
        }

        if let Some(declaration) = AnyRsGenericDeclaration::from_psi_node(psi.clone()) {
            add_generic_type_completion(&declaration, context);
        }

        if context
            .get_element_of_type::<RsDocPathLinkParent>(false)
            .is_some()
        {
            return;
        }

        let cur_use_item = context.get_element_of_type::<PsiNode<RsUseItem>>(false);

        match element.kind() {
            SyntaxKind::FILE | SyntaxKind::MOD_ITEM => {
                let path = context
                    .get_element_of_type::<PsiNode<RsPath>>(false)
                    .map(|it| it.upcast());
                if should_append_double_colon_to_mod(db, path.as_ref(), scope_name) {
                    context.add_suffix("::");
                }
            }

            SyntaxKind::CONSTANT | SyntaxKind::TRAIT_ITEM | SyntaxKind::STRUCT_ITEM => {
                append_semicolon(context, cur_use_item.as_ref());
            }

            SyntaxKind::FUNCTION => {
                let Some(function) = psi.cast::<RsFunction>() else {
                    return;
                };
                if cur_use_item.is_some() {
                    append_semicolon(context, cur_use_item.as_ref());
                } else if function.is_proc_macro_def(db) {
                    if function.is_bang_proc_macro_def(db) {
                        self.append_macro_braces(context, || function.preferred_braces(db));
                    }
                } else {
                    let is_method_call = context
                        .get_element_of_type::<AnyRsMethodOrField>(false)
                        .is_some();
                    if !context.already_has_call_parens() {
                        let offset = context.selection_end_offset();
                        insert_string(context, offset, "()");
                        do_not_add_open_paren_completion_char(context);
                    }
                    let caret_shift = if function.value_parameters(db).is_empty()
                        && (is_method_call || !function.has_self_parameters(db))
                    {
                        2
                    } else {
                        1
                    };
                    context.editor.move_caret_relatively(caret_shift);
                }
            }

            SyntaxKind::ENUM_VARIANT => {
                if cur_use_item.is_some() {
                    return;
                }
                let Some(variant) = psi.cast::<RsEnumVariant>() else {
                    return;
                };
                // Currently this works only for enum variants (and not for structs). It's
                // because in the case of struct you may want to append an associated function
                // call after a struct name (e.g. `::new()`)
                let (text, shift) = if variant.tuple_fields(db).is_some() {
                    do_not_add_open_paren_completion_char(context);
                    ("()", 1)
                } else if variant.block_fields(db).is_some() {
                    (" {}", 2)
                } else {
                    ("", 0)
                };
                if !(already_has_struct_braces(context) || context.already_has_call_parens()) {
                    let offset = context.selection_end_offset();
                    insert_string(context, offset, text);
                }
                context.editor.move_caret_relatively(shift);
            }

            SyntaxKind::MACRO | SyntaxKind::MACRO_2 => {
                if cur_use_item.is_some() {
                    append_semicolon(context, cur_use_item.as_ref());
                } else if let Some(macro_) = AnyRsMacroDefinitionBase::from_psi_node(psi) {
                    self.append_macro_braces(context, || macro_.preferred_braces(db));
                }
            }

            _ => {}
        }
    }

    fn append_macro_braces(
        &self,
        context: &mut InsertionContext<'_>,
        get_braces: impl FnOnce() -> MacroBraces,
    ) {
        let mut caret_shift = 2;
        let add_braces = !context.next_char_is('!');
        if add_braces {
            let braces = get_braces();
            let mut text = String::from("!");
            if braces == MacroBraces::Braces {
                text.push(' ');
                caret_shift = 3;
            }
            text.push_str(braces.open_text());
            text.push_str(braces.close_text());
            let offset = context.selection_end_offset();
            insert_string(context, offset, &text);
        }
        context.editor.move_caret_relatively(caret_shift);
    }
}

/// Whether elements of `kind` are IntelliJ-Rust `RsNameIdentifierOwner`s.
fn is_name_identifier_owner(kind: SyntaxKind) -> bool {
    AnyRsNamedElement::can_cast(kind.raw())
        && !matches!(
            kind,
            SyntaxKind::FILE | SyntaxKind::TYPE_REFERENCE_CODE_FRAGMENT_ELEMENT
        )
}

fn insert_string(context: &mut InsertionContext<'_>, offset: TextSize, text: &str) {
    if let Err(error) = context.editor.insert_string(offset, text) {
        tracing::error!("failed to insert `{text}` after a completion item: {error:?}");
    }
}

fn append_semicolon(context: &mut InsertionContext<'_>, cur_use_item: Option<&PsiNode<RsUseItem>>) {
    let Some(cur_use_item) = cur_use_item else {
        return;
    };
    let has_semicolon = cur_use_item
        .syntax(context.db)
        .last_child_or_token()
        .is_some_and(|it| it.kind() == SyntaxKind::SEMICOLON.raw());
    if !(has_semicolon || is_in_use_group(context)) {
        context.add_suffix(";");
    }
}

fn add_generic_type_completion(
    element: &AnyRsGenericDeclaration,
    context: &mut InsertionContext<'_>,
) {
    let db = context.db;
    // complete only types that have at least one generic parameter without a default
    if element
        .type_parameters(db)
        .iter()
        .all(|it| it.type_reference(db).is_some())
        && element
            .const_parameters(db)
            .iter()
            .all(|it| it.expr(db).is_some())
    {
        return;
    }

    // complete angle brackets only in a type context
    let Some(path) = context.get_element_of_type::<PsiNode<RsPath>>(false) else {
        return;
    };
    if !path
        .parent(db)
        .is_some_and(|parent| RsTypeReference::can_cast(parent.raw_kind()))
    {
        return;
    }

    if element.is_fn_like_trait(db) {
        if !context.already_has_call_parens() {
            let offset = context.selection_end_offset();
            insert_string(context, offset, "()");
            do_not_add_open_paren_completion_char(context);
        }
    } else if !already_has_angle_brackets(context) {
        let offset = context.selection_end_offset();
        insert_string(context, offset, "<>");
    }

    context.editor.move_caret_relatively(1);
}

/// When a user types `(` while completing, the completion is invoked with the selected item.
/// If `()` is inserted for the item (e.g. a function), the user would get double parentheses.
fn do_not_add_open_paren_completion_char(context: &mut InsertionContext<'_>) {
    if context.completion_char() == '(' {
        context.set_add_completion_char(false);
        LookupElementsTestmarks::DO_NOT_ADD_OPEN_PAREN_COMPLETION_CHAR.hit();
    }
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
        let offset = self.tail_offset().checked_sub(TextSize::from(1))?;
        let root = current_syntax(self);
        let leaf = find_element_at(&root, offset)?;
        let (element, range) = leaf.parent_ancestors().find_map(|node| {
            let range = node.text_range();
            T::from_psi_node(PsiNode::new(RsNode::from(node))).map(|element| (element, range))
        })?;
        (!strict || range.start() == offset).then_some(element)
    }

    fn already_has_call_parens(&self) -> bool {
        self.next_char_is('(')
    }

    fn next_char_is(&self, c: char) -> bool {
        index_of_skipping_space(self.document().text(), c, usize::from(self.tail_offset()))
            .is_some()
    }
}

/// The syntax tree of the current text of the document being completed in: the tree of the
/// file if the document is committed, a detached tree of the text otherwise.
fn current_syntax(context: &InsertionContext<'_>) -> SyntaxNode {
    let document = context.document();
    if let Some(host) = context.editor.injection_host() {
        return parse_file_with_origin(
            document.text(),
            TreeOrigin::Doctest {
                tree_id: TreeId::next_ephemeral(),
                host_file: host.file_id,
                host_range: host.range,
            },
        )
        .syntax_node();
    }
    if !document.is_modified()
        && let Some(root) = context.db.rust_syntax(document.file_id())
        && root.text_range().len() == document.len()
    {
        return root;
    }
    parse_file_with_origin(document.text(), TreeOrigin::synthetic()).syntax_node()
}

fn should_append_double_colon_to_mod(
    db: &RoverDb,
    element: Option<&PsiNode<RsNode>>,
    scope_name: &str,
) -> bool {
    let parent = element.and_then(|it| it.parent(db));
    let grandparent = parent.as_ref().and_then(|it| it.parent(db));
    matches!(scope_name, "crate" | "self" | "super")
        && !grandparent.is_some_and(|it| it.kind() == SyntaxKind::USE_GROUP)
        && !parent.is_some_and(|it| it.kind() == SyntaxKind::VIS_RESTRICTION)
}

fn is_in_use_group(context: &InsertionContext<'_>) -> bool {
    context
        .get_element_of_type::<PsiNode<RsUseGroup>>(false)
        .is_some()
}

fn already_has_angle_brackets(context: &InsertionContext<'_>) -> bool {
    context.next_char_is('<')
}

fn already_has_struct_braces(context: &InsertionContext<'_>) -> bool {
    context.next_char_is('{')
}

pub trait LookupElementsRsElementExt {
    /// Whether the element is one of the `Fn` (`Fn`, `FnMut`, `FnOnce`) or `AsyncFn`
    /// (`AsyncFn`, `AsyncFnMut`, `AsyncFnOnce`) traits.
    fn is_fn_like_trait(&self, db: &RoverDb) -> bool;
}

impl<T: RsElement + ?Sized> LookupElementsRsElementExt for T {
    fn is_fn_like_trait(&self, db: &RoverDb) -> bool {
        let known_items = self.known_items(db);
        let psi = self.psi();
        known_items
            .fn_traits(db)
            .chain(known_items.async_fn_traits(db))
            .any(|trait_| trait_.upcast() == psi)
    }
}

/// ` of Trait` for the methods of trait impls.
fn get_extra_tail_text(
    db: &RoverDb,
    function: &PsiNode<RsFunction>,
    subst: &Substitution,
) -> String {
    let Some(trait_ref) = function
        .stub_ancestor_strict::<PsiNode<RsImplItem>>(db)
        .and_then(|impl_| impl_.trait_ref(db))
    else {
        return String::new();
    };
    format!(" of {}", trait_ref.get_stub_only_text(db, subst, true))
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
    if element.kind() == SyntaxKind::ENUM_VARIANT {
        return true;
    }
    let context = iter::successors(element.context(db), |node| node.context(db)).find(|node| {
        node.kind() == SyntaxKind::FILE || AnyRsItemElement::can_cast(node.raw_kind())
    });
    context.is_none_or(|context| AnyRsMod::can_cast(context.raw_kind()))
}

/// Replaces unknown types and type parameters with `!` to ignore them when combining types.
struct UnknownToNeverFolder;

impl TypeFolder for UnknownToNeverFolder {
    fn fold_ty(&mut self, ty: Ty) -> Ty {
        match ty.kind() {
            TyKind::Unknown | TyKind::TypeParameter(_) => Ty::never(),
            _ => ty.super_fold_with(self),
        }
    }
}

fn is_compatible_types(
    lookup: &ImplLookup<'_>,
    actual_ty: Option<&Ty>,
    expected_type: Option<&ExpectedType>,
) -> bool {
    let (Some(actual_ty), Some(expected_type)) = (actual_ty, expected_type) else {
        return false;
    };
    let expected_ty = &expected_type.ty;
    let is_ignored = |ty: &Ty| {
        matches!(
            ty.kind(),
            TyKind::Unknown | TyKind::Never | TyKind::TypeParameter(_)
        )
    };
    if is_ignored(actual_ty) || is_ignored(expected_ty) {
        return false;
    }

    let ty1 = actual_ty.fold_with(&mut UnknownToNeverFolder);
    let ty2 = expected_ty.fold_with(&mut UnknownToNeverFolder);
    if expected_type.coercable {
        lookup.ctx().try_coerce(lookup, &ty1, &ty2).is_ok()
    } else {
        lookup.ctx().combine_types_no_vars(&ty1, &ty2).is_ok()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct LookupElementsTestmarks;

impl LookupElementsTestmarks {
    pub const DO_NOT_ADD_OPEN_PAREN_COMPLETION_CHAR: Testmark =
        Testmark::new("DoNotAddOpenParenCompletionChar");
}

#[cfg(test)]
mod tests {
    use rover_base::ids::FileId;
    use rover_base::vfs::VfsPath;
    use rover_db::Change;
    use rover_syntax::generated::nodes::RsEnumVariant;

    use super::*;
    use crate::framework::completion::{NORMAL_SELECT_CHAR, insert_lookup_element};
    use crate::framework::editor::Editor;

    fn add_file(db: &RoverDb, text: &str) -> FileId {
        let path = VfsPath::new_memory("/main.rs");
        db.apply_change(Change::new().set_file_text(path.clone(), text).clone())
            .unwrap();
        db.vfs().file_id(&path).unwrap()
    }

    fn first<N: AstNode>(db: &RoverDb, file_id: FileId) -> AnyRsElement {
        let node = db
            .rust_syntax(file_id)
            .unwrap()
            .descendants()
            .find_map(N::cast)
            .unwrap();
        AnyRsElement::from_psi_node(PsiNode::new(node).upcast()).unwrap()
    }

    /// Completes `lookup_string` for `element` replacing the identifier prefix ending at the
    /// caret marker `/*caret*/` of `before`.
    fn complete(
        before: &str,
        element: impl Fn(&RoverDb, FileId) -> AnyRsElement,
        lookup_string: &str,
        completion_char: char,
    ) -> String {
        let caret = before.find("/*caret*/").unwrap();
        let text = before.replace("/*caret*/", "");
        let db = RoverDb::new();
        let file_id = add_file(&db, &text);
        let element = element(&db, file_id);
        let prefix_start = text[..caret]
            .rfind(|c: char| !c.is_alphanumeric() && c != '_')
            .map_or(0, |i| i + 1);
        let item = LookupElement::create(lookup_string).with_insert_handler(RsDefaultInsertHandler);
        item.user_data().put(&LOOKUP_ELEMENT_PSI, element);
        let mut editor = Editor::new(file_id, text.as_str());
        editor.move_caret_to_offset(TextSize::try_from(caret).unwrap());
        insert_lookup_element(
            &db,
            &mut editor,
            &item,
            TextSize::try_from(prefix_start).unwrap(),
            completion_char,
        )
        .unwrap();
        let caret = usize::from(editor.caret_offset());
        format!(
            "{}/*caret*/{}",
            &editor.text()[..caret],
            &editor.text()[caret..]
        )
    }

    #[test]
    fn index_of_skipping_space_skips_spaces_and_tabs_only() {
        assert_eq!(index_of_skipping_space("foo ( x", '(', 3), Some(4));
        assert_eq!(index_of_skipping_space("foo \t(", '(', 3), Some(5));
        assert_eq!(index_of_skipping_space("foo x(", '(', 3), None);
        assert_eq!(index_of_skipping_space("foo\n(", '(', 3), None);
        assert_eq!(index_of_skipping_space("foo", '(', 3), None);
        assert_eq!(index_of_skipping_space("foo", '(', 10), None);
    }

    #[test]
    fn append_tail_text_keeps_grayness_of_existing_tail() {
        let item = append_tail_text(LookupElement::create("foo"), " (bar)", true);
        assert_eq!(item.tail_text(), Some(" (bar)"));
        assert!(item.is_tail_text_grayed());

        let item = LookupElement::create("foo").with_tail_text("(x: i32)", false);
        let item = append_tail_text(item, " of Trait", true);
        assert_eq!(item.tail_text(), Some("(x: i32) of Trait"));
        assert!(!item.is_tail_text_grayed());
    }

    #[test]
    fn name_identifier_owners() {
        assert!(is_name_identifier_owner(SyntaxKind::FUNCTION));
        assert!(is_name_identifier_owner(SyntaxKind::PAT_BINDING));
        assert!(!is_name_identifier_owner(SyntaxKind::FILE));
        assert!(!is_name_identifier_owner(SyntaxKind::PATH));
    }

    #[test]
    fn tuple_and_block_enum_variants() {
        let variant = |name: &'static str| {
            move |db: &RoverDb, file_id: FileId| {
                let node = db
                    .rust_syntax(file_id)
                    .unwrap()
                    .descendants()
                    .filter_map(RsEnumVariant::cast)
                    .find(|it| it.syntax().text().to_string().starts_with(name))
                    .unwrap();
                AnyRsElement::from_psi_node(PsiNode::new(node).upcast()).unwrap()
            }
        };
        let text = "enum E { A(i32), B { x: i32 }, C }\nfn main() { E::/*caret*/ }";
        assert_eq!(
            complete(text, variant("A"), "A", NORMAL_SELECT_CHAR),
            "enum E { A(i32), B { x: i32 }, C }\nfn main() { E::A(/*caret*/) }",
        );
        assert_eq!(
            complete(text, variant("B"), "B", NORMAL_SELECT_CHAR),
            "enum E { A(i32), B { x: i32 }, C }\nfn main() { E::B {/*caret*/} }",
        );
        assert_eq!(
            complete(text, variant("C"), "C", NORMAL_SELECT_CHAR),
            "enum E { A(i32), B { x: i32 }, C }\nfn main() { E::C/*caret*/ }",
        );
    }

    #[test]
    fn nothing_is_inserted_in_doc_links() {
        assert_eq!(
            complete(
                "/// [fo/*caret*/]\nfn foo() {}",
                first::<RsFunction>,
                "foo",
                NORMAL_SELECT_CHAR,
            ),
            "/// [foo/*caret*/]\nfn foo() {}",
        );
    }
}
