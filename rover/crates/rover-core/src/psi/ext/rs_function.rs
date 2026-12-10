//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsFunction.kt

use std::sync::Arc;

use parking_lot::Mutex;
use rover_base::icons::{RsIcon, RsIcons};
use rover_base::mod_tracker::AtomicModificationCounter;
use rover_base::user_data::Key;
use rover_db::{GlobalSearchScope, RoverDb};
use rover_syntax::ast_traits::{AstNode, support};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsBlock, RsCallExpr, RsExternAbi, RsForeignModItem, RsFunction, RsMetaItem, RsMethodCall,
    RsPath, RsSelfParameter, RsValueParameter,
};
use rover_syntax::literal::{MacroBraces, unescape_identifier};
use rover_syntax::ptr::NodeKey;
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::token_set::TokenSet;
use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use crate::lang_core::compiler_feature::{CompilerFeature, FeatureAvailability};
use crate::psi::custom_attributes::CustomAttributes;
use crate::psi::element::{
    AnyRsElement, AnyRsItemElement, FromPsiNode, PsiElement, PsiNode, RsFileNode, RsNode,
};
use crate::psi::ext::{
    PsiElementExt, PsiElementPsiNodeExt, QueryAttributes, RsAbstractable, RsAbstractableExt,
    RsAbstractableOwner, RsDocAndAttributeOwner, RsDocAndAttributeOwnerExt, RsElementExt,
    RsElementPsiElementExt, RsForeignModItemExt, RsLitExprExt,
    RsMacroDefinitionBaseRsDocAndAttributeOwnerExt, RsMetaItemRsMetaItemPsiOrStubExt, RsMod,
    RsModificationTrackerOwner, RsNamedElement, RsUnsafetyOwner, RsVisibilityRsVisibilityOwnerExt,
    StubbedAttributeProperty,
};
use crate::psi::rs_proc_macro_psi_util::RsProcMacroPsiUtil;
use crate::stubs::common::{RsMetaItemPsiOrStub, RsPathPsiOrStub};
use crate::stubs::stub_implementations::{RsFunctionStub, RsStubNode};
use crate::types::extensions::ExtensionsRsTypeReferenceExt;
use crate::types::ty::Ty;

impl RsAbstractable for PsiNode<RsFunction> {
    fn is_abstract(&self, db: &RoverDb) -> bool {
        match self.green_stub(db) {
            Some(stub) => stub.is_abstract(),
            None => self.block(db).is_none(),
        }
    }

    fn icon(&self, db: &RoverDb, flags: u32, allow_name_resolution: bool) -> RsIcon {
        let owner = if allow_name_resolution {
            self.owner(db)
        } else {
            self.owner_by_syntax_only(db)
        };
        let base_icon = match &owner {
            RsAbstractableOwner::Free | RsAbstractableOwner::Foreign => {
                if allow_name_resolution && self.is_test(db) {
                    RsIcons::FUNCTION.add_test_mark()
                } else if allow_name_resolution && self.is_proc_macro_def(db) {
                    RsIcons::PROC_MACRO
                } else {
                    RsIcons::FUNCTION
                }
            }
            RsAbstractableOwner::Trait(_) | RsAbstractableOwner::Impl { .. } => {
                let is_assoc_fn = self.is_assoc_fn(db);
                let is_abstract = self.is_abstract(db);
                let icon = match (is_assoc_fn, is_abstract) {
                    (true, true) => RsIcons::ABSTRACT_ASSOC_FUNCTION,
                    (true, false) => RsIcons::ASSOC_FUNCTION,
                    (false, true) => RsIcons::ABSTRACT_METHOD,
                    (false, false) => RsIcons::METHOD,
                };
                if !owner.is_inherent_impl() {
                    return icon;
                }
                icon
            }
        };
        self.icon_with_visibility(db, flags, base_icon)
    }
}

impl RsUnsafetyOwner for PsiNode<RsFunction> {
    fn unsafe_(&self, db: &RoverDb) -> Option<SyntaxToken> {
        self.syntax_node(db).unsafe_()
    }

    fn is_unsafe(&self, db: &RoverDb) -> bool {
        match self.green_stub(db) {
            Some(stub) => stub.is_unsafe(),
            None => self.unsafe_(db).is_some(),
        }
    }
}

impl RsModificationTrackerOwner for PsiNode<RsFunction> {
    /// A node whose syntax tree is not loaded has not been modified since its file was
    /// parsed, so its counter is at zero.
    fn modification_tracker(&self, db: &RoverDb) -> Arc<AtomicModificationCounter> {
        let Some(syntax) = self.loaded_syntax(db) else {
            return Arc::default();
        };
        let trackers = syntax
            .tree_root()
            .user_data()
            .get_or_insert_with(&MODIFICATION_TRACKERS, Default::default);
        trackers.lock().entry(self.node_key()).or_default().clone()
    }

    /// Increments the local counter if `element` is inside the body and contains no items or
    /// macros.
    fn inc_modification_count(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
        let in_block = self
            .block(db)
            .is_some_and(|block| block.is_ancestor_of(db, element));
        let should_inc = in_block
            && !element.syntax(db).descendants().any(|node| {
                AnyRsItemElement::can_cast(node.kind()) || node.kind() == SyntaxKind::MACRO.raw()
            });
        if should_inc {
            self.modification_tracker(db).increment();
        }
        should_inc
    }
}

type ModificationTrackers = Mutex<FxHashMap<NodeKey, Arc<AtomicModificationCounter>>>;

static MODIFICATION_TRACKERS: Key<ModificationTrackers> =
    Key::new("RsFunction.modificationTracker");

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

    /// The contextual `safe` keyword of a function of an `unsafe extern` block.
    fn safe(&self, db: &RoverDb) -> Option<SyntaxToken>;

    /// Whether the function is declared `safe fn`.
    fn is_safe(&self, db: &RoverDb) -> bool;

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

    /// Whether the function is unsafe or is a function of an `extern` block not declared
    /// `safe fn`.
    fn is_actually_unsafe(&self, db: &RoverDb) -> bool;

    /// `#[rustc_deprecated_safe_2024]`: an unsafe function that was safe before edition 2024,
    /// like `std::env::set_var`.
    fn is_deprecated_safe_2024(&self, db: &RoverDb) -> bool;

    /// Whether calling the function from `call_site` requires an unsafe context: the function is
    /// actually unsafe, unless it is deprecated safe and called from a crate before edition 2024.
    fn is_unsafe_to_call_from<E: PsiElement + ?Sized>(&self, db: &RoverDb, call_site: &E) -> bool;

    /// Whether the function is declared in an `extern "rust-intrinsic"` block or marked `#[rustc_intrinsic]`.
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
        support::child(self.syntax_node(db).syntax()).map(PsiNode::new)
    }

    fn is_assoc_fn(&self, db: &RoverDb) -> bool {
        !self.has_self_parameters(db) && self.owner(db).is_impl_or_trait()
    }

    fn is_method(&self, db: &RoverDb) -> bool {
        self.has_self_parameters(db) && self.owner(db).is_impl_or_trait()
    }

    fn is_test(&self, db: &RoverDb) -> bool {
        is_test_attrs(db, &self.query_attributes(db))
    }

    fn is_main(&self, db: &RoverDb) -> bool {
        let Some(file) = self
            .context(db)
            .and_then(|parent| parent.cast::<RsFileNode>())
        else {
            return false;
        };
        if !file.is_crate_root(db) {
            return false;
        }
        if file.query_attributes(db).has_attribute(db, "no_main") {
            return false;
        }
        let Some(target_kind) = self
            .containing_cargo_target(db)
            .map(|target| target.kind().clone())
        else {
            return false;
        };
        if !(target_kind.is_bin() || target_kind.is_example_bin() || target_kind.is_custom_build())
        {
            return false;
        }
        let has_start_feature =
            CompilerFeature::start().availability(db, &file) == FeatureAvailability::Available;
        (has_start_feature && self.query_attributes(db).has_atom_attribute(db, "start"))
            || self.name(db).as_deref() == Some("main")
    }

    fn is_bench(&self, db: &RoverDb) -> bool {
        self.query_attributes(db).has_atom_attribute(db, "bench")
    }

    fn is_const(&self, db: &RoverDb) -> bool {
        match self.green_stub(db) {
            Some(stub) => stub.is_const(),
            None => self.syntax_node(db).const_().is_some(),
        }
    }

    fn is_actually_extern(&self, db: &RoverDb) -> bool {
        self.is_extern(db)
            || self
                .stub_parent(db)
                .is_some_and(|parent| parent.kind() == SyntaxKind::FOREIGN_MOD_ITEM)
    }

    fn is_extern(&self, db: &RoverDb) -> bool {
        match self.green_stub(db) {
            Some(stub) => stub.is_extern(),
            None => self.syntax_node(db).extern_abi().is_some(),
        }
    }

    fn is_variadic(&self, db: &RoverDb) -> bool {
        match self.green_stub(db) {
            Some(stub) => stub.is_variadic(),
            None => self
                .value_parameter_list(db)
                .is_some_and(|list| list.variadic(db).is_some()),
        }
    }

    fn literal_abi_name(&self, db: &RoverDb) -> Option<SmolStr> {
        if let Some(stub) = self.green_stub(db) {
            return stub.abi_name.clone();
        }
        let lit_expr = self.abi(db)?.syntax_node(db).lit_expr()?;
        PsiNode::new(lit_expr).string_value(db).map(SmolStr::from)
    }

    fn actual_abi_name(&self, db: &RoverDb) -> SmolStr {
        self.literal_abi_name(db).unwrap_or_else(|| {
            SmolStr::new_static(if self.abi(db).is_some() { "C" } else { "Rust" })
        })
    }

    fn value_parameters(&self, db: &RoverDb) -> Vec<PsiNode<RsValueParameter>> {
        self.raw_value_parameters(db)
            .into_iter()
            .filter(|parameter| parameter.exists_after_expansion_self(db))
            .collect()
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
        support::token(&self.syntax(db), SyntaxKind::DEFAULT.raw())
    }

    fn safe(&self, db: &RoverDb) -> Option<SyntaxToken> {
        support::token(&self.syntax(db), SyntaxKind::SAFE.raw())
    }

    fn is_safe(&self, db: &RoverDb) -> bool {
        match self.green_stub(db) {
            Some(stub) => stub.is_safe(),
            None => self.safe(db).is_some(),
        }
    }

    fn is_async(&self, db: &RoverDb) -> bool {
        match self.green_stub(db) {
            Some(stub) => stub.is_async(),
            None => self.async_(db).is_some(),
        }
    }

    fn has_self_parameters(&self, db: &RoverDb) -> bool {
        match self.green_stub(db) {
            Some(stub) => stub.has_self_parameters(),
            None => self.self_parameter(db).is_some(),
        }
    }

    fn title(&self, db: &RoverDb) -> String {
        let name = self.name(db);
        let name = name.as_deref().unwrap_or("null");
        match self.owner(db) {
            RsAbstractableOwner::Free => format!("Function `{name}`"),
            RsAbstractableOwner::Foreign => format!("Foreign function `{name}`"),
            RsAbstractableOwner::Trait(_) | RsAbstractableOwner::Impl { .. } => {
                if self.is_assoc_fn(db) {
                    format!("Associated function `{name}`")
                } else {
                    format!("Method `{name}`")
                }
            }
        }
    }

    fn raw_return_type(&self, db: &RoverDb) -> Ty {
        let Some(ret_type) = self.ret_type(db) else {
            return Ty::unit();
        };
        ret_type
            .type_reference(db)
            .map_or_else(Ty::unknown, |type_reference| type_reference.raw_type(db))
    }

    fn norm_return_type(&self, db: &RoverDb) -> Ty {
        let Some(ret_type) = self.ret_type(db) else {
            return Ty::unit();
        };
        ret_type
            .type_reference(db)
            .map_or_else(Ty::unknown, |type_reference| type_reference.norm_type(db))
    }

    fn abi(&self, db: &RoverDb) -> Option<PsiNode<RsExternAbi>> {
        let syntax = self.syntax_node(db);
        let abi = syntax
            .extern_abi()
            .or_else(|| RsForeignModItem::cast(syntax.syntax().parent()?)?.extern_abi());
        abi.map(PsiNode::new)
    }

    fn declaration(&self, db: &RoverDb) -> String {
        let syntax = self.syntax_node(db);
        let mut declaration = String::new();
        if let Some(const_) = syntax.const_() {
            declaration.push_str(const_.text());
            declaration.push(' ');
        }
        if let Some(identifier) = syntax.identifier() {
            declaration.push_str(identifier.text());
        }
        if let Some(type_parameter_list) = self.type_parameter_list(db) {
            declaration.push_str(&type_parameter_list.text(db));
        }
        if let Some(value_parameter_list) = self.value_parameter_list(db) {
            declaration.push_str(&value_parameter_list.text(db));
        }
        if let Some(ret_type) = self.ret_type(db) {
            declaration.push_str(&ret_type.text(db));
        }
        declaration
    }

    fn is_actually_unsafe(&self, db: &RoverDb) -> bool {
        if self.is_unsafe(db) {
            return true;
        }
        if self.is_safe(db) {
            return false;
        }
        let foreign_mod = self
            .context(db)
            .and_then(|context| context.cast::<RsForeignModItem>());
        if let Some(foreign_mod) = &foreign_mod
            && foreign_mod
                .query_attributes(db)
                .has_attribute(db, "wasm_bindgen")
        {
            return false;
        }
        if self.is_intrinsic(db) {
            return self
                .name(db)
                .is_none_or(|name| !SAFE_INTRINSICS.contains(&name.as_str()));
        }
        foreign_mod.is_some()
    }

    fn is_deprecated_safe_2024(&self, db: &RoverDb) -> bool {
        self.query_attributes(db)
            .has_attribute(db, "rustc_deprecated_safe_2024")
    }

    fn is_unsafe_to_call_from<E: PsiElement + ?Sized>(&self, db: &RoverDb, call_site: &E) -> bool {
        self.is_actually_unsafe(db)
            && (call_site.is_at_least_edition_2024(db) || !self.is_deprecated_safe_2024(db))
    }

    fn is_intrinsic(&self, db: &RoverDb) -> bool {
        self.context(db)
            .and_then(|context| context.cast::<RsForeignModItem>())
            .is_some_and(|foreign_mod| foreign_mod.effective_abi(db) == "rust-intrinsic")
            || self
                .query_attributes(db)
                .has_atom_attribute(db, "rustc_intrinsic")
    }

    fn is_bang_proc_macro_def(&self, db: &RoverDb) -> bool {
        self.query_attributes(db)
            .has_atom_attribute(db, "proc_macro")
    }

    fn is_attribute_proc_macro_def(&self, db: &RoverDb) -> bool {
        self.query_attributes(db)
            .has_atom_attribute(db, "proc_macro_attribute")
    }

    fn is_custom_derive_proc_macro_def(&self, db: &RoverDb) -> bool {
        self.query_attributes(db)
            .is_custom_derive_proc_macro_def(db)
    }

    fn is_proc_macro_def(&self, db: &RoverDb) -> bool {
        IS_PROC_MACRO_DEF_PROP.get_by_psi(db, self)
    }

    fn proc_macro_name(&self, db: &RoverDb) -> Option<SmolStr> {
        if self.is_bang_proc_macro_def(db) || self.is_attribute_proc_macro_def(db) {
            self.name(db)
        } else if self.is_custom_derive_proc_macro_def(db) {
            self.query_attributes(db)
                .get_first_arg_of_singular_attribute(db, "proc_macro_derive")
        } else {
            None
        }
    }

    fn preferred_braces(&self, db: &RoverDb) -> MacroBraces {
        match self.green_stub(db) {
            Some(stub) => stub.preferred_braces(),
            None => self.guess_preferred_braces(db),
        }
    }

    fn find_function_calls(
        &self,
        db: &RoverDb,
        scope: Option<GlobalSearchScope>,
    ) -> Vec<PsiNode<RsCallExpr>> {
        self.search_references(db, scope)
            .iter()
            .filter_map(|reference| function_call_usage(db, &reference.element()))
            .collect()
    }

    fn find_method_calls(
        &self,
        db: &RoverDb,
        scope: Option<GlobalSearchScope>,
    ) -> Vec<PsiNode<RsMethodCall>> {
        self.search_references(db, scope)
            .iter()
            .filter_map(|reference| reference.element().cast())
            .collect()
    }

    fn find_reference_usages(
        &self,
        db: &RoverDb,
        scope: Option<GlobalSearchScope>,
    ) -> Vec<PsiNode<RsPath>> {
        self.search_references(db, scope)
            .iter()
            .filter_map(|reference| reference_usage(db, &reference.element()))
            .collect()
    }

    fn find_usages(&self, db: &RoverDb, scope: Option<GlobalSearchScope>) -> Vec<AnyRsElement> {
        self.search_references(db, scope)
            .iter()
            .filter_map(|reference| {
                let element = reference.element();
                if element.cast::<PsiNode<RsMethodCall>>().is_some() {
                    return Some(element);
                }
                if let Some(call) = function_call_usage(db, &element) {
                    return AnyRsElement::from_psi_node(call.upcast());
                }
                reference_usage(db, &element)
                    .and_then(|path| AnyRsElement::from_psi_node(path.upcast()))
            })
            .collect()
    }

    fn function_name(&self, db: &RoverDb) -> Option<SmolStr> {
        if self.is_proc_macro_def(db) {
            let identifier = self.syntax_node(db).identifier()?;
            Some(unescape_identifier(identifier.text()).into())
        } else {
            self.name(db)
        }
    }

    fn first_keyword(&self, db: &RoverDb) -> SyntaxElement {
        let syntax = self.syntax_node(db);
        let syntax = syntax.syntax();
        syntax
            .children_with_tokens()
            .find(|child| RS_FN_KEYWORDS.contains(child.kind()))
            .or_else(|| {
                let fn_ = syntax
                    .children_with_tokens()
                    .find(|child| child.kind() == SyntaxKind::FN.raw());
                fn_.or_else(|| syntax.first_child_or_token())
            })
            .expect("invariant: a function node is not empty")
    }

    fn async_(&self, db: &RoverDb) -> Option<SyntaxToken> {
        support::token(&self.syntax(db), SyntaxKind::ASYNC.raw())
    }
}

fn function_call_usage(db: &RoverDb, element: &AnyRsElement) -> Option<PsiNode<RsCallExpr>> {
    element.parent(db)?.parent(db)?.cast()
}

fn reference_usage(db: &RoverDb, element: &AnyRsElement) -> Option<PsiNode<RsPath>> {
    let path = element.cast::<PsiNode<RsPath>>()?;
    let is_call_path = path
        .parent(db)
        .and_then(|parent| parent.parent(db))
        .is_some_and(|grandparent| grandparent.kind() == SyntaxKind::CALL_EXPR);
    (!is_call_path).then_some(path)
}

fn can_be_attr_proc_macro(db: &RoverDb, meta_item: &PsiNode<RsMetaItem>) -> bool {
    meta_item.name(db).as_deref() == Some("cfg_attr")
        || RsProcMacroPsiUtil::can_be_proc_macro_attribute_call_without_context_check(
            db,
            meta_item,
            &CustomAttributes::empty(),
        )
}

/// The name identifier of a custom derive: `Foo` in `#[proc_macro_derive(Foo)]`.
///
/// `None` if it cannot be determined without resolve whether the function is a proc macro.
pub(crate) fn derive_proc_macro_name_identifier(
    db: &RoverDb,
    function: &PsiNode<RsFunction>,
) -> Option<SyntaxToken> {
    if function
        .green_stub(db)
        .is_some_and(|stub| !stub.may_be_proc_macro_def())
    {
        return None;
    }
    let mut derive = None;
    for meta_item in function.raw_outer_meta_items(db) {
        if can_be_attr_proc_macro(db, &meta_item) {
            return None;
        }
        if meta_item.name(db).as_deref() == Some("proc_macro_derive") {
            if derive.is_some() {
                return None;
            }
            derive = Some(meta_item);
        }
    }
    let first_arg = derive?
        .meta_item_args(db)?
        .meta_item_list(db)
        .into_iter()
        .next()?;
    first_arg.path(db)?.syntax_node(db).identifier()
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
    attrs
        .meta_items
        .iter()
        .filter_map(|meta_item| meta_item.path(db)?.reference_name(db))
        .any(|name| name.contains("test"))
        || attrs.has_atom_attribute(db, "quickcheck")
}
