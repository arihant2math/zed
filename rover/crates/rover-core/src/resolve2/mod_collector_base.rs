//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/ModCollectorBase.kt

use std::io::{self, Write};

use rover_base::stdext::{HashCode, HashCodeDataOutputExt, IoDataOutputExt};
use rover_base::text::TextSize;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use smallvec::SmallVec;
use smol_str::SmolStr;

use crate::crate_::CrateRef;
use crate::macros::MacroCallBody;
use crate::psi::element::{PsiNode, RsNode};
use crate::psi::ext::{
    EXTERN_CRATE_HAS_MACRO_USE_PROP, HAS_MACRO_EXPORT_LOCAL_INNER_MACROS_PROP,
    HAS_MACRO_EXPORT_PROP, HAS_PRELUDE_IMPORT_PROP, HAS_RUSTC_BUILTIN_MACRO_PROP,
    IS_PROC_MACRO_DEF_PROP, MACRO2_HAS_RUSTC_BUILTIN_MACRO_PROP, MOD_DECL_HAS_MACRO_USE_PROP,
    MOD_ITEM_HAS_MACRO_USE_PROP, RsDocAndAttributeOwnerRsStubNodeExt, RsMacroCallRsStubNodeExt,
};
use crate::psi::{ProcMacroAttribute, RsProcMacroKind, RsProcMacroPsiUtil};
use crate::resolve::scope_entry::Namespaces;
use crate::resolve2::file_modification_tracker::Writeable;
use crate::resolve2::util::PathUtilExt;
use crate::stubs::common::{RsAttrProcMacroOwnerPsiOrStub, RsAttributeOwnerPsiOrStub};
use crate::stubs::stub_implementations::{RsStubNode, RsStubPayload, RsVisStubKind};
use crate::stubs::stub_indexing::impl_fingerprints;
use crate::utils::io_util;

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
        // `#[macro_use] extern crate` is hoisted to import macros before collecting any other
        // items. This is processed eagerly instead of being deferred to resolving.
        for item in items_owner.children() {
            if item.kind() == SyntaxKind::EXTERN_CRATE_ITEM {
                self.collect_extern_crate(item);
            }
        }

        let mut macro_index_in_parent = 0;
        for item in items_owner.children() {
            if item.kind() != SyntaxKind::EXTERN_CRATE_ITEM {
                self.collect_element(item, macro_index_in_parent);
            }
            if item.has_macro_index() {
                macro_index_in_parent += 1;
            }
        }
    }

    fn collect_element(&mut self, element: RsStubNode<'_>, macro_index_in_parent: i32) {
        if element.payload().as_attr_proc_macro_owner().is_some() {
            let owner = StubAttrProcMacroOwner {
                stub: element,
                crate_: self.crate_,
            };
            let attrs_and_derives: Vec<AttrInfo<'_>> =
                ProcMacroAttribute::get_proc_macro_attribute_without_resolve(
                    self.db,
                    &owner,
                    element.payload().as_attribute_owner(),
                    Some(&**self.crate_),
                    true,
                    None,
                    false,
                )
                .into_iter()
                .flat_map(|attribute| match attribute {
                    ProcMacroAttribute::Attr { attr, index } => vec![AttrInfo {
                        attr,
                        index: index as i32,
                    }],
                    ProcMacroAttribute::Derive { derives } => derives
                        .into_iter()
                        .map(|attr| AttrInfo { attr, index: -1 })
                        .collect(),
                })
                .collect();

            if !attrs_and_derives.is_empty() {
                self.collect_proc_macro_call(element, &attrs_and_derives, macro_index_in_parent);
                if attrs_and_derives.iter().any(|info| info.index != -1) {
                    return;
                }
            }
        }

        self.collect_element_without_attr_macros(element, macro_index_in_parent);
    }

    fn collect_element_without_attr_macros(
        &mut self,
        element: RsStubNode<'_>,
        macro_index_in_parent: i32,
    ) {
        match element.payload() {
            RsStubPayload::ImplItem(_) => {
                self.collect_impl(element);
                self.collect_nested_impls(element);
            }

            RsStubPayload::ForeignMod(_) => self.collect_elements(element),

            RsStubPayload::UseItem(_) => self.collect_use_item(element),
            RsStubPayload::ExternCrateItem(_) => {
                tracing::error!("extern crates are processed eagerly");
            }

            RsStubPayload::MacroCall(_) => self.collect_macro_call(element, macro_index_in_parent),
            RsStubPayload::Macro(_) => self.collect_macro_def(element, macro_index_in_parent),
            RsStubPayload::Macro2(_) => self.collect_macro2_def(element),

            // Must come after the macro stubs, which are named stubs too.
            payload if payload.as_named().is_some() => {
                if !matches!(
                    element.kind(),
                    SyntaxKind::MOD_ITEM | SyntaxKind::MOD_DECL_ITEM
                ) {
                    self.collect_nested_impls(element);
                }
                self.collect_item(element, macro_index_in_parent)
            }

            // Attributes or the visibility when the items owner is a mod item, the ABI when it
            // is a foreign mod item, etc.
            _ => {}
        }
    }

    fn collect_impl(&mut self, impl_: RsStubNode<'_>) {
        if let Some(impl_light) = self.lower_impl(impl_, self.is_deeply_enabled_by_cfg) {
            self.visitor.collect_impl(&impl_light);
        }
    }

    /// Impls inside blocks of `item` (e.g. in function bodies) apply to the whole crate, so they
    /// are collected as if they were declared in the module of `item`.
    fn collect_nested_impls(&mut self, item: RsStubNode<'_>) {
        for impl_light in self.lower_nested_impls(item) {
            self.visitor.collect_impl(&impl_light);
        }
    }

    /// `is_parent_deeply_enabled_by_cfg` - whether all the stubs from the collected module to
    /// the parent of `impl_` are enabled by `#[cfg]`.
    fn lower_impl(
        &self,
        impl_: RsStubNode<'_>,
        is_parent_deeply_enabled_by_cfg: bool,
    ) -> Option<ImplLight> {
        let fingerprints = impl_fingerprints(impl_);
        if fingerprints.is_empty() {
            return None;
        }
        Some(ImplLight {
            fingerprints,
            is_deeply_enabled_by_cfg: is_parent_deeply_enabled_by_cfg
                && impl_.is_enabled_by_cfg_self(self.db, self.crate_),
        })
    }

    /// The impls nested in the blocks of `item`. Only the stubbed blocks are visited, see
    /// `BlockMayHaveStubsHeuristic`.
    fn lower_nested_impls(&self, item: RsStubNode<'_>) -> Vec<ImplLight> {
        let tree = item.tree();
        tree.descendants(item.id())
            .skip(1)
            .filter_map(|id| RsStubNode::new(tree, id))
            .filter(|it| it.kind() == SyntaxKind::IMPL_ITEM)
            .filter_map(|impl_| {
                let is_parent_deeply_enabled_by_cfg = self.is_deeply_enabled_by_cfg
                    && std::iter::successors(impl_.parent(), |it| {
                        if it.id() == item.id() {
                            None
                        } else {
                            it.parent()
                        }
                    })
                    .all(|it| {
                        it.payload().as_attribute_owner().is_none()
                            || it.is_enabled_by_cfg_self(self.db, self.crate_)
                    });
                self.lower_impl(impl_, is_parent_deeply_enabled_by_cfg)
            })
            .collect()
    }

    fn collect_use_item(&mut self, use_item: RsStubNode<'_>) {
        let visibility = VisibilityLight::from(use_item);
        let has_prelude_import = self.has_prelude_import(use_item);
        let is_deeply_enabled_by_cfg =
            self.is_deeply_enabled_by_cfg && use_item.is_enabled_by_cfg_self(self.db, self.crate_);
        let visitor = &mut *self.visitor;
        use_item.for_each_leaf_speck(
            &mut |use_path: Vec<SmolStr>,
                  alias: Option<SmolStr>,
                  is_star_import: bool,
                  offset_in_expansion: i32| {
                // Ignore `use self;`
                if alias.is_none() && matches!(use_path.as_slice(), [single] if single == "self") {
                    return;
                }
                let Some(name_in_scope) = alias.or_else(|| use_path.last().cloned()) else {
                    return;
                };
                let import = ImportLight {
                    use_path,
                    name_in_scope,
                    visibility: visibility.clone(),
                    offset_in_expansion,
                    is_deeply_enabled_by_cfg,
                    is_glob: is_star_import,
                    is_extern_crate: false,
                    is_macro_use: false,
                    is_prelude: has_prelude_import,
                };
                visitor.collect_import(&import);
            },
        );
    }

    fn collect_extern_crate(&mut self, extern_crate: RsStubNode<'_>) {
        let Some(name) = extern_crate.name() else {
            return;
        };
        let name_in_scope = extern_crate
            .alias()
            .and_then(|alias| alias.name())
            .unwrap_or(name);
        if name == "self" && name_in_scope == "self" {
            return;
        }
        let import = ImportLight {
            use_path: vec![SmolStr::new(name)],
            name_in_scope: SmolStr::new(name_in_scope),
            visibility: VisibilityLight::from(extern_crate),
            offset_in_expansion: -1,
            is_deeply_enabled_by_cfg: self.is_deeply_enabled_by_cfg
                && extern_crate.is_enabled_by_cfg_self(self.db, self.crate_),
            is_glob: false,
            is_extern_crate: true,
            is_macro_use: self.extern_crate_has_macro_use(extern_crate),
            is_prelude: false,
        };
        self.visitor.collect_import(&import);
    }

    fn collect_item(&mut self, item: RsStubNode<'_>, macro_index_in_parent: i32) {
        match item.kind() {
            SyntaxKind::ENUM_ITEM | SyntaxKind::MOD_ITEM | SyntaxKind::MOD_DECL_ITEM => {
                self.collect_mod_or_enum(item, macro_index_in_parent)
            }
            _ => self.collect_simple_item(item),
        }
    }

    fn collect_mod_or_enum(&mut self, item: RsStubNode<'_>, macro_index_in_parent: i32) {
        if item.payload().as_attribute_owner().is_none() {
            return;
        }
        let Some(name) = item.name() else {
            return;
        };

        let (has_macro_use, path_attribute) = match item.kind() {
            SyntaxKind::MOD_ITEM => (self.mod_item_has_macro_use(item), self.path_attribute(item)),
            SyntaxKind::MOD_DECL_ITEM => {
                (self.mod_decl_has_macro_use(item), self.path_attribute(item))
            }
            _ => (false, None),
        };
        let item_light = ModOrEnumItemLight {
            name: SmolStr::new(name),
            visibility: VisibilityLight::from(item),
            is_deeply_enabled_by_cfg: self.is_deeply_enabled_by_cfg
                && item.is_enabled_by_cfg_self(self.db, self.crate_),
            macro_index_in_parent,
            is_mod_item: item.kind() == SyntaxKind::MOD_ITEM,
            is_mod_decl: item.kind() == SyntaxKind::MOD_DECL_ITEM,
            has_macro_use,
            path_attribute,
        };
        self.visitor.collect_mod_or_enum_item(&item_light, item);
    }

    fn collect_simple_item(&mut self, item: RsStubNode<'_>) {
        let Some(item_light) = self.lower_simple_item(item) else {
            return;
        };
        self.visitor.collect_simple_item(&item_light);
    }

    fn lower_simple_item(&self, item: RsStubNode<'_>) -> Option<SimpleItemLight> {
        debug_assert!(!matches!(
            item.kind(),
            SyntaxKind::ENUM_ITEM | SyntaxKind::MOD_ITEM | SyntaxKind::MOD_DECL_ITEM
        ));
        item.payload().as_attribute_owner()?;

        let (proc_macro_name, proc_macro_kind) =
            if item.kind() == SyntaxKind::FUNCTION && self.is_proc_macro_def(item) {
                self.proc_macro_name_and_kind(item)
            } else {
                (None, None)
            };
        let name = proc_macro_name.or_else(|| item.name().map(SmolStr::new))?;

        Some(SimpleItemLight {
            name,
            visibility: VisibilityLight::from(item),
            is_deeply_enabled_by_cfg: self.is_deeply_enabled_by_cfg
                && item.is_enabled_by_cfg_self(self.db, self.crate_),
            namespaces: self.namespaces(item),
            is_trait: item.kind() == SyntaxKind::TRAIT_ITEM,
            proc_macro_kind,
        })
    }

    fn collect_macro_call(&mut self, call: RsStubNode<'_>, macro_index_in_parent: i32) {
        let is_call_deeply_enabled_by_cfg =
            self.is_deeply_enabled_by_cfg && call.is_enabled_by_cfg_self(self.db, self.crate_);
        if !is_call_deeply_enabled_by_cfg {
            return;
        }
        let RsStubPayload::MacroCall(stub) = call.payload() else {
            return;
        };
        let Some(body) = call
            .get_include_macro_argument(self.db, self.crate_)
            .or_else(|| stub.macro_body.as_deref().map(String::from))
        else {
            return;
        };
        let Some(path_stub) = call.path() else {
            return;
        };
        let Some(path) = path_stub.get_path_with_adjusted_dollar_crate() else {
            return;
        };
        let body_text_range = stub.body_text_range();
        let call_light = MacroCallLight {
            path,
            body,
            body_hash: stub.body_hash,
            macro_index_in_parent,
            path_offset_in_expansion: path_start_offset(path_stub),
            body_start_offset_in_expansion: body_text_range
                .map_or(-1, |range| offset_to_i32(range.start())),
            body_end_offset_in_expansion: body_text_range
                .map_or(-1, |range| offset_to_i32(range.end())),
        };
        self.visitor.collect_macro_call(&call_light, call);
    }

    fn collect_proc_macro_call(
        &mut self,
        item: RsStubNode<'_>,
        attrs_and_derives: &[AttrInfo<'_>],
        macro_index_in_parent: i32,
    ) {
        let is_call_deeply_enabled_by_cfg =
            self.is_deeply_enabled_by_cfg && item.is_enabled_by_cfg_self(self.db, self.crate_);
        if !is_call_deeply_enabled_by_cfg {
            return;
        }
        let Some(stub) = item.payload().as_attr_proc_macro_owner() else {
            return;
        };
        let Some(raw_body) = stub.stubbed_text() else {
            return;
        };
        let mut attrs = Vec::with_capacity(attrs_and_derives.len());
        for info in attrs_and_derives {
            let Some(attr_path) = info.attr.path() else {
                return;
            };
            let Some(path) = attr_path.get_path_with_adjusted_dollar_crate() else {
                return;
            };
            attrs.push(ProcMacroCallLightAttrInfo {
                path,
                index: info.index,
                path_start_offset_in_expansion: path_start_offset(attr_path),
            });
        }
        let has_attr_macro = attrs.iter().any(|attr| attr.index != -1);

        let payload = item.payload();
        let original_item = if has_attr_macro
            && payload.as_named().is_some()
            && RsProcMacroPsiUtil::can_fall_back_attr_macro_to_original_item_rs_attr_proc_macro_owner_stub(payload)
        {
            self.lower_simple_item(item)
        } else {
            None
        };
        // Impls are not named, but the item can fall back to them in the same way
        let original_impls = if has_attr_macro {
            let mut impls = self.lower_nested_impls(item);
            if item.kind() == SyntaxKind::IMPL_ITEM {
                impls.extend(self.lower_impl(item, self.is_deeply_enabled_by_cfg));
            }
            impls
        } else {
            Vec::new()
        };
        let body_start_offset = offset_to_i32(stub.start_offset());
        let body_len = i32::try_from(raw_body.len()).unwrap_or(i32::MAX);
        let call_light = ProcMacroCallLight {
            attrs,
            body: raw_body.to_owned(),
            body_hash: stub.stubbed_text_hash(),
            end_of_attrs_offset: offset_to_i32(stub.end_of_attrs_offset()),
            macro_index_in_parent,
            body_start_offset_in_expansion: body_start_offset,
            body_end_offset_in_expansion: body_start_offset.saturating_add(body_len),
            original_item,
            original_impls,
            fixup_rust_syntax_errors: has_attr_macro && item.kind() == SyntaxKind::FUNCTION,
        };
        self.visitor.collect_proc_macro_call(&call_light, item);
    }

    fn collect_macro_def(&mut self, def: RsStubNode<'_>, macro_index_in_parent: i32) {
        let is_def_deeply_enabled_by_cfg =
            self.is_deeply_enabled_by_cfg && def.is_enabled_by_cfg_self(self.db, self.crate_);
        if !is_def_deeply_enabled_by_cfg {
            return;
        }
        let RsStubPayload::Macro(stub) = def.payload() else {
            return;
        };
        let (Some(name), Some(body)) = (&stub.name, &stub.macro_body) else {
            return;
        };
        let crate_ = Some(self.crate_);
        let def_light = MacroDefLight {
            name: name.clone(),
            body: body.to_string(),
            body_hash: stub.body_hash,
            has_macro_export: HAS_MACRO_EXPORT_PROP.get_by_stub(self.db, def, crate_),
            has_local_inner_macros: HAS_MACRO_EXPORT_LOCAL_INNER_MACROS_PROP
                .get_by_stub(self.db, def, crate_),
            has_rustc_builtin_macro: HAS_RUSTC_BUILTIN_MACRO_PROP.get_by_stub(self.db, def, crate_),
            macro_index_in_parent,
        };
        self.visitor.collect_macro_def(&def_light);
    }

    fn collect_macro2_def(&mut self, def: RsStubNode<'_>) {
        let is_def_deeply_enabled_by_cfg =
            self.is_deeply_enabled_by_cfg && def.is_enabled_by_cfg_self(self.db, self.crate_);
        if !is_def_deeply_enabled_by_cfg {
            return;
        }
        let RsStubPayload::Macro2(stub) = def.payload() else {
            return;
        };
        let Some(name) = &stub.name else {
            return;
        };
        let def_light = Macro2DefLight {
            name: name.clone(),
            visibility: VisibilityLight::from(def),
            body: stub.macro_body.to_string(),
            body_hash: stub.body_hash,
            has_rustc_builtin_macro: MACRO2_HAS_RUSTC_BUILTIN_MACRO_PROP.get_by_stub(
                self.db,
                def,
                Some(self.crate_),
            ),
        };
        self.visitor.collect_macro2_def(&def_light);
    }

    /// `RsExternCrateItemStub.hasMacroUse`
    fn extern_crate_has_macro_use(&self, extern_crate: RsStubNode<'_>) -> bool {
        EXTERN_CRATE_HAS_MACRO_USE_PROP.get_by_stub(self.db, extern_crate, Some(self.crate_))
    }

    /// `RsModItemStub.hasMacroUse`
    fn mod_item_has_macro_use(&self, mod_item: RsStubNode<'_>) -> bool {
        MOD_ITEM_HAS_MACRO_USE_PROP.get_by_stub(self.db, mod_item, Some(self.crate_))
    }

    /// `RsModDeclItemStub.hasMacroUse`
    fn mod_decl_has_macro_use(&self, mod_decl: RsStubNode<'_>) -> bool {
        MOD_DECL_HAS_MACRO_USE_PROP.get_by_stub(self.db, mod_decl, Some(self.crate_))
    }

    fn path_attribute(&self, item: RsStubNode<'_>) -> Option<SmolStr> {
        item.get_query_attributes(self.db, Some(self.crate_), false)
            .lookup_string_value_for_key(self.db, "path")
            .map(SmolStr::from)
    }

    fn is_proc_macro_def(&self, function: RsStubNode<'_>) -> bool {
        IS_PROC_MACRO_DEF_PROP.get_by_stub(self.db, function, Some(self.crate_))
    }

    fn proc_macro_name_and_kind(
        &self,
        function: RsStubNode<'_>,
    ) -> (Option<SmolStr>, Option<RsProcMacroKind>) {
        let attributes = function.get_query_attributes(self.db, Some(self.crate_), false);
        let kind = RsProcMacroKind::from_def_attributes(self.db, &attributes);
        let name = attributes
            .get_first_arg_of_singular_attribute(self.db, "proc_macro_derive")
            .or_else(|| function.name().map(SmolStr::new));
        (name, kind)
    }

    fn has_prelude_import(&self, use_item: RsStubNode<'_>) -> bool {
        HAS_PRELUDE_IMPORT_PROP.get_by_stub(self.db, use_item, Some(self.crate_))
    }

    /// The namespaces of the element of `stub`, `StubElement.getNamespaces`.
    fn namespaces(&self, stub: RsStubNode<'_>) -> Namespaces {
        match stub.kind() {
            SyntaxKind::MOD_ITEM
            | SyntaxKind::MOD_DECL_ITEM
            | SyntaxKind::ENUM_ITEM
            | SyntaxKind::TRAIT_ITEM
            | SyntaxKind::TYPE_PARAMETER
            | SyntaxKind::TYPE_ALIAS => Namespaces::TYPES,

            SyntaxKind::CONSTANT => Namespaces::VALUES,
            SyntaxKind::FUNCTION => {
                if self.is_proc_macro_def(stub) {
                    Namespaces::MACROS
                } else {
                    Namespaces::VALUES
                }
            }

            SyntaxKind::ENUM_VARIANT => Namespaces::TYPES_N_VALUES,

            SyntaxKind::STRUCT_ITEM => {
                if stub.block_fields().is_none() {
                    Namespaces::TYPES_N_VALUES
                } else {
                    Namespaces::TYPES
                }
            }

            SyntaxKind::LIFETIME_PARAMETER => Namespaces::LIFETIMES,

            SyntaxKind::MACRO | SyntaxKind::MACRO_2 => Namespaces::MACROS,

            _ => Namespaces::TYPES_N_VALUES,
        }
    }
}

/// An attribute procedural macro owner stub viewed as an `RsAttrProcMacroOwnerPsiOrStub`.
struct StubAttrProcMacroOwner<'s, 'c> {
    stub: RsStubNode<'s>,
    crate_: &'c CrateRef,
}

impl<'s> RsAttributeOwnerPsiOrStub<RsStubNode<'s>> for StubAttrProcMacroOwner<'s, '_> {
    fn raw_meta_items(&self, _db: &RoverDb) -> impl Iterator<Item = RsStubNode<'s>> {
        self.stub.raw_meta_items().into_iter()
    }

    fn raw_outer_meta_items(&self, _db: &RoverDb) -> impl Iterator<Item = RsStubNode<'s>> {
        self.stub.raw_outer_meta_items().into_iter()
    }

    fn containing_crate(&self, _db: &RoverDb) -> CrateRef {
        self.crate_.clone()
    }
}

impl<'s> RsAttrProcMacroOwnerPsiOrStub<RsStubNode<'s>> for StubAttrProcMacroOwner<'s, '_> {}

fn path_start_offset(path: RsStubNode<'_>) -> i32 {
    path.path_stub().map_or_else(
        || offset_to_i32(path.text_range().start()),
        |stub| offset_to_i32(stub.start_offset),
    )
}

fn offset_to_i32(offset: TextSize) -> i32 {
    i32::try_from(u32::from(offset)).unwrap_or(i32::MAX)
}

pub trait ModVisitor {
    fn collect_simple_item(&mut self, item: &SimpleItemLight);
    fn collect_mod_or_enum_item(&mut self, item: &ModOrEnumItemLight, stub: RsStubNode<'_>);
    fn collect_import(&mut self, import: &ImportLight);
    fn collect_macro_call(&mut self, call: &MacroCallLight, stub: RsStubNode<'_>);
    fn collect_proc_macro_call(&mut self, call: &ProcMacroCallLight, stub: RsStubNode<'_>);
    fn collect_macro_def(&mut self, def: &MacroDefLight);
    fn collect_macro2_def(&mut self, def: &Macro2DefLight);
    fn collect_impl(&mut self, impl_: &ImplLight);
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

    fn collect_proc_macro_call(&mut self, call: &ProcMacroCallLight, stub: RsStubNode<'_>) {
        self.visitor1.collect_proc_macro_call(call, stub);
        self.visitor2.collect_proc_macro_call(call, stub);
    }

    fn collect_macro_def(&mut self, def: &MacroDefLight) {
        self.visitor1.collect_macro_def(def);
        self.visitor2.collect_macro_def(def);
    }

    fn collect_macro2_def(&mut self, def: &Macro2DefLight) {
        self.visitor1.collect_macro2_def(def);
        self.visitor2.collect_macro2_def(def);
    }

    fn collect_impl(&mut self, impl_: &ImplLight) {
        self.visitor1.collect_impl(impl_);
        self.visitor2.collect_impl(impl_);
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
        let Some(vis) = item.find_child_by_kind(SyntaxKind::VIS) else {
            return VisibilityLight::Private;
        };
        let RsStubPayload::Vis(vis_stub) = vis.payload() else {
            return VisibilityLight::Private;
        };
        match vis_stub.kind {
            RsVisStubKind::Pub => VisibilityLight::Public,
            RsVisStubKind::Crate => VisibilityLight::RestrictedCrate,
            RsVisStubKind::Restricted => {
                let Some(path) = vis.get_restricted_path() else {
                    return VisibilityLight::RestrictedCrate;
                };
                match path.as_slice() {
                    [] => VisibilityLight::RestrictedCrate,
                    [single] if single == "crate" => VisibilityLight::RestrictedCrate,
                    [single] if single == "self" => VisibilityLight::Private,
                    _ => VisibilityLight::Restricted { in_path: path },
                }
            }
        }
    }
}

impl Writeable for VisibilityLight {
    fn write_to(&self, data: &mut dyn Write) -> io::Result<()> {
        match self {
            VisibilityLight::Public => data.write_all(&[0]),
            VisibilityLight::RestrictedCrate => data.write_all(&[1]),
            VisibilityLight::Private => data.write_all(&[2]),
            VisibilityLight::Restricted { in_path } => {
                data.write_all(&[3])?;
                write_path(data, in_path)
            }
        }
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
        io_util::write_utf(data, &self.name)?;
        self.visibility.write_to(data)?;

        let mut flags = 0;
        if self.namespaces.contains(Namespaces::TYPES) {
            flags |= Self::NAMESPACE_TYPES_MASK;
        }
        if self.namespaces.contains(Namespaces::VALUES) {
            flags |= Self::NAMESPACE_VALUES_MASK;
        }
        if self.namespaces.contains(Namespaces::MACROS) {
            flags |= Self::NAMESPACE_MACROS_MASK;
        }
        if self.is_trait {
            flags |= Self::TRAIT_MASK;
        }
        if self.is_deeply_enabled_by_cfg {
            flags |= Self::IS_DEEPLY_ENABLED_BY_CFG_MASK;
        }
        data.write_all(&[flags])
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
        io_util::write_utf(data, &self.name)?;
        self.visibility.write_to(data)?;
        data.write_var_int(self.macro_index_in_parent)?;

        let mut flags = 0;
        if self.is_deeply_enabled_by_cfg {
            flags |= Self::IS_DEEPLY_ENABLED_BY_CFG_MASK;
        }
        if self.is_mod_item {
            flags |= Self::IS_MOD_ITEM_MASK;
        }
        if self.is_mod_decl {
            flags |= Self::IS_MOD_DECL_MASK;
        }
        if self.has_macro_use {
            flags |= Self::HAS_MACRO_USE_MASK;
        }
        if self.path_attribute.is_some() {
            flags |= Self::PATH_ATTRIBUTE_MASK;
        }
        data.write_all(&[flags])?;

        if let Some(path_attribute) = &self.path_attribute {
            io_util::write_utf(data, path_attribute)?;
        }
        Ok(())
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
        write_path(data, &self.use_path)?;
        io_util::write_utf(data, &self.name_in_scope)?;
        self.visibility.write_to(data)?;

        let mut flags = 0;
        if self.is_deeply_enabled_by_cfg {
            flags |= Self::IS_DEEPLY_ENABLED_BY_CFG_MASK;
        }
        if self.is_glob {
            flags |= Self::IS_GLOB_MASK;
        }
        if self.is_extern_crate {
            flags |= Self::IS_EXTERN_CRATE_MASK;
        }
        if self.is_macro_use {
            flags |= Self::IS_MACRO_USE_MASK;
        }
        if self.is_prelude {
            flags |= Self::IS_PRELUDE_MASK;
        }
        data.write_all(&[flags])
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
        write_path(data, &self.path)?;
        data.write_hash_code_nullable(self.body_hash.as_ref())?;
        data.write_var_int(self.macro_index_in_parent)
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
    /// The impls of the item (the item itself and the impls nested in its blocks) to fall back
    /// to if all the attribute macros are treated as identity ones.
    pub original_impls: Vec<ImplLight>,
    pub fixup_rust_syntax_errors: bool,
}

impl Writeable for ProcMacroCallLight {
    fn write_to(&self, data: &mut dyn Write) -> io::Result<()> {
        match &self.body_hash {
            Some(body_hash) => data.write_hash_code_nullable(Some(body_hash))?,
            None => io_util::write_utf(data, &self.body)?,
        }
        data.write_var_int(self.macro_index_in_parent)
    }
}

impl ProcMacroCallLight {
    /// Writes what the def map takes from the call besides its expansions: a change of the
    /// body that leaves this unchanged only changes the def map through the expansions. A body
    /// with `#[cfg_attr]` is written as a whole.
    pub fn write_structure_to(&self, data: &mut dyn Write) -> io::Result<()> {
        if self.body_hash.is_none() {
            io_util::write_utf(data, &self.body)?;
        }
        data.write_var_int(i32::try_from(self.attrs.len()).unwrap_or(i32::MAX))?;
        for attr in &self.attrs {
            write_path(data, &attr.path)?;
            data.write_var_int(attr.index)?;
        }
        match &self.original_item {
            Some(item) => {
                data.write_all(&[1])?;
                item.write_to(data)?;
            }
            None => data.write_all(&[0])?,
        }
        data.write_var_int(i32::try_from(self.original_impls.len()).unwrap_or(i32::MAX))?;
        for impl_ in &self.original_impls {
            impl_.write_to(data)?;
        }
        data.write_all(&[u8::from(self.fixup_rust_syntax_errors)])?;
        data.write_var_int(self.macro_index_in_parent)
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
        io_util::write_utf(data, &self.name)?;
        data.write_hash_code_nullable(self.body_hash.as_ref())?;
        data.write_var_int(self.macro_index_in_parent)?;

        let mut flags = 0;
        if self.has_macro_export {
            flags |= Self::HAS_MACRO_EXPORT_MASK;
        }
        if self.has_local_inner_macros {
            flags |= Self::HAS_LOCAL_INNER_MACROS_MASK;
        }
        if self.has_rustc_builtin_macro {
            flags |= Self::HAS_RUSTC_BUILTIN_MACRO_MASK;
        }
        data.write_all(&[flags])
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
        io_util::write_utf(data, &self.name)?;
        self.visibility.write_to(data)?;
        data.write_hash_code(&self.body_hash)?;
        data.write_all(&[u8::from(self.has_rustc_builtin_macro)])
    }
}

/// An inherent or trait impl, either declared directly in the module or nested in a block of
/// one of its items.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ImplLight {
    /// The fingerprints of the self type, see `TyFingerprint`.
    pub fingerprints: SmallVec<[SmolStr; 2]>,
    pub is_deeply_enabled_by_cfg: bool,
}

impl Writeable for ImplLight {
    fn write_to(&self, data: &mut dyn Write) -> io::Result<()> {
        data.write_all(&[self.fingerprints.len() as u8])?;
        for fingerprint in &self.fingerprints {
            io_util::write_utf(data, fingerprint)?;
        }
        data.write_all(&[u8::from(self.is_deeply_enabled_by_cfg)])
    }
}

fn write_path(data: &mut dyn Write, path: &[SmolStr]) -> io::Result<()> {
    for segment in path {
        io_util::write_utf(data, segment)?;
        // `DataOutput.writeChar(':')`
        data.write_all(&[0, b':'])?;
    }
    Ok(())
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
        matches!(
            self.kind(),
            SyntaxKind::MOD_DECL_ITEM
                | SyntaxKind::EXTERN_CRATE_ITEM
                | SyntaxKind::USE_ITEM
                | SyntaxKind::STRUCT_ITEM
                | SyntaxKind::ENUM_ITEM
                | SyntaxKind::MOD_ITEM
                | SyntaxKind::TRAIT_ITEM
                | SyntaxKind::IMPL_ITEM
                | SyntaxKind::TRAIT_ALIAS
                | SyntaxKind::FUNCTION
                | SyntaxKind::CONSTANT
                | SyntaxKind::TYPE_ALIAS
                | SyntaxKind::FOREIGN_MOD_ITEM
                | SyntaxKind::MACRO
                | SyntaxKind::MACRO_2
                | SyntaxKind::MACRO_CALL
        )
    }
}
