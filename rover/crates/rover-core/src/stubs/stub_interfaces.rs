//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/stubs/StubInterfaces.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/stubs/RsProcMacroStubInfo.kt

use std::sync::LazyLock;

use rover_base::bundle::BUILTIN_ATTRIBUTES_JSON;
use rover_base::stdext::HashCode;
use rover_base::text::TextSize;
use rover_syntax::generated::SyntaxKind::{self, *};
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::token_type::RS_COMMENTS;
use rustc_hash::FxHashSet;
use smol_str::SmolStr;

use crate::psi::builtin_attributes::{
    RS_BUILTIN_TOOL_ATTRIBUTES, RS_PRELUDE_BUILTIN_ATTRIBUTE_MACROS,
    prelude_builtin_attribute_macro,
};

pub trait RsNamedStub {
    fn name(&self) -> Option<&str>;
}

/// Attribute properties stored in stubs because checking a flag is much cheaper than traversing
/// the attributes.
pub trait RsAttributeOwnerStub {
    /// The [`CommonStubAttrFlags`] bits (and the bits of the owner specific flag set).
    fn attr_flags(&self) -> u32;

    fn has_attrs(&self) -> bool {
        self.attr_flags() & CommonStubAttrFlags::HAS_ATTRS != 0
    }

    /// `#[cfg()]`
    fn may_have_cfg(&self) -> bool {
        self.attr_flags() & CommonStubAttrFlags::MAY_HAVE_CFG != 0
    }

    /// `#[cfg_attr()]`
    fn has_cfg_attr(&self) -> bool {
        self.attr_flags() & CommonStubAttrFlags::HAS_CFG_ATTR != 0
    }

    /// `#[derive(FooBar)]`
    fn may_have_custom_derive(&self) -> bool {
        self.attr_flags() & CommonStubAttrFlags::MAY_HAVE_CUSTOM_DERIVE != 0
    }

    /// `#[foobar]`
    fn may_have_custom_attrs(&self) -> bool {
        self.attr_flags() & CommonStubAttrFlags::MAY_HAVE_CUSTOM_ATTRS != 0
    }

    /// `#[derive(Clone)]` with an imported `Clone` derive macro.
    fn may_have_shadowed_std_derive(&self) -> bool {
        self.attr_flags() & CommonStubAttrFlags::MAY_HAVE_SHADOWED_STD_DERIVE != 0
    }
}

/// The stub of an element that can hold attribute or derive procedural macro attributes.
pub trait RsAttrProcMacroOwnerStub: RsAttributeOwnerStub {
    fn proc_macro_info(&self) -> Option<&RsProcMacroStubInfo>;

    /// The text of the item, used for proc macro expansion. Present if
    /// [`RsAttributeOwnerStub::may_have_custom_derive`] or
    /// [`RsAttributeOwnerStub::may_have_custom_attrs`].
    fn stubbed_text(&self) -> Option<&str> {
        self.proc_macro_info().map(|info| &*info.stubbed_text)
    }

    /// The hash of [`RsAttrProcMacroOwnerStub::stubbed_text`]. Present if the text is and
    /// there are no `cfg_attr` attributes.
    fn stubbed_text_hash(&self) -> Option<HashCode> {
        self.proc_macro_info()
            .and_then(|info| info.stubbed_text_hash)
    }

    /// The offset, relative to the item start, of the first keyword after the outer attributes,
    /// docs and comments. Zero if there is no stubbed text.
    fn end_of_attrs_offset(&self) -> TextSize {
        self.proc_macro_info()
            .map_or(TextSize::new(0), |info| info.end_of_attrs_offset)
    }

    /// The absolute start offset of the item.
    fn start_offset(&self) -> TextSize {
        self.proc_macro_info()
            .map_or(TextSize::new(0), |info| info.start_offset)
    }
}

/// The data of an attribute procedural macro owner needed to expand its macros from stubs.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsProcMacroStubInfo {
    pub stubbed_text: Box<str>,
    pub stubbed_text_hash: Option<HashCode>,
    pub end_of_attrs_offset: TextSize,
    pub start_offset: TextSize,
}

impl RsProcMacroStubInfo {
    /// The proc macro data of `owner` if `flags` say that it may have custom derives or
    /// attributes, `RsAttrProcMacroOwnerStub.extractTextAndOffset`.
    pub fn extract_text_and_offset(
        flags: u32,
        owner: &SyntaxNode,
    ) -> Option<Box<RsProcMacroStubInfo>> {
        let is_proc_macro = flags
            & (CommonStubAttrFlags::MAY_HAVE_CUSTOM_DERIVE
                | CommonStubAttrFlags::MAY_HAVE_CUSTOM_ATTRS)
            != 0;
        if !is_proc_macro {
            return None;
        }
        let stubbed_text = owner.text();
        // The hash depends on the cfg configuration if there are `cfg_attr` attributes.
        let stubbed_text_hash = (flags & CommonStubAttrFlags::HAS_CFG_ATTR == 0)
            .then(|| HashCode::compute(&stubbed_text));
        Some(Box::new(RsProcMacroStubInfo {
            stubbed_text: stubbed_text.into_boxed_str(),
            stubbed_text_hash,
            end_of_attrs_offset: end_of_attrs_offset(owner),
            start_offset: owner.text_range().start(),
        }))
    }
}

/// `RsAttrProcMacroOwner.endOfAttrsOffset`
fn end_of_attrs_offset(owner: &SyntaxNode) -> TextSize {
    owner
        .children_with_tokens()
        .find(|child| {
            let kind = child.kind();
            !matches!(
                SyntaxKind::from_raw(kind),
                Some(OUTER_ATTR | INNER_ATTR | WHITE_SPACE)
            ) && !RS_COMMENTS.contains(kind)
        })
        .map_or(TextSize::new(0), |child| {
            child.text_range().start() - owner.text_range().start()
        })
}

pub struct CommonStubAttrFlags;

impl CommonStubAttrFlags {
    pub const HAS_ATTRS: u32 = 1 << 0;
    pub const MAY_HAVE_CFG: u32 = 1 << 1;
    pub const HAS_CFG_ATTR: u32 = 1 << 2;
    pub const MAY_HAVE_CUSTOM_DERIVE: u32 = 1 << 3;
    pub const MAY_HAVE_CUSTOM_ATTRS: u32 = 1 << 4;
    /// `#[derive(Clone)]` where `Clone` may be a custom derive macro imported in the scope of
    /// the item, which shadows the std one.
    pub const MAY_HAVE_SHADOWED_STD_DERIVE: u32 = 1 << 5;
    /// The first bit available to flag sets extending this one.
    pub(crate) const NEXT_BIT: u32 = 6;
}

pub struct ModStubAttrFlags;

impl ModStubAttrFlags {
    pub const MAY_HAVE_MACRO_USE: u32 = 1 << CommonStubAttrFlags::NEXT_BIT;
    pub(crate) const NEXT_BIT: u32 = CommonStubAttrFlags::NEXT_BIT + 1;
}

pub struct FileStubAttrFlags;

impl FileStubAttrFlags {
    pub const MAY_HAVE_STDLIB_ATTRIBUTES: u32 = 1 << ModStubAttrFlags::NEXT_BIT;
    pub const MAY_HAVE_RECURSION_LIMIT: u32 = 1 << (ModStubAttrFlags::NEXT_BIT + 1);
}

pub struct FunctionStubAttrFlags;

impl FunctionStubAttrFlags {
    pub const MAY_BE_PROC_MACRO_DEF: u32 = 1 << CommonStubAttrFlags::NEXT_BIT;
    pub(crate) const NEXT_BIT: u32 = CommonStubAttrFlags::NEXT_BIT + 1;
}

pub struct UseItemStubAttrFlags;

impl UseItemStubAttrFlags {
    pub const MAY_HAVE_PRELUDE_IMPORT: u32 = 1 << CommonStubAttrFlags::NEXT_BIT;
}

pub struct MacroStubAttrFlags;

impl MacroStubAttrFlags {
    pub const MAY_HAVE_MACRO_EXPORT: u32 = 1 << CommonStubAttrFlags::NEXT_BIT;
    pub const MAY_HAVE_MACRO_EXPORT_LOCAL_INNER_MACROS: u32 =
        1 << (CommonStubAttrFlags::NEXT_BIT + 1);
    pub const MAY_HAVE_RUSTC_BUILTIN_MACRO: u32 = 1 << (CommonStubAttrFlags::NEXT_BIT + 2);
}

pub struct Macro2StubAttrFlags;

impl Macro2StubAttrFlags {
    pub const MAY_HAVE_RUSTC_BUILTIN_MACRO: u32 = 1 << CommonStubAttrFlags::NEXT_BIT;
}

pub struct ImplStubAttrFlags;

impl ImplStubAttrFlags {
    pub const MAY_BE_RESERVATION_IMPL: u32 = 1 << CommonStubAttrFlags::NEXT_BIT;
    pub(crate) const NEXT_BIT: u32 = CommonStubAttrFlags::NEXT_BIT + 1;
}

/// Selects the owner specific flags [`extract_flags`] computes in addition to the
/// [`CommonStubAttrFlags`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StubAttrFlagsKind {
    Common,
    Mod,
    File,
    Function,
    UseItem,
    Macro,
    Macro2,
    Impl,
}

/// The attribute flags of `owner`, computed from its attributes with `cfg_attr` attributes
/// flattened, `RsAttributeOwnerStub.extractFlags(element, bitflagsKind)`.
pub fn extract_flags_of(owner: &SyntaxNode, kind: StubAttrFlagsKind) -> u32 {
    let meta_items = traversed_raw_attributes(owner, true);
    let mut flags = extract_flags(meta_items.iter().cloned(), kind);
    if has_shadowed_std_derive(owner, &meta_items) {
        flags |= CommonStubAttrFlags::MAY_HAVE_CUSTOM_DERIVE
            | CommonStubAttrFlags::MAY_HAVE_SHADOWED_STD_DERIVE;
    }
    flags
}

/// Whether `owner` derives a std trait whose name is imported in the scope of `owner` from
/// somewhere else than the standard library, like `Clone` in
///
/// ```ignore
/// use my_derives::Clone;
///
/// #[derive(Clone)]
/// struct S;
/// ```
///
/// The imported derive macro takes priority over the std one from the prelude. Glob imports
/// are not taken into account.
pub(crate) fn has_shadowed_std_derive(owner: &SyntaxNode, meta_items: &[SyntaxNode]) -> bool {
    if !matches!(
        SyntaxKind::from_raw(owner.kind()),
        Some(STRUCT_ITEM | ENUM_ITEM)
    ) {
        return false;
    }
    let derived: Vec<SmolStr> = meta_items
        .iter()
        .filter(|meta| meta_item_attribute_name(meta).as_deref() == Some("derive"))
        .flat_map(meta_item_args_list)
        .filter_map(|derive| meta_item_name(&derive))
        .filter(|name| is_std_derivable_trait(name))
        .collect();
    if derived.is_empty() {
        return false;
    }
    for scope in owner.ancestors().skip(1) {
        let kind = SyntaxKind::from_raw(scope.kind());
        if !matches!(kind, Some(FILE | MOD_ITEM | BLOCK)) {
            continue;
        }
        let shadowed = children_of_kind(&scope, USE_ITEM).any(|use_item| {
            child_of_kind(&use_item, USE_SPECK)
                .is_some_and(|speck| use_speck_imports_non_std(&speck, None, &derived))
        });
        if shadowed {
            return true;
        }
        if kind != Some(BLOCK) {
            return false;
        }
    }
    false
}

/// Whether the use speck imports one of `names` from outside of the standard library. `root` is
/// the first path segment of the enclosing use group, if any.
fn use_speck_imports_non_std(
    speck: &SyntaxNode,
    root: Option<&SmolStr>,
    names: &[SmolStr],
) -> bool {
    let path = child_of_kind(speck, PATH);
    let own_root = path
        .as_ref()
        .and_then(|path| path_reference_name(&base_path(path)));
    let Some(root) = root.or(own_root.as_ref()) else {
        return false;
    };
    if let Some(group) = child_of_kind(speck, USE_GROUP) {
        return children_of_kind(&group, USE_SPECK)
            .any(|nested| use_speck_imports_non_std(&nested, Some(root), names));
    }
    let imported = match child_of_kind(speck, ALIAS) {
        Some(alias) => identifier_name(&alias),
        None => path.as_ref().and_then(path_reference_name),
    };
    imported.is_some_and(|name| names.contains(&name))
        && !matches!(root.as_str(), "std" | "core" | "alloc")
}

/// The attribute flags described by `meta_items`, `RsAttributeOwnerStub.extractFlags(attrs,
/// bitflagsKind)`.
pub fn extract_flags(
    meta_items: impl IntoIterator<Item = SyntaxNode>,
    kind: StubAttrFlagsKind,
) -> u32 {
    let mut has_attrs = false;
    let mut has_cfg = false;
    let mut has_cfg_attr = false;
    let mut has_custom_derive = false;
    let mut has_custom_attrs = false;
    let mut has_macro_use = false;
    let mut has_stdlib_attrs = false;
    let mut has_recursion_limit = false;
    let mut is_proc_macro_def = false;
    let mut is_prelude_import = false;
    let mut has_macro_export = false;
    let mut has_macro_export_local_inner_macros = false;
    let mut has_rustc_builtin_macro = false;
    let mut is_reservation_impl = false;

    for meta in meta_items {
        has_attrs = true;
        let Some(path) = child_of_kind(&meta, PATH) else {
            continue;
        };
        let is_qualified = has_token(&path, COLONCOLON);
        let name = if is_qualified {
            prelude_builtin_attribute_macro_of_path(&path).map(SmolStr::new_static)
        } else {
            path_reference_name(&path)
        };
        let Some(name) = name else {
            // `foo::bar` or `::foo`
            let base_path = base_path(&path);
            if is_qualified
                && base_path != path
                && path_reference_name(&base_path)
                    .is_none_or(|name| !RS_BUILTIN_TOOL_ATTRIBUTES.contains(&name.as_str()))
            {
                has_custom_attrs = true;
            }
            continue;
        };
        match name.as_str() {
            "cfg" => has_cfg = true,
            "cfg_attr" => has_cfg_attr = true,
            "derive" => {
                has_custom_derive = has_custom_derive
                    || meta_item_args_list(&meta).iter().any(|item| {
                        meta_item_name(item).is_none_or(|name| !is_std_derivable_trait(&name))
                    });
            }
            "macro_use" => has_macro_use = true,
            "no_std" | "no_core" => has_stdlib_attrs = true,
            "recursion_limit" => has_recursion_limit = true,
            "proc_macro" | "proc_macro_attribute" | "proc_macro_derive" => is_proc_macro_def = true,
            "prelude_import" => is_prelude_import = true,
            "macro_export" => {
                has_macro_export = true;
                has_macro_export_local_inner_macros = has_macro_export_local_inner_macros
                    || meta_item_args_list(&meta)
                        .iter()
                        .any(|item| meta_item_name(item).as_deref() == Some("local_inner_macros"));
            }
            "rustc_builtin_macro" => has_rustc_builtin_macro = true,
            "rustc_reservation_impl" => is_reservation_impl = true,
            name if !RS_BUILTIN_ATTRIBUTES.contains(name) => has_custom_attrs = true,
            _ => {}
        }
    }

    let mut flags = 0;
    set(&mut flags, CommonStubAttrFlags::HAS_ATTRS, has_attrs);
    set(&mut flags, CommonStubAttrFlags::MAY_HAVE_CFG, has_cfg);
    set(&mut flags, CommonStubAttrFlags::HAS_CFG_ATTR, has_cfg_attr);
    set(
        &mut flags,
        CommonStubAttrFlags::MAY_HAVE_CUSTOM_DERIVE,
        has_custom_derive,
    );
    set(
        &mut flags,
        CommonStubAttrFlags::MAY_HAVE_CUSTOM_ATTRS,
        has_custom_attrs,
    );
    match kind {
        StubAttrFlagsKind::Common => {}
        StubAttrFlagsKind::Mod => set(
            &mut flags,
            ModStubAttrFlags::MAY_HAVE_MACRO_USE,
            has_macro_use,
        ),
        StubAttrFlagsKind::File => {
            set(
                &mut flags,
                ModStubAttrFlags::MAY_HAVE_MACRO_USE,
                has_macro_use,
            );
            set(
                &mut flags,
                FileStubAttrFlags::MAY_HAVE_STDLIB_ATTRIBUTES,
                has_stdlib_attrs,
            );
            set(
                &mut flags,
                FileStubAttrFlags::MAY_HAVE_RECURSION_LIMIT,
                has_recursion_limit,
            );
        }
        StubAttrFlagsKind::Function => set(
            &mut flags,
            FunctionStubAttrFlags::MAY_BE_PROC_MACRO_DEF,
            is_proc_macro_def,
        ),
        StubAttrFlagsKind::UseItem => set(
            &mut flags,
            UseItemStubAttrFlags::MAY_HAVE_PRELUDE_IMPORT,
            is_prelude_import,
        ),
        StubAttrFlagsKind::Macro => {
            set(
                &mut flags,
                MacroStubAttrFlags::MAY_HAVE_MACRO_EXPORT,
                has_macro_export,
            );
            set(
                &mut flags,
                MacroStubAttrFlags::MAY_HAVE_MACRO_EXPORT_LOCAL_INNER_MACROS,
                has_macro_export_local_inner_macros,
            );
            set(
                &mut flags,
                MacroStubAttrFlags::MAY_HAVE_RUSTC_BUILTIN_MACRO,
                has_rustc_builtin_macro,
            );
        }
        StubAttrFlagsKind::Macro2 => set(
            &mut flags,
            Macro2StubAttrFlags::MAY_HAVE_RUSTC_BUILTIN_MACRO,
            has_rustc_builtin_macro,
        ),
        StubAttrFlagsKind::Impl => set(
            &mut flags,
            ImplStubAttrFlags::MAY_BE_RESERVATION_IMPL,
            is_reservation_impl,
        ),
    }
    flags
}

pub(crate) fn set(flags: &mut u32, mask: u32, value: bool) {
    if value {
        *flags |= mask;
    } else {
        *flags &= !mask;
    }
}

/// Whether `name` is a built-in attribute macro of the std prelude that an attribute macro of
/// the `macro_use` prelude can shadow. `derive` is excluded: its arguments are always
/// processed as derives.
pub fn is_shadowable_builtin_attribute(name: &str) -> bool {
    name != "derive" && RS_PRELUDE_BUILTIN_ATTRIBUTE_MACROS.contains(&name)
}

/// The derivable std traits, the `isStd` entries of `KNOWN_DERIVABLE_TRAITS`.
fn is_std_derivable_trait(name: &str) -> bool {
    matches!(
        name,
        "Clone" | "Copy" | "Debug" | "Default" | "Hash" | "PartialEq" | "Eq" | "PartialOrd" | "Ord"
    )
}

/// The names of the builtin attributes and of the std attribute proc macros, the keys of
/// `RS_BUILTIN_ATTRIBUTES`.
static RS_BUILTIN_ATTRIBUTES: LazyLock<FxHashSet<SmolStr>> = LazyLock::new(|| {
    let mut names: FxHashSet<SmolStr> =
        match serde_json::from_str::<serde_json::Value>(BUILTIN_ATTRIBUTES_JSON) {
            Ok(serde_json::Value::Array(attributes)) => attributes
                .iter()
                .filter_map(|attribute| attribute.get("name")?.as_str().map(SmolStr::new))
                .collect(),
            _ => {
                tracing::error!("malformed builtin-attributes.json");
                FxHashSet::default()
            }
        };
    names.extend(
        [
            "simd_test",
            "assert_instr",
            "derive",
            "derive_const",
            "test",
            "bench",
            "test_case",
            "global_allocator",
            "alloc_error_handler",
            "cfg_accessible",
        ]
        .map(SmolStr::new_static),
    );
    names
});

// Syntax helpers shared by the stub builder: the stub-less counterparts of the PSI accessors the
// stubs cache.

pub(crate) fn child_of_kind(node: &SyntaxNode, kind: SyntaxKind) -> Option<SyntaxNode> {
    node.children().find(|child| child.kind() == kind.raw())
}

pub(crate) fn children_of_kind(
    node: &SyntaxNode,
    kind: SyntaxKind,
) -> impl Iterator<Item = SyntaxNode> + use<> {
    node.children()
        .filter(move |child| child.kind() == kind.raw())
}

pub(crate) fn token_text(node: &SyntaxNode, kind: SyntaxKind) -> Option<SmolStr> {
    node.children_with_tokens().find_map(|child| match child {
        SyntaxElement::Token(token) if token.kind() == kind.raw() => {
            Some(SmolStr::new(token.text()))
        }
        _ => None,
    })
}

pub(crate) fn has_token(node: &SyntaxNode, kind: SyntaxKind) -> bool {
    node.children_with_tokens().any(|child| {
        child
            .as_token()
            .is_some_and(|token| token.kind() == kind.raw())
    })
}

/// The text of an identifier without the raw identifier prefix, `unescapedText`.
pub(crate) fn unescape_identifier(text: &str) -> SmolStr {
    SmolStr::new(text.strip_prefix("r#").unwrap_or(text))
}

/// The unescaped text of the `IDENTIFIER` child of a named element.
pub(crate) fn identifier_name(node: &SyntaxNode) -> Option<SmolStr> {
    token_text(node, IDENTIFIER).map(|text| unescape_identifier(&text))
}

/// `RsPath.referenceName`
pub(crate) fn path_reference_name(path: &SyntaxNode) -> Option<SmolStr> {
    node_path_kind_token(path).map(|(kind, text)| {
        if kind == IDENTIFIER {
            unescape_identifier(&text)
        } else {
            text
        }
    })
}

/// The first child token of a path that names it (`RS_PATH_KINDS`).
pub(crate) fn node_path_kind_token(path: &SyntaxNode) -> Option<(SyntaxKind, SmolStr)> {
    path.children_with_tokens().find_map(|child| {
        let token = child.as_token()?;
        let kind = SyntaxKind::from_raw(token.kind())?;
        matches!(kind, IDENTIFIER | SELF | SUPER | CSELF | CRATE)
            .then(|| (kind, SmolStr::new(token.text())))
    })
}

/// The innermost qualifier of a path, `RsPath.basePath()`.
pub(crate) fn base_path(path: &SyntaxNode) -> SyntaxNode {
    let mut path = path.clone();
    while let Some(qualifier) = child_of_kind(&path, PATH) {
        path = qualifier;
    }
    path
}

/// `RsMetaItem.name`: the reference name of a path without `::`.
pub(crate) fn meta_item_name(meta: &SyntaxNode) -> Option<SmolStr> {
    let path = child_of_kind(meta, PATH)?;
    if has_token(&path, COLONCOLON) {
        return None;
    }
    path_reference_name(&path)
}

/// [`meta_item_name`], or the name of the built-in attribute macro if the path goes through a
/// standard prelude (`::core::prelude::v1::derive`).
pub(crate) fn meta_item_attribute_name(meta: &SyntaxNode) -> Option<SmolStr> {
    let path = child_of_kind(meta, PATH)?;
    if !has_token(&path, COLONCOLON) {
        return path_reference_name(&path);
    }
    prelude_builtin_attribute_macro_of_path(&path).map(SmolStr::new_static)
}

/// The built-in attribute macro that `path` refers to through a standard prelude.
fn prelude_builtin_attribute_macro_of_path(path: &SyntaxNode) -> Option<&'static str> {
    let mut segments = Vec::new();
    let mut segment = Some(path.clone());
    while let Some(path) = segment {
        if segments.len() == 4 {
            return None;
        }
        segments.push(path_reference_name(&path)?);
        segment = child_of_kind(&path, PATH);
    }
    segments.reverse();
    prelude_builtin_attribute_macro(&segments)
}

/// `RsMetaItem.metaItemArgsList`
pub(crate) fn meta_item_args_list(meta: &SyntaxNode) -> Vec<SyntaxNode> {
    child_of_kind(meta, META_ITEM_ARGS)
        .map(|args| children_of_kind(&args, META_ITEM).collect())
        .unwrap_or_default()
}

/// The meta items of the attributes of `owner`, `RsInnerAttributeOwnerRegistry.rawMetaItems`.
/// Inner attributes of functions live in the body block and those of traits and impls in their
/// members.
pub(crate) fn raw_meta_items(owner: &SyntaxNode) -> Vec<SyntaxNode> {
    let attrs: Vec<SyntaxNode> = match inner_attrs_holder_kind(owner) {
        Some(holder_kind) => {
            let outer = children_of_kind(owner, OUTER_ATTR);
            let inner = child_of_kind(owner, holder_kind)
                .map(|holder| children_of_kind(&holder, INNER_ATTR).collect::<Vec<_>>())
                .unwrap_or_default();
            outer.chain(inner).collect()
        }
        None => owner
            .children()
            .filter(|child| {
                matches!(
                    SyntaxKind::from_raw(child.kind()),
                    Some(OUTER_ATTR | INNER_ATTR)
                )
            })
            .collect(),
    };
    attrs
        .iter()
        .filter_map(|attr| child_of_kind(attr, META_ITEM))
        .collect()
}

/// The meta items of the outer attributes of `owner`.
pub(crate) fn raw_outer_meta_items(owner: &SyntaxNode) -> Vec<SyntaxNode> {
    children_of_kind(owner, OUTER_ATTR)
        .filter_map(|attr| child_of_kind(&attr, META_ITEM))
        .collect()
}

/// The kind of the child holding the inner attributes of an owner whose inner attributes are
/// not its direct children.
pub(crate) fn inner_attrs_holder_kind(owner: &SyntaxNode) -> Option<SyntaxKind> {
    match SyntaxKind::from_raw(owner.kind())? {
        FUNCTION => Some(BLOCK),
        IMPL_ITEM | TRAIT_ITEM => Some(MEMBERS),
        _ => None,
    }
}

/// `RsDocAndAttributeOwner.getTraversedRawAttributes`: the raw meta items with the attributes
/// under `cfg_attr` flattened.
pub(crate) fn traversed_raw_attributes(
    owner: &SyntaxNode,
    with_cfg_attr_attribute: bool,
) -> Vec<SyntaxNode> {
    flatten_cfg_attrs(raw_meta_items(owner), with_cfg_attr_attribute)
}

/// `withFlattenCfgAttrsAttributes`
pub(crate) fn flatten_cfg_attrs(
    meta_items: impl IntoIterator<Item = SyntaxNode>,
    with_cfg_attr_attribute: bool,
) -> Vec<SyntaxNode> {
    let mut result = Vec::new();
    for meta in meta_items {
        if meta_item_name(&meta).as_deref() == Some("cfg_attr") {
            let nested = meta_item_args_list(&meta);
            if with_cfg_attr_attribute {
                result.push(meta);
            }
            result.extend(nested.into_iter().skip(1));
        } else {
            result.push(meta);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use rover_base::ids::FileId;
    use rover_syntax::parser::parse_file;

    use super::*;

    fn shadowed_std_derives(text: &str) -> Vec<SmolStr> {
        let root = parse_file(text, FileId(0)).syntax_node();
        root.descendants()
            .filter(|node| matches!(SyntaxKind::from_raw(node.kind()), Some(STRUCT_ITEM)))
            .filter(|node| has_shadowed_std_derive(node, &traversed_raw_attributes(node, true)))
            .filter_map(|node| identifier_name(&node))
            .collect()
    }

    #[test]
    fn std_derives_shadowed_by_imports_in_scope() {
        let text = r#"
            use derives::Clone;
            use std::fmt::Debug;
            use other::{nested::Hash as Hash, Default as D};

            #[derive(Clone)] struct A;
            #[derive(Debug)] struct B;
            #[derive(Hash)] struct C;
            #[derive(Default)] struct D;
            #[cfg_attr(unix, derive(Clone))] struct E;
            #[derive(Serialize)] struct F;

            mod inner {
                #[derive(Clone)] struct G;
                fn f() {
                    use super::Eq;
                    { #[derive(Eq)] struct H; }
                }
            }
        "#;
        assert_eq!(shadowed_std_derives(text), ["A", "C", "E", "H"]);
    }
}
