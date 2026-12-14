//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ProcMacroAttribute.kt

use std::sync::Arc;

use rover_cargo::project::workspace::PackageOrigin;
use rover_db::RoverDb;
use rover_db::cache::{CacheNs, Deps};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsMetaItem;

use crate::crate_::{
    Crate, CrateExt, CrateGraphServiceExt, CratePersistentId, CrateRef, crate_cache_key,
};
use crate::macros::proc::ProcMacroApplicationService;
use crate::psi::custom_attributes::CustomAttributes;
use crate::psi::element::{PsiElement, PsiNode};
use crate::psi::ext::{
    EXTERN_CRATE_HAS_MACRO_USE_PROP, RsAttrProcMacroOwner, RsDocAndAttributeOwner,
    RsDocAndAttributeOwnerCfgEvaluatorExt, RsDocAndAttributeOwnerExt,
    RsDocAndAttributeOwnerRsStubNodeExt, RsElementExt, RsMetaItemRsMetaItemPsiOrStubExt,
};
use crate::psi::hardcoded_proc_macro_properties::KnownProcMacroKind;
use crate::psi::rs_proc_macro_kind::RsProcMacroKind;
use crate::psi::rs_proc_macro_psi_util::RsProcMacroPsiUtil;
use crate::resolve2::FacadeResolveRsMetaItemExt;
use crate::resolve2::crate_def_map::CrateDefMap;
use crate::resolve2::def_collector::MacroDefInfo;
use crate::resolve2::def_map_service::DefMapServiceExt;
use crate::stubs::common::{
    RsAttrProcMacroOwnerPsiOrStub, RsAttributeOwnerPsiOrStub, RsMetaItemPsiOrStub,
};
use crate::stubs::stub_implementations::{RsStubNode, RsStubPayload};
use crate::stubs::stub_interfaces::{RsAttributeOwnerStub, is_shadowable_builtin_attribute};
use crate::utils::evaluation::CfgEvaluator;

/// Tells whether some item (an `RsAttrProcMacroOwner`) is a procedural macro call or not.
/// Use `RsAttrProcMacroOwner::proc_macro_attribute` to get its value for some item.
///
/// # Examples
///
/// This function is an attribute procedural macro call (i.e. it is [`ProcMacroAttribute::Attr`]).
///
/// ```ignore
/// #[foobar]
/// fn main() {}
/// ```
///
/// This function is not an attribute procedural macro because `no_mangle` is a built-in
/// attribute (see `RS_BUILTIN_ATTRIBUTES`).
///
/// ```ignore
/// #[no_mangle]
/// fn foo() {}
/// ```
///
/// This function is not an attribute procedural macro because `rustfmt` is a built-in tool (see
/// `RS_BUILTIN_TOOL_ATTRIBUTES`).
///
/// ```ignore
/// #[rustfmt::skip]
/// fn main() {}
/// ```
///
/// This struct is not an attribute procedural macro, but it has a custom derive macro call (i.e.
/// it is [`ProcMacroAttribute::Derive`]) because a procedural macro attribute cannot be after a
/// derive attribute.
///
/// ```ignore
/// #[derive(Foobar)]
/// #[baz]
/// struct S;
/// ```
///
/// This function is not considered a macro because the `tokio::main` macro is hardcoded to be
/// treated as a built-in attribute (see `RS_HARDCODED_PROC_MACRO_ATTRIBUTES`).
///
/// ```ignore
/// #[tokio::main]
/// fn main() {}
/// ```
///
/// This struct is considered an attribute procedural macro call (i.e. it is
/// [`ProcMacroAttribute::Attr`]), but `rustc` treats this struct as just a struct with a custom
/// derive `serde::Deserialize` and a helper attribute `serde(deny_unknown_fields)`. We
/// intentionally don't support such `rustc` behavior because it is too hard to implement, and it
/// is going to be deprecated (see <https://github.com/rust-lang/rust/issues/79202>).
///
/// ```ignore
/// #[serde(deny_unknown_fields)]
/// #[derive(serde::Deserialize)]
/// struct S;
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ProcMacroAttribute<T> {
    /// The item has no attribute procedural macros, but may have custom derive attributes.
    Derive { derives: Vec<T> },
    /// The item has an attribute procedural macro call, `attr`.
    Attr {
        attr: T,
        /// The index of `attr` (starting from 0) in the `query_attributes` of the attribute
        /// owner.
        index: usize,
    },
}

impl<T> ProcMacroAttribute<T> {
    pub fn attr(&self) -> Option<&T> {
        match self {
            ProcMacroAttribute::Derive { .. } => None,
            ProcMacroAttribute::Attr { attr, .. } => Some(attr),
        }
    }
}

impl<T: RsMetaItemPsiOrStub> ProcMacroAttribute<T> {
    /// Internal utility.
    ///
    /// Differs from [`ProcMacroAttribute::get_proc_macro_attribute`] in that it does not take
    /// into account hardcoded macro attributes (`RS_HARDCODED_PROC_MACRO_ATTRIBUTES`).
    ///
    /// `stub` is the attribute stub of `owner`: its `attribute_stub` if `owner` is a PSI element,
    /// or `owner` itself if it is a stub.
    pub fn get_proc_macro_attribute_without_resolve(
        db: &RoverDb,
        owner: &impl RsAttrProcMacroOwnerPsiOrStub<T>,
        stub: Option<&dyn RsAttributeOwnerStub>,
        explicit_crate: Option<&dyn Crate>,
        with_derives: bool,
        explicit_custom_attributes: Option<&CustomAttributes>,
        ignore_proc_macros_disabled: bool,
    ) -> Vec<ProcMacroAttribute<T>> {
        proc_macro_attributes_without_resolve(
            db,
            &PsiOrStubOwner(owner),
            stub,
            explicit_crate,
            with_derives,
            explicit_custom_attributes,
            ignore_proc_macros_disabled,
        )
    }

    pub fn get_all_possible_proc_macro_attributes(
        db: &RoverDb,
        owner: &impl RsAttrProcMacroOwnerPsiOrStub<T>,
        stub: Option<&dyn RsAttributeOwnerStub>,
        crate_: &dyn Crate,
    ) -> Vec<ProcMacroAttribute<T>> {
        Self::get_proc_macro_attribute_without_resolve(
            db,
            owner,
            stub,
            Some(crate_),
            true,
            None,
            false,
        )
    }
}

impl ProcMacroAttribute<PsiNode<RsMetaItem>> {
    /// In most cases you should use `RsAttrProcMacroOwner::proc_macro_attribute` instead.
    ///
    /// Differs from [`ProcMacroAttribute::get_proc_macro_attribute_without_resolve`] in that it
    /// takes into account hardcoded macro attributes (`RS_HARDCODED_PROC_MACRO_ATTRIBUTES`).
    ///
    /// `stub` is the `attribute_stub` of `owner`.
    pub fn get_proc_macro_attribute(
        db: &RoverDb,
        owner: &impl RsAttrProcMacroOwner,
        stub: Option<&dyn RsAttributeOwnerStub>,
        explicit_crate: Option<&dyn Crate>,
        with_derives: bool,
        ignore_proc_macros_disabled: bool,
    ) -> Option<ProcMacroAttribute<PsiNode<RsMetaItem>>> {
        Self::get_proc_macro_attribute_with_hardcoded(
            db,
            owner,
            stub,
            explicit_crate,
            with_derives,
            ignore_proc_macros_disabled,
            None,
        )
    }

    /// Returns the proc macro attributes from the `RS_HARDCODED_PROC_MACRO_ATTRIBUTES` list
    /// applied to `owner`, if any.
    pub fn get_hardcoded_proc_macro_attributes(
        db: &RoverDb,
        owner: &impl RsAttrProcMacroOwner,
    ) -> Vec<KnownProcMacroKind> {
        let mut ignored_attributes = Vec::new();
        let stub = owner.attribute_stub(db);
        let stub = stub
            .as_ref()
            .and_then(|stub| stub.payload::<RsStubPayload>())
            .and_then(RsStubPayload::as_attribute_owner);
        Self::get_proc_macro_attribute_with_hardcoded(
            db,
            owner,
            stub,
            None,
            false,
            false,
            Some(&mut ignored_attributes),
        );
        ignored_attributes
    }

    fn get_proc_macro_attribute_with_hardcoded(
        db: &RoverDb,
        owner: &impl RsAttrProcMacroOwner,
        stub: Option<&dyn RsAttributeOwnerStub>,
        explicit_crate: Option<&dyn Crate>,
        with_derives: bool,
        ignore_proc_macros_disabled: bool,
        mut out_ignored_attributes: Option<&mut Vec<KnownProcMacroKind>>,
    ) -> Option<ProcMacroAttribute<PsiNode<RsMetaItem>>> {
        let attrs = proc_macro_attributes_without_resolve(
            db,
            &PsiOwner(owner),
            stub,
            explicit_crate,
            with_derives,
            None,
            ignore_proc_macros_disabled,
        );
        if !RsProcMacroPsiUtil::can_fall_back_attr_macro_to_original_item_rs_attr_proc_macro_owner(
            owner,
        ) {
            return attrs.into_iter().next();
        }
        let mut first_seen_attr_macro: Option<ProcMacroAttribute<PsiNode<RsMetaItem>>> = None;
        for attr in attrs {
            let ProcMacroAttribute::Attr { attr: meta, .. } = &attr else {
                return Some(first_seen_attr_macro.unwrap_or(attr));
            };
            let kind = meta
                .resolve_to_proc_macro_without_psi(db, false)
                .map(|info| info.kind);
            if first_seen_attr_macro.is_none() {
                first_seen_attr_macro = Some(attr.clone());
            }
            if let (Some(kind), Some(out)) = (kind, out_ignored_attributes.as_mut()) {
                out.push(kind);
            }
            if kind.is_none_or(|kind| !kind.treat_as_builtin_attr()) {
                return first_seen_attr_macro;
            }
        }
        None
    }
}

/// What [`proc_macro_attributes_without_resolve`] needs from an attribute owner, PSI or stub.
trait ProcMacroAttributeOwner<T: RsMetaItemPsiOrStub> {
    fn can_own_derive_attrs(&self) -> bool;

    fn containing_crate(&self, db: &RoverDb) -> CrateRef;

    fn raw_meta_items(&self, db: &RoverDb, outer_attrs_only: bool) -> Vec<T>;

    /// The `MAY_HAVE_SHADOWED_STD_DERIVE` stub flag of an owner without a stub.
    fn may_have_shadowed_std_derive_without_stub(&self, _db: &RoverDb) -> bool {
        false
    }
}

struct PsiOrStubOwner<'a, O>(&'a O);

impl<T, O> ProcMacroAttributeOwner<T> for PsiOrStubOwner<'_, O>
where
    T: RsMetaItemPsiOrStub,
    O: RsAttrProcMacroOwnerPsiOrStub<T>,
{
    fn can_own_derive_attrs(&self) -> bool {
        RsProcMacroPsiUtil::can_own_derive_attrs(self.0)
    }

    fn containing_crate(&self, db: &RoverDb) -> CrateRef {
        RsAttributeOwnerPsiOrStub::containing_crate(self.0, db)
    }

    fn raw_meta_items(&self, db: &RoverDb, outer_attrs_only: bool) -> Vec<T> {
        if outer_attrs_only {
            RsAttributeOwnerPsiOrStub::raw_outer_meta_items(self.0, db).collect()
        } else {
            RsAttributeOwnerPsiOrStub::raw_meta_items(self.0, db).collect()
        }
    }
}

struct PsiOwner<'a, O>(&'a O);

impl<O: RsAttrProcMacroOwner> ProcMacroAttributeOwner<PsiNode<RsMetaItem>> for PsiOwner<'_, O> {
    fn may_have_shadowed_std_derive_without_stub(&self, db: &RoverDb) -> bool {
        RsProcMacroPsiUtil::may_have_shadowed_std_derive_in_syntax(&self.0.syntax(db))
    }

    fn can_own_derive_attrs(&self) -> bool {
        matches!(
            PsiElement::kind(self.0),
            SyntaxKind::STRUCT_ITEM | SyntaxKind::ENUM_ITEM
        )
    }

    fn containing_crate(&self, db: &RoverDb) -> CrateRef {
        RsElementExt::containing_crate(self.0, db)
    }

    fn raw_meta_items(&self, db: &RoverDb, outer_attrs_only: bool) -> Vec<PsiNode<RsMetaItem>> {
        if outer_attrs_only {
            RsDocAndAttributeOwner::raw_outer_meta_items(self.0, db)
        } else {
            RsDocAndAttributeOwner::raw_meta_items(self.0, db)
        }
    }
}

fn proc_macro_attributes_without_resolve<T: RsMetaItemPsiOrStub>(
    db: &RoverDb,
    owner: &impl ProcMacroAttributeOwner<T>,
    stub: Option<&dyn RsAttributeOwnerStub>,
    explicit_crate: Option<&dyn Crate>,
    with_derives: bool,
    explicit_custom_attributes: Option<&CustomAttributes>,
    ignore_proc_macros_disabled: bool,
) -> Vec<ProcMacroAttribute<T>> {
    if !ignore_proc_macros_disabled && !ProcMacroApplicationService::is_any_enabled() {
        return Vec::new();
    }
    if let Some(stub) = stub
        && !stub.may_have_custom_attrs()
    {
        if !(stub.may_have_custom_derive() && owner.can_own_derive_attrs()) {
            return Vec::new();
        }
        if !ignore_proc_macros_disabled && !ProcMacroApplicationService::is_derive_enabled() {
            return Vec::new();
        }
        let derives = if with_derives {
            let query_attributes = query_attributes(db, owner, Some(stub), explicit_crate, true);
            custom_derive_meta_items(db, &query_attributes, stub.may_have_shadowed_std_derive())
        } else {
            Vec::new()
        };
        return vec![ProcMacroAttribute::Derive { derives }];
    }

    let containing_crate;
    let crate_: &dyn Crate = match explicit_crate {
        Some(crate_) => crate_,
        None => {
            containing_crate = owner.containing_crate(db);
            if containing_crate.is_fake() {
                return Vec::new();
            }
            &*containing_crate
        }
    };

    // Stdlib uses many unstable built-in attributes that change frequently, and we may not be
    // able to update the `RS_BUILTIN_ATTRIBUTES` list in time. Let's just assume that stdlib
    // can't have proc macros.
    if matches!(
        crate_.origin(),
        PackageOrigin::Stdlib | PackageOrigin::StdlibDependency
    ) {
        return Vec::new();
    }

    let crate_custom_attributes;
    let custom_attributes = match explicit_custom_attributes {
        Some(custom_attributes) => custom_attributes,
        None => {
            crate_custom_attributes = CustomAttributes::from_crate(db, crate_);
            &*crate_custom_attributes
        }
    };

    let std_derives_shadowed = match stub {
        Some(stub) => stub.may_have_shadowed_std_derive(),
        None => owner.may_have_shadowed_std_derive_without_stub(db),
    };
    let mut meta_items = query_attributes(db, owner, stub, Some(crate_), true);
    let mut result = Vec::new();
    let mut derive = None;
    if let Some(position) = meta_items
        .iter()
        .position(|meta| meta.attribute_name(db).as_deref() == Some("derive"))
    {
        if owner.can_own_derive_attrs()
            && (ignore_proc_macros_disabled || ProcMacroApplicationService::is_derive_enabled())
        {
            let derives = if with_derives {
                custom_derive_meta_items(db, &meta_items, std_derives_shadowed)
            } else {
                Vec::new()
            };
            derive = Some(ProcMacroAttribute::Derive { derives });
        }
        meta_items.truncate(position);
    }
    let custom_attrs: Vec<bool> = meta_items
        .iter()
        .map(|meta| {
            RsProcMacroPsiUtil::can_be_proc_macro_attribute_call_without_context_check(
                db,
                meta,
                custom_attributes,
            )
        })
        .collect();
    // Stubs keep the text of an item only if it has custom attributes, so a shadowed built-in
    // attribute (`#[test]` from the `macro_use` prelude) is expanded only together with them
    // (`#[test] #[helper]`, where the helper is consumed by the expansion); alone, the item is
    // kept as it is.
    let expand_shadowed_builtins = custom_attrs.contains(&true);
    for (index, (meta, is_custom)) in meta_items.into_iter().zip(custom_attrs).enumerate() {
        let is_attr_macro = is_custom
            || expand_shadowed_builtins
                && meta.name(db).is_some_and(|name| {
                    is_builtin_attribute_shadowed_by_macro_use(db, crate_, &name)
                });
        if is_attr_macro
            && (ignore_proc_macros_disabled || ProcMacroApplicationService::is_attr_enabled())
        {
            result.push(ProcMacroAttribute::Attr { attr: meta, index });
        }
    }
    result.extend(derive);
    result
}

/// The meta items of the owner's attributes after `#[cfg_attr()]` expansion.
fn query_attributes<T: RsMetaItemPsiOrStub>(
    db: &RoverDb,
    owner: &impl ProcMacroAttributeOwner<T>,
    stub: Option<&dyn RsAttributeOwnerStub>,
    explicit_crate: Option<&dyn Crate>,
    outer_attrs_only: bool,
) -> Vec<T> {
    if let Some(stub) = stub {
        if !stub.has_attrs() {
            return Vec::new();
        }
        if !stub.has_cfg_attr() {
            return owner.raw_meta_items(db, outer_attrs_only);
        }
    }
    let raw_meta_items = owner.raw_meta_items(db, outer_attrs_only);
    let containing_crate;
    let crate_: &dyn Crate = match explicit_crate {
        Some(crate_) => crate_,
        None => {
            containing_crate = owner.containing_crate(db);
            if containing_crate.is_fake() {
                return raw_meta_items;
            }
            &*containing_crate
        }
    };
    CfgEvaluator::for_crate(db, crate_).expand_cfg_attrs(db, raw_meta_items)
}

/// The derives of `meta_items` that may be custom. If some std derive of the owner may be
/// shadowed by an imported derive macro, all its std derives may be custom.
fn custom_derive_meta_items<T: RsMetaItemPsiOrStub>(
    db: &RoverDb,
    meta_items: &[T],
    std_derives_shadowed: bool,
) -> Vec<T> {
    meta_items
        .iter()
        .filter(|meta| meta.attribute_name(db).as_deref() == Some("derive"))
        .flat_map(|meta| meta.meta_item_args_list(db))
        .filter(|derive| {
            std_derives_shadowed
                || RsProcMacroPsiUtil::can_be_custom_derive_without_context_check(db, derive)
        })
        .collect()
}

const MACRO_USE_EXTERN_CRATES_KEY: CacheNs = CacheNs::new("rover.psi.MacroUseExternCrates");

/// Whether the built-in attribute macro `name` (`test`, `bench`, ...) is shadowed in `crate_` by
/// an attribute procedural macro of the `macro_use` prelude, which a `#[macro_use] extern crate`
/// brings from a dependency. The `macro_use` prelude takes precedence over the std prelude.
pub fn is_builtin_attribute_shadowed_by_macro_use(
    db: &RoverDb,
    crate_: &dyn Crate,
    name: &str,
) -> bool {
    if !is_shadowable_builtin_attribute(name) {
        return false;
    }
    macro_use_extern_crates(db, crate_)
        .iter()
        .any(|&dependency| {
            db.def_map_service()
                .get_def_map_holder(dependency)
                .def_map()
                .is_some_and(|def_map| exports_attribute_proc_macro(&def_map, name))
        })
}

fn exports_attribute_proc_macro(def_map: &CrateDefMap, name: &str) -> bool {
    let Some(def) = def_map.root.visible_items.read().get(name) else {
        return false;
    };
    def.macros.iter().any(|macro_def| {
        matches!(
            def_map.get_macro_info(macro_def),
            Some(MacroDefInfo::Proc(info)) if info.proc_macro_kind == RsProcMacroKind::Attribute
        )
    })
}

/// The dependencies of `crate_` imported by a `#[macro_use] extern crate` in its root module.
fn macro_use_extern_crates(db: &RoverDb, crate_: &dyn Crate) -> Arc<[CratePersistentId]> {
    let Some(key) = crate_cache_key(db, MACRO_USE_EXTERN_CRATES_KEY, crate_) else {
        return do_macro_use_extern_crates(db, crate_).into();
    };
    let deps = if crate_.origin() == PackageOrigin::Workspace {
        Deps::RUST_STRUCTURE
    } else {
        Deps::DEPS_STRUCTURE
    };
    db.cached(key, deps, || do_macro_use_extern_crates(db, crate_).into())
}

fn do_macro_use_extern_crates(db: &RoverDb, crate_: &dyn Crate) -> Vec<CratePersistentId> {
    let Some(crate_) = crate_
        .id()
        .and_then(|id| db.crate_graph().find_crate_by_id(db, id))
    else {
        return Vec::new();
    };
    let Some(stub) = crate_.root_mod(db).and_then(|root| root.stub(db)) else {
        return Vec::new();
    };
    let Some(root) = RsStubNode::root(stub.tree()) else {
        return Vec::new();
    };
    root.children()
        .filter(|item| {
            item.kind() == SyntaxKind::EXTERN_CRATE_ITEM
                && EXTERN_CRATE_HAS_MACRO_USE_PROP.get_by_stub(db, *item, Some(&crate_))
                && item.is_enabled_by_cfg_self(db, &crate_)
        })
        .filter_map(|item| crate_.find_dependency(item.name()?)?.id())
        .collect()
}
