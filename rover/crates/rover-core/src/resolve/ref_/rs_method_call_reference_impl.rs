//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/ref/RsMethodCallReferenceImpl.kt

use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsFieldLookup, RsFunction, RsMethodCall};
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;
use smol_str::SmolStr;

use crate::psi::element::{AnyRsElement, PsiNode};
use crate::psi::ext::{RsFunctionExt, RsReferenceElementBase};
use crate::resolve::name_resolution::{
    process_field_expr_resolve_variants, process_method_call_expr_resolve_variants,
};
use crate::resolve::processors::collect_resolve_variants_as_scope_entries;
use crate::resolve::ref_::rs_reference::RsReference;
use crate::resolve::ref_::rs_reference_base::RsReferenceBase;
use crate::resolve::scope_entry::{Namespaces, ScopeEntry};
use crate::resolve::{AssocItemScopeEntryBase, ImplLookup, TraitImplSource};
use crate::types::extensions::ExtensionsPsiElementExt;
use crate::types::infer::{AutoderefStep, Obligation};
use crate::types::ty::Ty;

/// A reference of a method call `a.foo()`, resolved by type inference.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsMethodCallReferenceImpl {
    base: RsReferenceBase<RsMethodCall>,
}

impl RsMethodCallReferenceImpl {
    pub fn new(element: PsiNode<RsMethodCall>) -> RsMethodCallReferenceImpl {
        RsMethodCallReferenceImpl {
            base: RsReferenceBase::new(element),
        }
    }

    pub fn element(&self) -> &PsiNode<RsMethodCall> {
        &self.base.element
    }
}

impl RsReference for RsMethodCallReferenceImpl {
    fn element(&self) -> AnyRsElement {
        self.base.element.clone().into()
    }

    fn multi_resolve(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        self.base
            .element
            .inference(db)
            .map(|inference| {
                inference
                    .get_resolved_method(&self.base.element)
                    .into_iter()
                    .map(|variant| variant.element.into())
                    .collect()
            })
            .unwrap_or_default()
    }

    fn range_in_element(&self, db: &RoverDb) -> TextRange {
        self.base.range_in_element(db)
    }

    /// Method calls only reference methods.
    fn is_reference_to(&self, db: &RoverDb, element: &AnyRsElement) -> bool {
        matches!(element, AnyRsElement::Function(function) if function.is_method(db))
            && self.base.is_reference_to(db, self, element)
    }

    fn handle_element_rename(&self, db: &RoverDb, editor: &mut SyntaxEditor, new_name: &str) {
        self.base.handle_element_rename(db, editor, new_name)
    }
}

/// A reference of a field lookup `a.foo`, resolved by type inference.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsFieldLookupReferenceImpl {
    base: RsReferenceBase<RsFieldLookup>,
}

impl RsFieldLookupReferenceImpl {
    pub fn new(element: PsiNode<RsFieldLookup>) -> RsFieldLookupReferenceImpl {
        RsFieldLookupReferenceImpl {
            base: RsReferenceBase::new(element),
        }
    }

    pub fn element(&self) -> &PsiNode<RsFieldLookup> {
        &self.base.element
    }
}

impl RsReference for RsFieldLookupReferenceImpl {
    fn element(&self) -> AnyRsElement {
        self.base.element.clone().into()
    }

    fn multi_resolve(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        self.base
            .element
            .inference(db)
            .map(|inference| inference.get_resolved_field(&self.base.element))
            .unwrap_or_default()
    }

    fn range_in_element(&self, db: &RoverDb) -> TextRange {
        self.base.range_in_element(db)
    }

    fn is_reference_to(&self, db: &RoverDb, element: &AnyRsElement) -> bool {
        matches!(
            element,
            AnyRsElement::NamedFieldDecl(_) | AnyRsElement::TupleFieldDecl(_)
        ) && self.base.is_reference_to(db, self, element)
    }

    /// Renames the identifier of the lookup; tuple field indices are kept.
    fn handle_element_rename(&self, db: &RoverDb, editor: &mut SyntaxEditor, new_name: &str) {
        if let Some(identifier) = self.base.element.syntax_node(db).identifier() {
            RsReferenceBase::do_rename(db, editor, &SyntaxElement::from(identifier), new_name);
        }
    }
}

pub fn resolve_method_call_reference_with_receiver_type(
    db: &RoverDb,
    lookup: &ImplLookup,
    receiver_type: &Ty,
    method_call: &PsiNode<RsMethodCall>,
) -> Vec<MethodResolveVariant> {
    let context = AnyRsElement::from(method_call.clone());
    collect_resolve_variants_as_scope_entries(
        db,
        method_call.reference_name(db).as_deref(),
        |processor| {
            process_method_call_expr_resolve_variants(
                db,
                lookup,
                receiver_type,
                &context,
                processor,
            )
        },
    )
}

pub fn resolve_field_lookup_reference_with_receiver_type(
    db: &RoverDb,
    lookup: &ImplLookup,
    receiver_type: &Ty,
    expr: &PsiNode<RsFieldLookup>,
) -> Vec<FieldResolveVariant> {
    collect_resolve_variants_as_scope_entries(db, expr.reference_name(db).as_deref(), |processor| {
        process_field_expr_resolve_variants(db, lookup, receiver_type, processor)
    })
}

/// A resolve variant of a dot expression (a method call or a field lookup). The namespace of
/// such entries does not matter, so it is always [`Namespaces::VALUES`].
pub trait DotExprResolveVariant: ScopeEntry {
    /// The receiver type after possible derefs performed.
    fn self_ty(&self) -> &Ty;

    /// The number of `*` dereferences that should be performed on the receiver to match
    /// [`DotExprResolveVariant::self_ty`].
    fn deref_count(&self) -> usize;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldResolveVariant {
    pub name: SmolStr,
    pub element: AnyRsElement,
    pub self_ty: Ty,
    pub deref_steps: Vec<AutoderefStep>,
    pub obligations: Vec<Obligation>,
}

impl ScopeEntry for FieldResolveVariant {
    fn name(&self) -> &str {
        &self.name
    }

    fn element(&self) -> AnyRsElement {
        self.element.clone()
    }

    fn namespaces(&self) -> Namespaces {
        Namespaces::VALUES
    }

    fn do_copy_with_ns(&self, _namespaces: Namespaces) -> FieldResolveVariant {
        self.clone()
    }
}

impl DotExprResolveVariant for FieldResolveVariant {
    fn self_ty(&self) -> &Ty {
        &self.self_ty
    }

    fn deref_count(&self) -> usize {
        self.deref_steps.len()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MethodResolveVariant {
    pub name: SmolStr,
    pub element: PsiNode<RsFunction>,
    pub self_ty: Ty,
    pub deref_count: usize,
    /// If the method is defined in an impl, this is the impl. If the method is inherited from a
    /// trait definition, this is the impl of the actual trait for the receiver type. Otherwise
    /// it's just the trait the method is defined in.
    pub source: TraitImplSource,
}

impl ScopeEntry for MethodResolveVariant {
    fn name(&self) -> &str {
        &self.name
    }

    fn element(&self) -> AnyRsElement {
        self.element.clone().into()
    }

    fn namespaces(&self) -> Namespaces {
        Namespaces::VALUES
    }

    fn do_copy_with_ns(&self, _namespaces: Namespaces) -> MethodResolveVariant {
        self.clone()
    }
}

impl DotExprResolveVariant for MethodResolveVariant {
    fn self_ty(&self) -> &Ty {
        &self.self_ty
    }

    fn deref_count(&self) -> usize {
        self.deref_count
    }
}

impl AssocItemScopeEntryBase for MethodResolveVariant {
    fn self_ty(&self) -> &Ty {
        &self.self_ty
    }

    fn source(&self) -> &TraitImplSource {
        &self.source
    }
}

/// Any [`DotExprResolveVariant`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnyDotExprResolveVariant {
    Field(FieldResolveVariant),
    Method(MethodResolveVariant),
}

impl ScopeEntry for AnyDotExprResolveVariant {
    fn name(&self) -> &str {
        match self {
            AnyDotExprResolveVariant::Field(variant) => variant.name(),
            AnyDotExprResolveVariant::Method(variant) => variant.name(),
        }
    }

    fn element(&self) -> AnyRsElement {
        match self {
            AnyDotExprResolveVariant::Field(variant) => variant.element(),
            AnyDotExprResolveVariant::Method(variant) => ScopeEntry::element(variant),
        }
    }

    fn namespaces(&self) -> Namespaces {
        Namespaces::VALUES
    }

    fn do_copy_with_ns(&self, _namespaces: Namespaces) -> AnyDotExprResolveVariant {
        self.clone()
    }
}

impl DotExprResolveVariant for AnyDotExprResolveVariant {
    fn self_ty(&self) -> &Ty {
        match self {
            AnyDotExprResolveVariant::Field(variant) => &variant.self_ty,
            AnyDotExprResolveVariant::Method(variant) => &variant.self_ty,
        }
    }

    fn deref_count(&self) -> usize {
        match self {
            AnyDotExprResolveVariant::Field(variant) => variant.deref_count(),
            AnyDotExprResolveVariant::Method(variant) => variant.deref_count,
        }
    }
}

impl From<FieldResolveVariant> for AnyDotExprResolveVariant {
    fn from(variant: FieldResolveVariant) -> AnyDotExprResolveVariant {
        AnyDotExprResolveVariant::Field(variant)
    }
}

impl From<MethodResolveVariant> for AnyDotExprResolveVariant {
    fn from(variant: MethodResolveVariant) -> AnyDotExprResolveVariant {
        AnyDotExprResolveVariant::Method(variant)
    }
}
