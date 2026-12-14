//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsPossibleMacroCall.kt

use rover_base::openapiext::is_unit_test_mode;
use rover_base::stdext::{HashCode, HashCodeWriter, mark_stack};
use rover_base::text::{TextRange, TextSize};
use rover_db::RoverDb;
use rover_db::cache::{CacheKey, CacheNs, Deps};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsMacroCall, RsMetaItem, RsOuterAttr, RsPath};
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::token_type::{RS_COMMENTS, RS_DOC_COMMENTS, RS_REGULAR_COMMENTS};

use crate::crate_::CrateRef;
use crate::macros::decl::MACRO_DOLLAR_CRATE_IDENTIFIER;
use crate::macros::errors::{GetMacroExpansionError, ResolveMacroWithoutPsiError};
use crate::macros::macro_expansion_manager::{MacroExpansionMode, macro_expansion_manager};
use crate::macros::range_map::{MappedText, MutableMappedText};
use crate::macros::rs_expanded_element::RsExpandedElement;
use crate::macros::{MacroCallBody, MacroExpansion, RsMacroData, RsMacroDataWithHash};
use crate::psi::builtin_attributes::RS_BUILTIN_ATTRIBUTES;
use crate::psi::completion_utils::original_element;
use crate::psi::element::{AnyRsMod, FromPsiNode, PsiElement, PsiNode, RsElement, RsNode, StubRef};
use crate::psi::ext::{
    AnyRsAttrProcMacroOwner, AnyRsDocAndAttributeOwner, RsAttrProcMacroOwner,
    RsDocAndAttributeOwner, RsDocAndAttributeOwnerCfgEvaluatorExt, RsDocAndAttributeOwnerExt,
    RsElementExt, RsMacroCallExt, RsMetaItemExt, RsMetaItemRsMetaItemPsiOrStubExt, RsPathExt,
    RsReferenceElementBase,
};
use crate::psi::proc_macro_attribute::ProcMacroAttribute;
use crate::psi::rs_proc_macro_kind::RsProcMacroKind;
use crate::psi::rs_proc_macro_psi_util::RsProcMacroPsiUtil;
use crate::psi::rs_psi_factory::RsPsiFactory;
use crate::resolve::name_resolution::NameResolutionRsPathExt;
use crate::resolve2::def_collector::MacroDefInfo;
use crate::resolve2::facade_resolve::{FacadeResolveRsMacroCallExt, FacadeResolveRsMetaItemExt};
use crate::stubs::common::{RsAttrProcMacroOwnerPsiOrStub, RsAttributeOwnerPsiOrStub};
use crate::stubs::stub_implementations::RsStubPayload;
use crate::stubs::stub_interfaces::{RsAttrProcMacroOwnerStub, RsAttributeOwnerStub};
use crate::utils::evaluation::{CfgEvaluator, ThreeValuedLogic};

/// An element that can be a declarative or (function-like, derive or attribute) procedural
/// macro call: a macro call or a meta item. It is a real macro call if
/// [`RsPossibleMacroCallExt::is_macro_call`] is `true`.
pub trait RsPossibleMacroCall: RsElement {
    fn path(&self, db: &RoverDb) -> Option<PsiNode<RsPath>>;
}

any_rs_enum! {
    $ dispatch_possible_macro_call;
    /// An IntelliJ-Rust `RsPossibleMacroCall`.
    AnyRsPossibleMacroCall {
        MacroCall(RsMacroCall) = MACRO_CALL,
        MetaItem(RsMetaItem) = META_ITEM,
    }
}

impl RsPossibleMacroCall for PsiNode<RsMacroCall> {
    fn path(&self, db: &RoverDb) -> Option<PsiNode<RsPath>> {
        PsiNode::<RsMacroCall>::path(self, db)
    }
}

impl RsPossibleMacroCall for PsiNode<RsMetaItem> {
    fn path(&self, db: &RoverDb) -> Option<PsiNode<RsPath>> {
        PsiNode::<RsMetaItem>::path(self, db)
    }
}

impl RsPossibleMacroCall for AnyRsPossibleMacroCall {
    fn path(&self, db: &RoverDb) -> Option<PsiNode<RsPath>> {
        dispatch_possible_macro_call!(self, |it| RsPossibleMacroCall::path(it, db))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RsPossibleMacroCallKind {
    MacroCall(PsiNode<RsMacroCall>),
    MetaItem(PsiNode<RsMetaItem>),
}

pub trait RsPossibleMacroCallExt: RsPossibleMacroCall {
    /// The kind of the call, IntelliJ-Rust's `RsPossibleMacroCall.kind`.
    fn possible_macro_call_kind(&self) -> RsPossibleMacroCallKind {
        match AnyRsPossibleMacroCall::from_psi_node(self.psi())
            .expect("invariant: a possible macro call is a macro call or a meta item")
        {
            AnyRsPossibleMacroCall::MacroCall(call) => RsPossibleMacroCallKind::MacroCall(call),
            AnyRsPossibleMacroCall::MetaItem(meta) => RsPossibleMacroCallKind::MetaItem(meta),
        }
    }

    /// Whether the element is a macro call. Can trigger name resolution; see
    /// [`RsPossibleMacroCallExt::can_be_macro_call`] for a syntax-based check.
    fn is_macro_call(&self, db: &RoverDb) -> bool;

    /// A syntax-based check: `false` if the element cannot be a macro call.
    fn can_be_macro_call(&self, db: &RoverDb) -> bool;

    fn resolve_to_macro_without_psi(
        &self,
        db: &RoverDb,
    ) -> Option<RsMacroDataWithHash<RsMacroData>> {
        self.resolve_to_macro_without_psi_with_err(db, false).ok()
    }

    fn resolve_to_macro_without_psi_with_err(
        &self,
        db: &RoverDb,
        error_if_identity: bool,
    ) -> Result<RsMacroDataWithHash<RsMacroData>, ResolveMacroWithoutPsiError>;

    fn expansion(&self, db: &RoverDb) -> Option<MacroExpansion> {
        self.expansion_result(db).ok()
    }

    /// The expansion of the call, cached until any PSI change.
    fn expansion_result(&self, db: &RoverDb) -> Result<MacroExpansion, GetMacroExpansionError>;

    /// The context of the elements expanded from the call: the context of a macro call, the
    /// context of the owner of a meta item.
    fn context_to_set_for_expansion(&self, db: &RoverDb) -> Option<PsiNode<RsNode>>;

    /// The text of the expansion with nested macro calls expanded down to `depth_limit` levels,
    /// `$crate` replaced by crate names if `replace_dollar_crate`, using `expander` to expand
    /// this call.
    fn expand_macros_recursively(
        &self,
        db: &RoverDb,
        depth_limit: u32,
        replace_dollar_crate: bool,
        expander: &dyn Fn(&RoverDb, &AnyRsPossibleMacroCall) -> Option<MacroExpansion>,
    ) -> String;
}

impl<T: RsPossibleMacroCall + ?Sized> RsPossibleMacroCallExt for T {
    fn is_macro_call(&self, db: &RoverDb) -> bool {
        match self.possible_macro_call_kind() {
            RsPossibleMacroCallKind::MacroCall(_) => true,
            RsPossibleMacroCallKind::MetaItem(meta) => is_meta_item_macro_call(db, &meta),
        }
    }

    fn can_be_macro_call(&self, db: &RoverDb) -> bool {
        match self.possible_macro_call_kind() {
            RsPossibleMacroCallKind::MacroCall(_) => true,
            RsPossibleMacroCallKind::MetaItem(meta) => {
                RsProcMacroPsiUtil::can_be_proc_macro_call(db, &meta)
            }
        }
    }

    fn resolve_to_macro_without_psi_with_err(
        &self,
        db: &RoverDb,
        error_if_identity: bool,
    ) -> Result<RsMacroDataWithHash<RsMacroData>, ResolveMacroWithoutPsiError> {
        match self.possible_macro_call_kind() {
            RsPossibleMacroCallKind::MacroCall(call) => {
                FacadeResolveRsMacroCallExt::resolve_to_macro_without_psi(&call, db)
            }
            RsPossibleMacroCallKind::MetaItem(meta) => {
                let def = meta
                    .resolve_to_proc_macro_without_psi(db, true)
                    .ok_or(ResolveMacroWithoutPsiError::Unresolved)?;
                let call_kind = RsProcMacroKind::from_macro_call(db, &meta)
                    .ok_or(ResolveMacroWithoutPsiError::Unresolved)?;
                let def_kind = def.proc_macro_kind;
                if def_kind != call_kind {
                    return Err(ResolveMacroWithoutPsiError::UnmatchedProcMacroKind {
                        call_kind,
                        def_kind,
                    });
                }
                RsMacroDataWithHash::from_def_info(&MacroDefInfo::Proc(def), error_if_identity)
            }
        }
    }

    fn expansion_result(&self, db: &RoverDb) -> Result<MacroExpansion, GetMacroExpansionError> {
        let call = as_any_possible_macro_call(self);
        let key = CacheKey::new(RS_MACRO_CALL_EXPANSION_RESULT, call.node_key());
        if let Some(result) = db.caches().get(db.revisions(), &key) {
            return result;
        }
        let stack = mark_stack();
        // Use the original element only if the macro bodies are equal. They differ if
        // completion is invoked inside the macro body.
        let original_or_self = original_element(db, &call)
            .filter(|original| original.macro_body(db) == call.macro_body(db))
            .unwrap_or_else(|| call.clone());
        let result = macro_expansion_manager(db).get_expansion_for(db, &original_or_self);
        check_expansion_result(db, &original_or_self, &result.value);
        match result.deps {
            Some(deps) if stack.may_cache_now() => db.cached(key, deps, || result.value),
            _ => result.value,
        }
    }

    fn context_to_set_for_expansion(&self, db: &RoverDb) -> Option<PsiNode<RsNode>> {
        match self.possible_macro_call_kind() {
            RsPossibleMacroCallKind::MacroCall(call) => call.context(db),
            RsPossibleMacroCallKind::MetaItem(meta) => meta.owner(db)?.context(db),
        }
    }

    fn expand_macros_recursively(
        &self,
        db: &RoverDb,
        depth_limit: u32,
        replace_dollar_crate: bool,
        expander: &dyn Fn(&RoverDb, &AnyRsPossibleMacroCall) -> Option<MacroExpansion>,
    ) -> String {
        let call = as_any_possible_macro_call(self);
        if depth_limit == 0 {
            return text_if_not_expanded(db, &call);
        }
        match expander(db, &call) {
            Some(expansion) => expansion
                .elements()
                .iter()
                .map(|element| {
                    to_expanded_text(db, &element.psi(), depth_limit, replace_dollar_crate)
                })
                .collect::<Vec<_>>()
                .join(" "),
            None => text_if_not_expanded(db, &call),
        }
    }
}

const RS_MACRO_CALL_EXPANSION_RESULT: CacheNs =
    CacheNs::new("org.rust.lang.core.psi.ext.RS_MACRO_CALL_EXPANSION_RESULT");

const PREPARED_PROC_MACRO_CALL_BODY: CacheNs =
    CacheNs::new("org.rust.lang.core.psi.ext.PREPARED_PROC_MACRO_CALL_BODY");

fn as_any_possible_macro_call(
    call: &(impl RsPossibleMacroCall + ?Sized),
) -> AnyRsPossibleMacroCall {
    AnyRsPossibleMacroCall::from_psi_node(call.psi())
        .expect("invariant: a possible macro call is a macro call or a meta item")
}

fn default_expander(db: &RoverDb, call: &AnyRsPossibleMacroCall) -> Option<MacroExpansion> {
    call.expansion(db)
}

fn is_meta_item_macro_call(db: &RoverDb, meta: &PsiNode<RsMetaItem>) -> bool {
    let Some(owner) = meta
        .owner(db)
        .and_then(|owner| owner.cast::<AnyRsAttrProcMacroOwner>())
    else {
        return false;
    };
    let stub = owner.attribute_stub(db);
    let stub = attribute_owner_stub(stub.as_ref());
    match ProcMacroAttribute::get_proc_macro_attribute(db, &owner, stub, None, false, true) {
        Some(ProcMacroAttribute::Attr { attr, .. }) => attr == *meta,
        Some(ProcMacroAttribute::Derive { .. }) => {
            RsProcMacroPsiUtil::can_be_custom_derive(db, meta)
        }
        None => {
            let attrs = ProcMacroAttribute::get_proc_macro_attribute_without_resolve(
                db,
                &PsiAttrProcMacroOwner(&owner),
                stub,
                None,
                false,
                None,
                true,
            );
            for attr in attrs {
                match attr {
                    ProcMacroAttribute::Attr { attr, .. } => {
                        if attr == *meta {
                            return true;
                        }
                    }
                    ProcMacroAttribute::Derive { .. } => {
                        return RsProcMacroPsiUtil::can_be_custom_derive(db, meta);
                    }
                }
            }
            false
        }
    }
}

/// An attribute procedural macro owner viewed as an [`RsAttrProcMacroOwnerPsiOrStub`].
struct PsiAttrProcMacroOwner<'a>(&'a AnyRsAttrProcMacroOwner);

impl RsAttributeOwnerPsiOrStub<PsiNode<RsMetaItem>> for PsiAttrProcMacroOwner<'_> {
    fn raw_meta_items(&self, db: &RoverDb) -> impl Iterator<Item = PsiNode<RsMetaItem>> {
        RsDocAndAttributeOwner::raw_meta_items(self.0, db).into_iter()
    }

    fn raw_outer_meta_items(&self, db: &RoverDb) -> impl Iterator<Item = PsiNode<RsMetaItem>> {
        RsDocAndAttributeOwner::raw_outer_meta_items(self.0, db).into_iter()
    }

    fn containing_crate(&self, db: &RoverDb) -> CrateRef {
        RsElementExt::containing_crate(self.0, db)
    }
}

impl RsAttrProcMacroOwnerPsiOrStub<PsiNode<RsMetaItem>> for PsiAttrProcMacroOwner<'_> {}

fn attribute_owner_stub(stub: Option<&StubRef>) -> Option<&dyn RsAttributeOwnerStub> {
    stub?.payload::<RsStubPayload>()?.as_attribute_owner()
}

/// Applies `f` to the green stub of `element` if it is an attribute procedural macro owner
/// stub.
fn with_attr_proc_macro_owner_stub<R>(
    db: &RoverDb,
    element: &PsiNode<RsNode>,
    f: impl FnOnce(&dyn RsAttrProcMacroOwnerStub) -> R,
) -> Option<R> {
    let stub = element.stub(db)?;
    let stub = stub
        .payload::<RsStubPayload>()?
        .as_attr_proc_macro_owner()?;
    Some(f(stub))
}

fn check_expansion_result(
    db: &RoverDb,
    call: &AnyRsPossibleMacroCall,
    result: &Result<MacroExpansion, GetMacroExpansionError>,
) {
    if !is_unit_test_mode() {
        return;
    }
    let Ok(expansion) = result else {
        return;
    };
    if !matches!(
        macro_expansion_manager(db).macro_expansion_mode(db),
        MacroExpansionMode::New { .. }
    ) {
        return;
    }
    let Some(expanded_element) = expansion.elements().into_iter().next() else {
        return;
    };

    let expanded_from = expanded_element.expanded_or_included_from(db);
    if expanded_from.as_ref() != Some(call)
        && let AnyRsPossibleMacroCall::MacroCall(macro_call) = call
        && macro_call.macro_name(db) == "include"
    {
        // A file included into several modules is resolved in the context of one of them
        return;
    }
    debug_assert!(
        expanded_from.as_ref() == Some(call),
        "macro.expansion.expandedFrom != macro; macro: `{call:?}`, expandedFrom: `{expanded_from:?}`"
    );

    let expanded_element_context = expanded_element.context(db);
    let macro_call_context = call.context_to_set_for_expansion(db);
    debug_assert!(
        expanded_element_context == macro_call_context,
        "macro.expansion.context != macro.context; macro: `{call:?}`, expandedElementContext: `{expanded_element_context:?}`"
    );
}

fn to_expanded_text(
    db: &RoverDb,
    element: &PsiNode<RsNode>,
    depth_limit: u32,
    replace_dollar_crate: bool,
) -> String {
    if let Some(call) = element.cast::<RsMacroCall>() {
        return call.expand_macros_recursively(
            db,
            depth_limit - 1,
            replace_dollar_crate,
            &default_expander,
        );
    }
    let kind = element.raw_kind();
    if RS_DOC_COMMENTS.contains(kind) || kind == SyntaxKind::ERROR.raw() {
        return element.text(db);
    }
    if replace_dollar_crate
        && let Some(path) = element.cast::<RsPath>()
        && is_dollar_crate_path(db, &path)
    {
        // The name can be incorrect because of crate renames and the fact that `$crate` can
        // come from a transitive dependency.
        let name = path
            .resolve_dollar_crate_identifier(db)
            .map(|crate_| crate_.norm_name())
            .or_else(|| RsReferenceElementBase::reference_name(&path, db).map(String::from))
            .unwrap_or_default();
        return format!("::{name}");
    }
    let attr_macro = AnyRsAttrProcMacroOwner::from_psi_node(element.clone())
        .and_then(|owner| owner.proc_macro_attribute(db))
        .and_then(|attr| attr.attr().cloned());
    if let Some(attr_macro) = attr_macro {
        return attr_macro.expand_macros_recursively(
            db,
            depth_limit - 1,
            replace_dollar_crate,
            &default_expander,
        );
    }
    element
        .syntax(db)
        .children_with_tokens()
        .map(|child| match child {
            SyntaxElement::Node(node) => to_expanded_text(
                db,
                &PsiNode::new(RsNode::from(node)),
                depth_limit,
                replace_dollar_crate,
            ),
            SyntaxElement::Token(token) => token.text().to_owned(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn is_dollar_crate_path(db: &RoverDb, path: &PsiNode<RsPath>) -> bool {
    RsReferenceElementBase::reference_name(path, db).as_deref()
        == Some(MACRO_DOLLAR_CRATE_IDENTIFIER)
        && RsPathExt::qualifier(path, db).is_none()
        && path.type_qual(db).is_none()
        && !RsPathExt::has_colon_colon(path, db)
}

fn text_if_not_expanded(db: &RoverDb, call: &AnyRsPossibleMacroCall) -> String {
    match call {
        AnyRsPossibleMacroCall::MacroCall(call) => call.text(db),
        AnyRsPossibleMacroCall::MetaItem(meta) => meta
            .owner(db)
            .map(|owner| owner.text(db))
            .unwrap_or_default(),
    }
}

/// The properties of possible macro calls that macro calls have with different types: see
/// `RsMacroCallExt` for macro calls.
pub trait RsPossibleMacroCallBodyExt {
    fn is_top_level_expansion(&self, db: &RoverDb) -> bool;

    /// The body passed to the macro.
    fn macro_body(&self, db: &RoverDb) -> Option<MacroCallBody>;

    fn body_text_range(&self, db: &RoverDb) -> Option<TextRange>;

    fn body_hash(&self, db: &RoverDb) -> Option<HashCode>;
}

impl RsPossibleMacroCallBodyExt for AnyRsPossibleMacroCall {
    fn is_top_level_expansion(&self, db: &RoverDb) -> bool {
        match self {
            AnyRsPossibleMacroCall::MacroCall(call) => {
                RsMacroCallExt::is_top_level_expansion(call, db)
            }
            AnyRsPossibleMacroCall::MetaItem(meta) => {
                RsPossibleMacroCallBodyExt::is_top_level_expansion(meta, db)
            }
        }
    }

    fn macro_body(&self, db: &RoverDb) -> Option<MacroCallBody> {
        match self {
            AnyRsPossibleMacroCall::MacroCall(call) => RsMacroCallExt::macro_body(call, db)
                .map(|text| MacroCallBody::FunctionLike { text }),
            AnyRsPossibleMacroCall::MetaItem(meta) => {
                RsPossibleMacroCallBodyExt::macro_body(meta, db)
            }
        }
    }

    fn body_text_range(&self, db: &RoverDb) -> Option<TextRange> {
        match self {
            AnyRsPossibleMacroCall::MacroCall(call) => RsMacroCallExt::body_text_range(call, db),
            AnyRsPossibleMacroCall::MetaItem(meta) => {
                RsPossibleMacroCallBodyExt::body_text_range(meta, db)
            }
        }
    }

    fn body_hash(&self, db: &RoverDb) -> Option<HashCode> {
        match self {
            AnyRsPossibleMacroCall::MacroCall(call) => RsMacroCallExt::body_hash(call, db),
            AnyRsPossibleMacroCall::MetaItem(meta) => {
                RsPossibleMacroCallBodyExt::body_hash(meta, db)
            }
        }
    }
}

impl RsPossibleMacroCallBodyExt for PsiNode<RsMetaItem> {
    fn is_top_level_expansion(&self, db: &RoverDb) -> bool {
        RsProcMacroPsiUtil::can_be_proc_macro_call(db, self)
            && self
                .owner(db)
                .and_then(|owner| owner.parent(db))
                .is_some_and(|parent| AnyRsMod::can_cast(parent.raw_kind()))
    }

    fn macro_body(&self, db: &RoverDb) -> Option<MacroCallBody> {
        let owner = self.owner(db)?.cast::<AnyRsAttrProcMacroOwner>()?;
        match prepared_proc_macro_call_body(db, &owner)? {
            PreparedProcMacroCallBody::Attribute { body, attr } => {
                (attr.attr() == Some(self)).then_some(body)
            }
            PreparedProcMacroCallBody::Derive(body) => (matches!(
                owner,
                AnyRsAttrProcMacroOwner::StructItem(_) | AnyRsAttrProcMacroOwner::EnumItem(_)
            )
                && RsProcMacroPsiUtil::can_be_custom_derive(db, self))
            .then_some(body),
        }
    }

    fn body_text_range(&self, db: &RoverDb) -> Option<TextRange> {
        let owner = self.owner(db)?;
        with_attr_proc_macro_owner_stub(db, &owner.psi(), |stub| stub.body_text_range())
            .unwrap_or_else(|| Some(owner.text_range()))
    }

    fn body_hash(&self, db: &RoverDb) -> Option<HashCode> {
        let owner = self.owner(db)?.cast::<AnyRsAttrProcMacroOwner>()?;
        let prepared_body_hash = || {
            prepared_proc_macro_call_body(db, &owner).map(|prepared| prepared.body().body_hash())
        };
        if let Some(stubbed_text_hash) =
            with_attr_proc_macro_owner_stub(db, &owner.psi(), |stub| stub.stubbed_text_hash())
        {
            // The hash is absent if there are `cfg_attr` attributes.
            return stubbed_text_hash.or_else(prepared_body_hash);
        }
        if owner.raw_attributes(db).has_attribute(db, "cfg_attr") {
            // The macro body, hence the hash, depends on the cfg configuration.
            prepared_body_hash()
        } else {
            owner.stubbed_text(db).map(|text| HashCode::compute(&text))
        }
    }
}

pub trait RsPossibleMacroCallPsiElementExt: PsiElement {
    /// The nearest context that is a real macro call.
    fn context_macro_call(&self, db: &RoverDb) -> Option<AnyRsPossibleMacroCall>;
}

impl<T: PsiElement + ?Sized> RsPossibleMacroCallPsiElementExt for T {
    fn context_macro_call(&self, db: &RoverDb) -> Option<AnyRsPossibleMacroCall> {
        self.psi()
            .contexts(db)
            .filter_map(AnyRsPossibleMacroCall::from_psi_node)
            .find(|call| call.is_macro_call(db))
    }
}

pub trait RsPossibleMacroCallRsAttrProcMacroOwnerExt: RsAttrProcMacroOwner {
    /// The text of the item including its attributes, from the stub when available.
    fn stubbed_text(&self, db: &RoverDb) -> Option<String>;

    /// The offset of the end of the attributes relative to the start of the item.
    fn end_of_attrs_offset(&self, db: &RoverDb) -> TextSize;
}

impl<T: RsAttrProcMacroOwner + ?Sized> RsPossibleMacroCallRsAttrProcMacroOwnerExt for T {
    fn stubbed_text(&self, db: &RoverDb) -> Option<String> {
        with_attr_proc_macro_owner_stub(db, &self.psi(), |stub| {
            stub.stubbed_text().map(str::to_owned)
        })
        .unwrap_or_else(|| Some(self.text(db)))
    }

    fn end_of_attrs_offset(&self, db: &RoverDb) -> TextSize {
        if let Some(offset) =
            with_attr_proc_macro_owner_stub(db, &self.psi(), |stub| stub.end_of_attrs_offset())
        {
            return offset;
        }
        let syntax = self.syntax(db);
        let start = syntax.text_range().start();
        syntax
            .children_with_tokens()
            .find(|child| {
                let kind = child.kind();
                !matches!(
                    SyntaxKind::from_raw(kind),
                    Some(SyntaxKind::OUTER_ATTR | SyntaxKind::INNER_ATTR | SyntaxKind::WHITE_SPACE)
                ) && !RS_COMMENTS.contains(kind)
            })
            .map_or(TextSize::new(0), |child| child.text_range().start() - start)
    }
}

pub trait RsPossibleMacroCallRsAttrProcMacroOwnerStubExt: RsAttrProcMacroOwnerStub {
    /// The range of the stubbed text of the item in the file.
    fn body_text_range(&self) -> Option<TextRange> {
        let text = self.stubbed_text()?;
        Some(TextRange::at(self.start_offset(), TextSize::of(text)))
    }
}

impl<T: RsAttrProcMacroOwnerStub + ?Sized> RsPossibleMacroCallRsAttrProcMacroOwnerStubExt for T {}

pub trait RsPossibleMacroCallMacroCallBodyExt {
    /// The hash of an attribute or derive macro call body.
    fn body_hash(&self) -> HashCode;
}

impl RsPossibleMacroCallMacroCallBodyExt for MacroCallBody {
    fn body_hash(&self) -> HashCode {
        match self {
            MacroCallBody::Attribute { item, attr, .. } => HashCode::compute_with(|hasher| {
                write_mapped_text(hasher, item);
                write_mapped_text(hasher, attr);
            }),
            MacroCallBody::Derive { item } => {
                HashCode::compute_with(|hasher| write_mapped_text(hasher, item))
            }
            MacroCallBody::FunctionLike { text } => {
                tracing::error!(
                    "the body hash of a function-like macro call is the hash of the call"
                );
                HashCode::compute(text)
            }
        }
    }
}

fn write_mapped_text(hasher: &mut HashCodeWriter, text: &MappedText) {
    hasher.update(&(text.text.len() as u32).to_be_bytes());
    hasher.update(text.text.as_bytes());
    text.ranges
        .write_to(hasher)
        .expect("invariant: writing to a hasher never fails");
}

/// A procedural macro call body prepared for the macro by
/// [`do_prepare_attribute_proc_macro_call_body`] or
/// [`do_prepare_custom_derive_macro_call_body`].
#[derive(Debug, Clone)]
enum PreparedProcMacroCallBody {
    Derive(MacroCallBody),
    Attribute {
        body: MacroCallBody,
        attr: ProcMacroAttribute<PsiNode<RsMetaItem>>,
    },
}

impl PreparedProcMacroCallBody {
    fn body(&self) -> &MacroCallBody {
        match self {
            PreparedProcMacroCallBody::Derive(body)
            | PreparedProcMacroCallBody::Attribute { body, .. } => body,
        }
    }
}

/// The prepared body of the proc macro call of `owner`, cached until any PSI change.
fn prepared_proc_macro_call_body(
    db: &RoverDb,
    owner: &AnyRsAttrProcMacroOwner,
) -> Option<PreparedProcMacroCallBody> {
    db.cached(
        CacheKey::new(PREPARED_PROC_MACRO_CALL_BODY, owner.node_key()),
        Deps::PSI_ANY,
        || do_prepare_proc_macro_call_body(db, owner),
    )
}

/// See [`do_prepare_attribute_proc_macro_call_body`] and
/// [`do_prepare_custom_derive_macro_call_body`].
fn do_prepare_proc_macro_call_body(
    db: &RoverDb,
    owner: &AnyRsAttrProcMacroOwner,
) -> Option<PreparedProcMacroCallBody> {
    let text = owner.stubbed_text(db)?;
    let end_of_attrs_offset = owner.end_of_attrs_offset(db);
    let stub = owner.attribute_stub(db);
    let attr = ProcMacroAttribute::get_proc_macro_attribute(
        db,
        owner,
        attribute_owner_stub(stub.as_ref()),
        None,
        false,
        false,
    )?;
    let crate_ = owner.containing_crate(db);
    match attr {
        ProcMacroAttribute::Attr { attr, index } => {
            let body = do_prepare_attribute_proc_macro_call_body(
                db,
                &text,
                end_of_attrs_offset,
                &crate_,
                index,
                matches!(owner, AnyRsAttrProcMacroOwner::Function(_)),
            )?;
            Some(PreparedProcMacroCallBody::Attribute {
                body,
                attr: ProcMacroAttribute::Attr { attr, index },
            })
        }
        ProcMacroAttribute::Derive { .. } => {
            let body =
                do_prepare_custom_derive_macro_call_body(db, &text, end_of_attrs_offset, &crate_)?;
            Some(PreparedProcMacroCallBody::Derive(body))
        }
    }
}

/// A doc comment or an attribute of an attribute holder.
enum AttrOrDoc {
    Doc(SyntaxElement),
    Attr(PsiNode<RsMetaItem>),
}

/// A child of an attribute holder.
enum AttrHolderChild {
    Doc,
    Attr(Option<PsiNode<RsMetaItem>>),
    Trivia,
    Other,
}

impl AttrHolderChild {
    fn of(child: &SyntaxElement) -> AttrHolderChild {
        let kind = child.kind();
        if RS_DOC_COMMENTS.contains(kind) {
            AttrHolderChild::Doc
        } else if let Some(attr) = child.as_node().cloned().and_then(RsOuterAttr::cast) {
            AttrHolderChild::Attr(attr.meta_item().map(PsiNode::new))
        } else if RS_REGULAR_COMMENTS.contains(kind) || kind == SyntaxKind::WHITE_SPACE.raw() {
            AttrHolderChild::Trivia
        } else {
            AttrHolderChild::Other
        }
    }
}

/// Does what rustc does before passing a body to a **custom derive** procedural macro:
/// removes `cfg` and `derive` attributes, unwraps `cfg_attr` attributes and moves the docs
/// before the other attributes.
pub fn do_prepare_custom_derive_macro_call_body(
    db: &RoverDb,
    text: &str,
    end_of_attrs_offset: TextSize,
    crate_: &CrateRef,
) -> Option<MacroCallBody> {
    let item = create_attribute_holder_psi(db, text, end_of_attrs_offset)?;
    let evaluator = CfgEvaluator::for_crate(db, &**crate_);
    let mut docs = Vec::new();
    let mut attrs = Vec::new();
    let item = item.syntax(db);
    let item_start = item.text_range().start();
    for child in item.children_with_tokens() {
        match AttrHolderChild::of(&child) {
            AttrHolderChild::Doc => docs.push(AttrOrDoc::Doc(child)),
            AttrHolderChild::Attr(meta) => {
                for meta in evaluator.expand_cfg_attrs(db, meta.into_iter().collect()) {
                    match meta.attribute_name(db).as_deref() {
                        Some("cfg" | "derive") => {}
                        Some("doc") => docs.push(AttrOrDoc::Attr(meta)),
                        _ => attrs.push(meta),
                    }
                }
            }
            AttrHolderChild::Trivia => continue,
            AttrHolderChild::Other => {
                debug_assert_eq!(child.text_range().start() - item_start, end_of_attrs_offset);
                break;
            }
        }
    }

    if !text.is_char_boundary(end_of_attrs_offset.into()) {
        return None;
    }
    let mut sb = MutableMappedText::new(text.len());
    for doc in &docs {
        append_attr_or_doc_comment(db, &mut sb, doc);
    }
    for meta in &attrs {
        append_attr(db, &mut sb, meta);
    }
    append_cfg_evaluated_item_rest(db, &evaluator, &mut sb, text, end_of_attrs_offset);
    Some(MacroCallBody::Derive {
        item: sb.into_mapped_text(),
    })
}

/// Appends the part of the item `text` after its attributes, configured like rustc does before
/// passing an item to derive macros: fields, variants and generic parameters disabled by
/// `#[cfg]` are removed, and `#[cfg_attr]` attributes on them are expanded.
fn append_cfg_evaluated_item_rest(
    db: &RoverDb,
    evaluator: &CfgEvaluator,
    sb: &mut MutableMappedText,
    text: &str,
    end_of_attrs_offset: TextSize,
) {
    let rest = &text[end_of_attrs_offset.into()..];
    if !rest.contains("cfg") {
        sb.append_mapped(rest, end_of_attrs_offset.raw());
        return;
    }
    let file = RsPsiFactory::new().create_file(text);
    let mut edits = Vec::new();
    if let Some(item) = file.psi_node().syntax(db).first_child() {
        collect_cfg_edits(db, evaluator, &item, &mut edits);
    }
    let mut offset = end_of_attrs_offset;
    for edit in edits {
        if edit.range.start() < offset {
            continue;
        }
        sb.append_mapped(
            &text[offset.into()..edit.range.start().into()],
            offset.raw(),
        );
        for meta in &edit.replacement {
            append_attr(db, sb, meta);
        }
        offset = edit.range.end();
    }
    sb.append_mapped(&text[offset.into()..], offset.raw());
}

/// A replacement of a configured-out element or of a `cfg_attr` attribute.
struct CfgEdit {
    range: TextRange,
    replacement: Vec<PsiNode<RsMetaItem>>,
}

/// Collects, in text order, the edits configuring the descendants of `node` that can be
/// disabled by `#[cfg]`.
fn collect_cfg_edits(
    db: &RoverDb,
    evaluator: &CfgEvaluator,
    node: &SyntaxNode,
    edits: &mut Vec<CfgEdit>,
) {
    for child in node.children() {
        if CFG_CONFIGURABLE_KINDS.contains(&child.kind()) {
            let attrs: Vec<(TextRange, PsiNode<RsMetaItem>)> = child
                .children()
                .filter_map(RsOuterAttr::cast)
                .filter_map(|attr| {
                    Some((attr.syntax().text_range(), PsiNode::new(attr.meta_item()?)))
                })
                .collect();
            let metas = evaluator
                .expand_cfg_attrs(db, attrs.iter().map(|(_, meta)| meta.clone()).collect());
            let cfgs = metas
                .into_iter()
                .filter(|meta| meta.name(db).as_deref() == Some("cfg"));
            if evaluator.evaluate(db, cfgs) == ThreeValuedLogic::False {
                edits.push(CfgEdit {
                    range: range_with_trailing_comma(&child),
                    replacement: Vec::new(),
                });
                continue;
            }
            for (range, meta) in attrs {
                if meta.name(db).as_deref() == Some("cfg_attr") {
                    edits.push(CfgEdit {
                        range,
                        replacement: evaluator.expand_cfg_attrs(db, vec![meta]),
                    });
                }
            }
        }
        collect_cfg_edits(db, evaluator, &child, edits);
    }
}

const CFG_CONFIGURABLE_KINDS: [RawSyntaxKind; 6] = [
    SyntaxKind::NAMED_FIELD_DECL.raw(),
    SyntaxKind::TUPLE_FIELD_DECL.raw(),
    SyntaxKind::ENUM_VARIANT.raw(),
    SyntaxKind::LIFETIME_PARAMETER.raw(),
    SyntaxKind::TYPE_PARAMETER.raw(),
    SyntaxKind::CONST_PARAMETER.raw(),
];

/// The range of `node` extended over the comma separating it from the next element.
fn range_with_trailing_comma(node: &SyntaxNode) -> TextRange {
    let comma = std::iter::successors(node.next_sibling_or_token(), |it| {
        it.next_sibling_or_token()
    })
    .find(|it| !RS_COMMENTS.contains(it.kind()) && it.kind() != SyntaxKind::WHITE_SPACE.raw())
    .filter(|it| it.kind() == SyntaxKind::COMMA.raw());
    match comma {
        Some(comma) => TextRange::new(node.text_range().start(), comma.text_range().end()),
        None => node.text_range(),
    }
}

/// Does what rustc does before passing a body to an **attribute** procedural macro: removes
/// `cfg` attributes and the macro call attribute (the `attr_index`-th after `cfg_attr`
/// expansion), unwraps `cfg_attr` attributes and moves non built-in attributes to the end.
pub fn do_prepare_attribute_proc_macro_call_body(
    db: &RoverDb,
    text: &str,
    end_of_attrs_offset: TextSize,
    crate_: &CrateRef,
    attr_index: usize,
    fixup_rust_syntax_errors: bool,
) -> Option<MacroCallBody> {
    let item = create_attribute_holder_psi(db, text, end_of_attrs_offset)?;
    let evaluator = CfgEvaluator::for_crate(db, &**crate_);
    let mut the_macro_call_attr = None;
    let mut attrs = Vec::new();
    let mut attrs_last = Vec::new();
    let mut attr_counter = 0;
    let item = item.syntax(db);
    let item_start = item.text_range().start();
    for child in item.children_with_tokens() {
        match AttrHolderChild::of(&child) {
            AttrHolderChild::Doc => attrs.push(AttrOrDoc::Doc(child)),
            AttrHolderChild::Attr(meta) => {
                for meta in evaluator.expand_cfg_attrs(db, meta.into_iter().collect()) {
                    if attr_counter != attr_index {
                        let name = meta.attribute_name(db);
                        if name.as_deref() == Some("cfg") {
                        } else if attr_counter < attr_index
                            && name
                                .as_deref()
                                .is_none_or(|name| !RS_BUILTIN_ATTRIBUTES.contains_key(name))
                        {
                            attrs_last.push(meta);
                        } else {
                            attrs.push(AttrOrDoc::Attr(meta));
                        }
                    } else {
                        the_macro_call_attr = Some(meta);
                    }
                    attr_counter += 1;
                }
            }
            AttrHolderChild::Trivia => continue,
            AttrHolderChild::Other => {
                debug_assert_eq!(child.text_range().start() - item_start, end_of_attrs_offset);
                break;
            }
        }
    }

    let rest = text.get(usize::from(end_of_attrs_offset)..)?;
    let mut sb = MutableMappedText::new(text.len());
    for attr_or_doc in &attrs {
        append_attr_or_doc_comment(db, &mut sb, attr_or_doc);
    }
    for meta in &attrs_last {
        append_attr(db, &mut sb, meta);
    }
    sb.append_mapped(rest, end_of_attrs_offset.raw());
    let the_macro_call_attr = the_macro_call_attr?;
    let attr = the_macro_call_attr
        .meta_item_args(db)
        .map_or(MappedText::EMPTY, |args| {
            MappedText::single(args.text(db), args.text_range().start().raw())
        });
    Some(MacroCallBody::Attribute {
        item: sb.into_mapped_text(),
        attr,
        fixup_rust_syntax_errors,
    })
}

/// An item with the attributes of `text` up to `end_of_attrs_offset`, parsed on its own.
fn create_attribute_holder_psi(
    db: &RoverDb,
    text: &str,
    end_of_attrs_offset: TextSize,
) -> Option<AnyRsDocAndAttributeOwner> {
    // There must be at least one attribute.
    if end_of_attrs_offset == TextSize::new(0) {
        return None;
    }
    let attrs = text.get(..usize::from(end_of_attrs_offset))?;
    let file = RsPsiFactory::new().create_file(&format!("{attrs}struct S;"));
    let first_child = file
        .psi_node()
        .syntax(db)
        .first_child_or_token()?
        .into_node()?;
    AnyRsDocAndAttributeOwner::from_psi_node(PsiNode::new(RsNode::from(first_child)))
}

fn append_attr_or_doc_comment(db: &RoverDb, sb: &mut MutableMappedText, attr_or_doc: &AttrOrDoc) {
    match attr_or_doc {
        AttrOrDoc::Doc(doc) => {
            sb.append_mapped(&doc.text(), doc.text_range().start().raw());
            sb.append_unmapped("\n");
        }
        AttrOrDoc::Attr(meta) => append_attr(db, sb, meta),
    }
}

fn append_attr(db: &RoverDb, sb: &mut MutableMappedText, meta: &PsiNode<RsMetaItem>) {
    let meta = meta.syntax(db);
    match meta.parent() {
        Some(attr) if attr.kind() == SyntaxKind::OUTER_ATTR.raw() => {
            sb.append_mapped(&attr.text(), attr.text_range().start().raw());
        }
        _ => {
            sb.append_unmapped("#[");
            sb.append_mapped(&meta.text(), meta.text_range().start().raw());
            sb.append_unmapped("]\n");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "/// Docs\n#[foo]\n// comment\n#[cfg_attr(unix, bar)]\nfn f() {}";

    fn end_of_attrs() -> TextSize {
        TextSize::new(TEXT.find("fn").unwrap() as u32)
    }

    fn child_kinds(db: &RoverDb, holder: &AnyRsDocAndAttributeOwner) -> Vec<&'static str> {
        holder
            .syntax(db)
            .children_with_tokens()
            .map(|child| match AttrHolderChild::of(&child) {
                AttrHolderChild::Doc => "doc",
                AttrHolderChild::Attr(Some(_)) => "attr",
                AttrHolderChild::Attr(None) => "empty attr",
                AttrHolderChild::Trivia => "trivia",
                AttrHolderChild::Other => "other",
            })
            .collect()
    }

    #[test]
    fn attribute_holder_keeps_docs_and_attributes() {
        let db = RoverDb::new();
        let holder = create_attribute_holder_psi(&db, TEXT, end_of_attrs()).unwrap();
        assert_eq!(
            holder.text(&db),
            "/// Docs\n#[foo]\n// comment\n#[cfg_attr(unix, bar)]\nstruct S;"
        );
        let kinds = child_kinds(&db, &holder);
        let first_other = kinds.iter().position(|kind| *kind == "other").unwrap();
        assert_eq!(
            kinds[..first_other]
                .iter()
                .filter(|kind| **kind != "trivia")
                .collect::<Vec<_>>(),
            [&"doc", &"attr", &"attr"]
        );
        let other_start = holder
            .syntax(&db)
            .children_with_tokens()
            .nth(first_other)
            .unwrap()
            .text_range()
            .start();
        assert_eq!(other_start, end_of_attrs());
    }

    #[test]
    fn no_attribute_holder_without_attributes() {
        let db = RoverDb::new();
        assert!(create_attribute_holder_psi(&db, "fn f() {}", TextSize::new(0)).is_none());
    }

    #[test]
    fn end_of_attrs_offset_of_ast_owner() {
        let db = RoverDb::new();
        let file = RsPsiFactory::new().create_file(TEXT);
        let function = file
            .psi_node()
            .syntax(&db)
            .first_child()
            .map(|node| PsiNode::new(RsNode::from(node)))
            .and_then(AnyRsAttrProcMacroOwner::from_psi_node)
            .unwrap();
        assert_eq!(function.end_of_attrs_offset(&db), end_of_attrs());
        assert_eq!(function.stubbed_text(&db).as_deref(), Some(TEXT));
    }

    #[test]
    fn body_hash_depends_on_text_and_ranges() {
        let mapped = |offset| MacroCallBody::Derive {
            item: MappedText::single("struct S;".to_owned(), offset),
        };
        assert_eq!(mapped(0).body_hash(), mapped(0).body_hash());
        assert_ne!(mapped(0).body_hash(), mapped(1).body_hash());
        let attribute = |attr: &str| MacroCallBody::Attribute {
            item: MappedText::single("struct S;".to_owned(), 0),
            attr: MappedText::single(attr.to_owned(), 0),
            fixup_rust_syntax_errors: false,
        };
        assert_ne!(attribute("a").body_hash(), attribute("b").body_hash());
    }
}
