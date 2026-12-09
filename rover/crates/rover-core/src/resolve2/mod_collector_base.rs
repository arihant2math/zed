//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/ModCollectorBase.kt

use std::io::{self, Write};

use rover_base::stdext::HashCode;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use smol_str::SmolStr;

use crate::crate_::CrateRef;
use crate::macros::MacroCallBody;
use crate::psi::RsProcMacroKind;
use crate::psi::element::{PsiNode, RsNode};
use crate::resolve::scope_entry::Namespaces;
use crate::resolve2::file_modification_tracker::Writeable;
use crate::stubs::stub_implementations::RsStubNode;

/// This is used:
/// - when collecting explicit items: filling `ModData` + calculating the hash
/// - when collecting expanded items: filling `ModData`
/// - when checking if a file was changed: calculating the hash
pub struct ModCollectorBase<'a> {
    db: &'a RoverDb,
    visitor: &'a mut dyn ModVisitor,
    crate_: &'a CrateRef,
    is_deeply_enabled_by_cfg: bool,
}

struct AttrInfo<'s> {
    attr: RsStubNode<'s>,
    index: i32,
}

impl<'a> ModCollectorBase<'a> {
    pub fn collect_mod(
        db: &RoverDb,
        mod_: RsStubNode<'_>,
        is_deeply_enabled_by_cfg: bool,
        visitor: &mut dyn ModVisitor,
        crate_: &CrateRef,
    ) {
        let mut collector = ModCollectorBase {
            db,
            visitor,
            crate_,
            is_deeply_enabled_by_cfg,
        };
        collector.collect_elements(mod_);
        collector.visitor.after_collect_mod();
    }

    /// `items_owner` - an `RsMod` or an `RsForeignModItem`.
    fn collect_elements(&mut self, items_owner: RsStubNode<'_>) {
        todo!()
    }

    fn collect_element(&mut self, element: RsStubNode<'_>, macro_index_in_parent: i32) {
        todo!()
    }

    fn collect_element_without_attr_macros(
        &mut self,
        element: RsStubNode<'_>,
        macro_index_in_parent: i32,
    ) {
        todo!()
    }

    fn collect_use_item(&mut self, use_item: RsStubNode<'_>) {
        todo!()
    }

    fn collect_extern_crate(&mut self, extern_crate: RsStubNode<'_>) {
        todo!()
    }

    fn collect_item(&mut self, item: RsStubNode<'_>, macro_index_in_parent: i32) {
        todo!()
    }

    fn collect_mod_or_enum(&mut self, item: RsStubNode<'_>, macro_index_in_parent: i32) {
        todo!()
    }

    fn collect_simple_item(&mut self, item: RsStubNode<'_>) {
        todo!()
    }

    fn lower_simple_item(&self, item: RsStubNode<'_>) -> Option<SimpleItemLight> {
        todo!()
    }

    fn collect_macro_call(&mut self, call: RsStubNode<'_>, macro_index_in_parent: i32) {
        todo!()
    }

    fn collect_proc_macro_call(
        &mut self,
        item: RsStubNode<'_>,
        attrs_and_derives: &[AttrInfo<'_>],
        macro_index_in_parent: i32,
    ) {
        todo!()
    }

    fn collect_macro_def(&mut self, def: RsStubNode<'_>, macro_index_in_parent: i32) {
        todo!()
    }

    fn collect_macro2_def(&mut self, def: RsStubNode<'_>) {
        todo!()
    }

    /// `RsExternCrateItemStub.hasMacroUse`
    fn extern_crate_has_macro_use(&self, extern_crate: RsStubNode<'_>) -> bool {
        todo!()
    }

    /// `RsModItemStub.hasMacroUse`
    fn mod_item_has_macro_use(&self, mod_item: RsStubNode<'_>) -> bool {
        todo!()
    }

    /// `RsModDeclItemStub.hasMacroUse`
    fn mod_decl_has_macro_use(&self, mod_decl: RsStubNode<'_>) -> bool {
        todo!()
    }

    fn path_attribute(&self, item: RsStubNode<'_>) -> Option<SmolStr> {
        todo!()
    }

    fn is_proc_macro_def(&self, function: RsStubNode<'_>) -> bool {
        todo!()
    }

    fn proc_macro_name_and_kind(
        &self,
        function: RsStubNode<'_>,
    ) -> (Option<SmolStr>, Option<RsProcMacroKind>) {
        todo!()
    }

    fn has_prelude_import(&self, use_item: RsStubNode<'_>) -> bool {
        todo!()
    }
}

pub trait ModVisitor {
    fn collect_simple_item(&mut self, item: &SimpleItemLight);
    fn collect_mod_or_enum_item(&mut self, item: &ModOrEnumItemLight, stub: RsStubNode<'_>);
    fn collect_import(&mut self, import: &ImportLight);
    fn collect_macro_call(&mut self, call: &MacroCallLight, stub: RsStubNode<'_>);
    fn collect_proc_macro_call(&mut self, call: &ProcMacroCallLight);
    fn collect_macro_def(&mut self, def: &MacroDefLight);
    fn collect_macro2_def(&mut self, def: &Macro2DefLight);
    fn after_collect_mod(&mut self) {}
}

pub struct CompositeModVisitor<'a> {
    visitor1: &'a mut dyn ModVisitor,
    visitor2: &'a mut dyn ModVisitor,
}

impl<'a> CompositeModVisitor<'a> {
    pub fn new(
        visitor1: &'a mut dyn ModVisitor,
        visitor2: &'a mut dyn ModVisitor,
    ) -> CompositeModVisitor<'a> {
        CompositeModVisitor { visitor1, visitor2 }
    }
}

impl ModVisitor for CompositeModVisitor<'_> {
    fn collect_simple_item(&mut self, item: &SimpleItemLight) {
        self.visitor1.collect_simple_item(item);
        self.visitor2.collect_simple_item(item);
    }

    fn collect_mod_or_enum_item(&mut self, item: &ModOrEnumItemLight, stub: RsStubNode<'_>) {
        self.visitor1.collect_mod_or_enum_item(item, stub);
        self.visitor2.collect_mod_or_enum_item(item, stub);
    }

    fn collect_import(&mut self, import: &ImportLight) {
        self.visitor1.collect_import(import);
        self.visitor2.collect_import(import);
    }

    fn collect_macro_call(&mut self, call: &MacroCallLight, stub: RsStubNode<'_>) {
        self.visitor1.collect_macro_call(call, stub);
        self.visitor2.collect_macro_call(call, stub);
    }

    fn collect_proc_macro_call(&mut self, call: &ProcMacroCallLight) {
        self.visitor1.collect_proc_macro_call(call);
        self.visitor2.collect_proc_macro_call(call);
    }

    fn collect_macro_def(&mut self, def: &MacroDefLight) {
        self.visitor1.collect_macro_def(def);
        self.visitor2.collect_macro_def(def);
    }

    fn collect_macro2_def(&mut self, def: &Macro2DefLight) {
        self.visitor1.collect_macro2_def(def);
        self.visitor2.collect_macro2_def(def);
    }

    fn after_collect_mod(&mut self) {
        self.visitor1.after_collect_mod();
        self.visitor2.after_collect_mod();
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum VisibilityLight {
    Public,

    /// `pub(crate)`
    RestrictedCrate,

    Restricted {
        in_path: Vec<SmolStr>,
    },

    Private,
}

impl VisibilityLight {
    /// `item` - an `RsVisibilityOwner` stub.
    pub fn from(item: RsStubNode<'_>) -> VisibilityLight {
        todo!()
    }
}

impl Writeable for VisibilityLight {
    fn write_to(&self, data: &mut dyn Write) -> io::Result<()> {
        todo!()
    }
}

pub trait ItemLight: Writeable + Send + Sync {
    fn name(&self) -> &SmolStr;
    fn visibility(&self) -> &VisibilityLight;
    fn is_deeply_enabled_by_cfg(&self) -> bool;
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SimpleItemLight {
    pub name: SmolStr,
    pub visibility: VisibilityLight,
    pub is_deeply_enabled_by_cfg: bool,
    pub namespaces: Namespaces,
    pub is_trait: bool,
    /// `None` if not a proc macro.
    pub proc_macro_kind: Option<RsProcMacroKind>,
}

impl SimpleItemLight {
    const NAMESPACE_TYPES_MASK: u8 = 1 << 0;
    const NAMESPACE_VALUES_MASK: u8 = 1 << 1;
    const NAMESPACE_MACROS_MASK: u8 = 1 << 2;
    const TRAIT_MASK: u8 = 1 << 3;
    const IS_DEEPLY_ENABLED_BY_CFG_MASK: u8 = 1 << 4;
}

impl ItemLight for SimpleItemLight {
    fn name(&self) -> &SmolStr {
        &self.name
    }

    fn visibility(&self) -> &VisibilityLight {
        &self.visibility
    }

    fn is_deeply_enabled_by_cfg(&self) -> bool {
        self.is_deeply_enabled_by_cfg
    }
}

impl Writeable for SimpleItemLight {
    fn write_to(&self, data: &mut dyn Write) -> io::Result<()> {
        todo!()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ModOrEnumItemLight {
    pub name: SmolStr,
    pub visibility: VisibilityLight,
    pub is_deeply_enabled_by_cfg: bool,
    /// See `MacroIndex`.
    pub macro_index_in_parent: i32,

    pub is_mod_item: bool,
    pub is_mod_decl: bool,
    /// Only for `RsModItem` or `RsModDeclItem`.
    pub has_macro_use: bool,
    pub path_attribute: Option<SmolStr>,
}

impl ModOrEnumItemLight {
    const IS_DEEPLY_ENABLED_BY_CFG_MASK: u8 = 1 << 0;
    const IS_MOD_ITEM_MASK: u8 = 1 << 1;
    const IS_MOD_DECL_MASK: u8 = 1 << 2;
    const HAS_MACRO_USE_MASK: u8 = 1 << 3;
    const PATH_ATTRIBUTE_MASK: u8 = 1 << 4;
}

impl ItemLight for ModOrEnumItemLight {
    fn name(&self) -> &SmolStr {
        &self.name
    }

    fn visibility(&self) -> &VisibilityLight {
        &self.visibility
    }

    fn is_deeply_enabled_by_cfg(&self) -> bool {
        self.is_deeply_enabled_by_cfg
    }
}

impl Writeable for ModOrEnumItemLight {
    fn write_to(&self, data: &mut dyn Write) -> io::Result<()> {
        todo!()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ImportLight {
    pub use_path: Vec<SmolStr>,
    pub name_in_scope: SmolStr,
    pub visibility: VisibilityLight,
    pub offset_in_expansion: i32,
    pub is_deeply_enabled_by_cfg: bool,
    pub is_glob: bool,
    pub is_extern_crate: bool,
    pub is_macro_use: bool,
    /// `#[prelude_import]`
    pub is_prelude: bool,
}

impl ImportLight {
    const IS_DEEPLY_ENABLED_BY_CFG_MASK: u8 = 1 << 0;
    const IS_GLOB_MASK: u8 = 1 << 1;
    const IS_EXTERN_CRATE_MASK: u8 = 1 << 2;
    const IS_MACRO_USE_MASK: u8 = 1 << 3;
    const IS_PRELUDE_MASK: u8 = 1 << 4;
}

impl Writeable for ImportLight {
    fn write_to(&self, data: &mut dyn Write) -> io::Result<()> {
        todo!()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MacroCallLight {
    pub path: Vec<SmolStr>,
    pub body: String,
    pub body_hash: Option<HashCode>,
    /// See `MacroIndex`.
    pub macro_index_in_parent: i32,
    /// ```text
    /// $crate::foo! { ... $crate ... }
    ///                               ^ body_end_offset_in_expansion
    ///              ^ body_start_offset_in_expansion
    /// ^ path_offset_in_expansion
    /// ```
    pub path_offset_in_expansion: i32,
    pub body_start_offset_in_expansion: i32,
    pub body_end_offset_in_expansion: i32,
}

impl Writeable for MacroCallLight {
    fn write_to(&self, data: &mut dyn Write) -> io::Result<()> {
        todo!()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ProcMacroCallLight {
    pub attrs: Vec<ProcMacroCallLightAttrInfo>,
    pub body: String,
    /// `None` means that the body contains `#[cfg_attr]`, hence the hash should be computed
    /// from the lowered body.
    pub body_hash: Option<HashCode>,
    pub end_of_attrs_offset: i32,
    /// See `MacroIndex`.
    pub macro_index_in_parent: i32,
    /// ```text
    /// $crate::foo! { ... $crate ... }
    ///                               ^ body_end_offset_in_expansion
    ///              ^ body_start_offset_in_expansion
    /// ^ ProcMacroCallLightAttrInfo::path_start_offset_in_expansion
    /// ```
    pub body_start_offset_in_expansion: i32,
    pub body_end_offset_in_expansion: i32,

    pub original_item: Option<SimpleItemLight>,
    pub fixup_rust_syntax_errors: bool,
}

impl Writeable for ProcMacroCallLight {
    fn write_to(&self, data: &mut dyn Write) -> io::Result<()> {
        todo!()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ProcMacroCallLightAttrInfo {
    pub path: Vec<SmolStr>,
    /// -1 for derive macros.
    pub index: i32,
    pub path_start_offset_in_expansion: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MacroCallBodyWithHash {
    pub body: MacroCallBody,
    pub hash: HashCode,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MacroDefLight {
    pub name: SmolStr,
    pub body: String,
    pub body_hash: Option<HashCode>,
    pub has_macro_export: bool,
    pub has_local_inner_macros: bool,
    pub has_rustc_builtin_macro: bool,
    /// See `MacroIndex`.
    pub macro_index_in_parent: i32,
}

impl MacroDefLight {
    const HAS_MACRO_EXPORT_MASK: u8 = 1 << 0;
    const HAS_LOCAL_INNER_MACROS_MASK: u8 = 1 << 1;
    const HAS_RUSTC_BUILTIN_MACRO_MASK: u8 = 1 << 2;
}

impl Writeable for MacroDefLight {
    fn write_to(&self, data: &mut dyn Write) -> io::Result<()> {
        todo!()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Macro2DefLight {
    pub name: SmolStr,
    pub visibility: VisibilityLight,
    pub body: String,
    pub body_hash: HashCode,
    pub has_rustc_builtin_macro: bool,
}

impl Writeable for Macro2DefLight {
    fn write_to(&self, data: &mut dyn Write) -> io::Result<()> {
        todo!()
    }
}

fn write_path(data: &mut dyn Write, path: &[SmolStr]) -> io::Result<()> {
    todo!()
}

pub trait ModCollectorBaseStubElementExt {
    fn has_macro_index(&self) -> bool;
}

impl ModCollectorBaseStubElementExt for RsStubNode<'_> {
    fn has_macro_index(&self) -> bool {
        self.kind() == SyntaxKind::MOD_DECL_ITEM
            || self.payload().as_attr_proc_macro_owner().is_some()
    }
}

pub trait ModCollectorBasePsiElementExt {
    fn has_macro_index(&self) -> bool;
}

impl ModCollectorBasePsiElementExt for PsiNode<RsNode> {
    fn has_macro_index(&self) -> bool {
        todo!()
    }
}
