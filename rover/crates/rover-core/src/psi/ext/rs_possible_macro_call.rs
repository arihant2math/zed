//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsPossibleMacroCall.kt

use rover_base::stdext::HashCode;
use rover_base::text::{TextRange, TextSize};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsMacroCall, RsMetaItem, RsPath};

use crate::crate_::CrateRef;
use crate::macros::errors::{GetMacroExpansionError, ResolveMacroWithoutPsiError};
use crate::macros::{MacroCallBody, MacroExpansion, RsMacroData, RsMacroDataWithHash};
use crate::psi::element::{FromPsiNode, PsiElement, PsiNode, RsElement, RsNode};
use crate::psi::ext::{AnyRsDocAndAttributeOwner, RsAttrProcMacroOwner};
use crate::psi::proc_macro_attribute::ProcMacroAttribute;
use crate::stubs::stub_interfaces::RsAttrProcMacroOwnerStub;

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
        todo!()
    }

    fn can_be_macro_call(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn resolve_to_macro_without_psi_with_err(
        &self,
        db: &RoverDb,
        error_if_identity: bool,
    ) -> Result<RsMacroDataWithHash<RsMacroData>, ResolveMacroWithoutPsiError> {
        todo!()
    }

    fn expansion_result(&self, db: &RoverDb) -> Result<MacroExpansion, GetMacroExpansionError> {
        todo!()
    }

    fn context_to_set_for_expansion(&self, db: &RoverDb) -> Option<PsiNode<RsNode>> {
        todo!()
    }

    fn expand_macros_recursively(
        &self,
        db: &RoverDb,
        depth_limit: u32,
        replace_dollar_crate: bool,
        expander: &dyn Fn(&RoverDb, &AnyRsPossibleMacroCall) -> Option<MacroExpansion>,
    ) -> String {
        todo!()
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
        todo!()
    }

    fn macro_body(&self, db: &RoverDb) -> Option<MacroCallBody> {
        todo!()
    }

    fn body_text_range(&self, db: &RoverDb) -> Option<TextRange> {
        todo!()
    }

    fn body_hash(&self, db: &RoverDb) -> Option<HashCode> {
        todo!()
    }
}

impl RsPossibleMacroCallBodyExt for PsiNode<RsMetaItem> {
    fn is_top_level_expansion(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn macro_body(&self, db: &RoverDb) -> Option<MacroCallBody> {
        todo!()
    }

    fn body_text_range(&self, db: &RoverDb) -> Option<TextRange> {
        todo!()
    }

    fn body_hash(&self, db: &RoverDb) -> Option<HashCode> {
        todo!()
    }
}

pub trait RsPossibleMacroCallPsiElementExt: PsiElement {
    /// The nearest context that is a real macro call.
    fn context_macro_call(&self, db: &RoverDb) -> Option<AnyRsPossibleMacroCall>;
}

impl<T: PsiElement + ?Sized> RsPossibleMacroCallPsiElementExt for T {
    fn context_macro_call(&self, db: &RoverDb) -> Option<AnyRsPossibleMacroCall> {
        todo!()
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
        todo!()
    }

    fn end_of_attrs_offset(&self, db: &RoverDb) -> TextSize {
        todo!()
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
        todo!()
    }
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

/// The prepared body of the proc macro call of `owner`, cached until any PSI change.
fn prepared_proc_macro_call_body(
    db: &RoverDb,
    owner: &AnyRsDocAndAttributeOwner,
) -> Option<PreparedProcMacroCallBody> {
    todo!()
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
    todo!()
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
    todo!()
}

/// An item with the attributes of `text` up to `end_of_attrs_offset`, parsed on its own.
fn create_attribute_holder_psi(
    db: &RoverDb,
    text: &str,
    end_of_attrs_offset: TextSize,
) -> Option<AnyRsDocAndAttributeOwner> {
    todo!()
}
