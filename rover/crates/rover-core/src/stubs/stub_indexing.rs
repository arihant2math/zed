//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/stubs/StubIndexing.kt
//!
//! The stub indices of Rust files and the stub indexer filling them. The keys of the
//! fingerprint-keyed indices ([`RS_IMPL_INDEX`], [`RS_ALIAS_INDEX`]) are the names of the
//! `TyFingerprint`s of the indexed types.

use std::sync::{Arc, LazyLock};

use rover_base::ids::{FileId, IndexId};
use rover_db::RoverDb;
use rover_db::index::{IndexSink, StubIndex};
use rover_db::stubs::{SharedStubCache, StubTree};
use rover_syntax::generated::SyntaxKind::*;
use rover_syntax::generated::nodes::{RsImplItem, RsInnerAttr, RsMacro, RsMetaItem, RsModDeclItem};
use smallvec::{SmallVec, smallvec};
use smol_str::SmolStr;

use crate::macros::macro_expansion_stubs_provider::MacroExpansionStubsProvider;
use crate::psi::element::RsNode;
use crate::stubs::stub_builder::build_stub_tree;
use crate::stubs::stub_implementations::{
    FLOAT_TYPES, INTEGER_TYPES, PathKind, RsStubNode, RsStubPayload,
};

/// `mod foo;` declarations by the lowercase name of the file they may refer to, `RsModulesIndex`.
pub const RS_MODULES_INDEX: StubIndex<SmolStr, RsModDeclItem> = StubIndex::new(
    IndexId(1),
    "org.rust.lang.core.stubs.index.RustModulesIndex",
);

/// Named elements by name, `RsNamedElementIndex`.
pub const RS_NAMED_ELEMENT_INDEX: StubIndex<SmolStr, RsNode> = StubIndex::new(
    IndexId(2),
    "org.rust.lang.core.stubs.index.RustNamedElementIndex",
);

/// Structs, enums, traits, trait aliases and type aliases outside of impls by name,
/// `RsGotoClassIndex`.
pub const RS_GOTO_CLASS_INDEX: StubIndex<SmolStr, RsNode> = StubIndex::new(
    IndexId(3),
    "org.rust.lang.core.stubs.index.RustGotoClassIndex",
);

/// `#![feature(...)]` attributes, including those under `cfg_attr`, by feature name,
/// `RsFeatureIndex`.
pub const RS_FEATURE_INDEX: StubIndex<SmolStr, RsInnerAttr> =
    StubIndex::new(IndexId(4), "org.rust.lang.core.stubs.index.RsFeatureIndex");

/// `test` cfg options in negative contexts like `#[cfg(not(test))]`, all under
/// [`RS_CFG_NOT_TEST_INDEX_KEY`], `RsCfgNotTestIndex`.
pub const RS_CFG_NOT_TEST_INDEX: StubIndex<SmolStr, RsMetaItem> =
    StubIndex::new(IndexId(5), "org.rust.lang.core.stubs.index.RsCfgIndex");

/// Impls by the fingerprint of their self type, `RsImplIndex`.
pub const RS_IMPL_INDEX: StubIndex<SmolStr, RsImplItem> = StubIndex::new(
    IndexId(6),
    "org.rust.lang.core.stubs.index.RustImplIndex.TraitImpls",
);

/// Items by their `#[lang = "..."]` attribute values, `RsLangItemIndex`.
pub const RS_LANG_ITEM_INDEX: StubIndex<SmolStr, RsNode> = StubIndex::new(
    IndexId(7),
    "org.rust.lang.core.resolve.indexes.RsLangItemIndex",
);

/// Exported `macro_rules!` macros, all under [`RS_MACRO_INDEX_KEY`], `RsMacroIndex`.
pub const RS_MACRO_INDEX: StubIndex<SmolStr, RsMacro> = StubIndex::new(
    IndexId(8),
    "org.rust.lang.core.resolve.indexes.RsMacroIndex",
);

/// Type aliases outside of impls by the fingerprint of the aliased type, and `use` aliases by the
/// name they rename, `RsAliasIndex`. The values are the type alias and alias stubs, whose names
/// are the alias names.
pub const RS_ALIAS_INDEX: StubIndex<SmolStr, RsNode> = StubIndex::new(
    IndexId(9),
    "org.rust.lang.core.resolve.indexes.RsAliasIndex",
);

/// The single key of [`RS_CFG_NOT_TEST_INDEX`].
pub const RS_CFG_NOT_TEST_INDEX_KEY: &str = "#";

/// The single key of [`RS_MACRO_INDEX`].
pub const RS_MACRO_INDEX_KEY: &str = "#";

/// The fingerprint of type parameters and macro types, `TYPE_PARAMETER_OR_MACRO_FINGERPRINT`.
pub const TYPE_PARAMETER_OR_MACRO_FINGERPRINT: &str = "#T";
const ANY_INTEGER_FINGERPRINT: &str = "{integer}";
const ANY_FLOAT_FINGERPRINT: &str = "{float}";

/// The stubs built by [`build_stub_tree`], shared by all databases.
static SHARED_STUBS: LazyLock<Arc<SharedStubCache>> =
    LazyLock::new(|| Arc::new(SharedStubCache::new(512 << 20)));

/// Makes `db` build stubs of Rust files with [`build_stub_tree`] (taking the stubs of macro
/// expansions from [`MacroExpansionStubsProvider`]) and index them with [`index_stub_tree`].
pub fn register_stub_indexing(db: &RoverDb) {
    MacroExpansionStubsProvider::register(db);
    db.set_stub_builder(build_stub_tree);
    db.set_shared_stub_cache(SHARED_STUBS.clone());
    db.set_stub_indexer(index_stub_tree);
}

/// Records the index entries of all stubs of `tree`, `RsStubElementType.indexStub` of every
/// stub plus the `RsAliasIndex` indexer.
pub fn index_stub_tree(_file_id: FileId, tree: &StubTree, sink: &mut IndexSink) {
    let Some(root) = RsStubNode::root(tree) else {
        return;
    };
    for stub in root.descendants() {
        index_stub(stub, sink);
    }
}

fn index_stub(stub: RsStubNode<'_>, sink: &mut IndexSink) {
    match stub.payload() {
        RsStubPayload::ExternCrateItem(_) => index_named_stub(stub, sink),
        RsStubPayload::StructItem(_)
        | RsStubPayload::TraitItem(_)
        | RsStubPayload::TraitAlias(_) => {
            index_named_stub(stub, sink);
            index_goto_class(stub, sink);
            index_lang_item(stub, sink);
        }
        RsStubPayload::EnumItem(_) => {
            index_named_stub(stub, sink);
            index_goto_class(stub, sink);
        }
        RsStubPayload::EnumVariant(_)
        | RsStubPayload::ModItem(_)
        | RsStubPayload::Constant(_)
        | RsStubPayload::NamedFieldDecl(_)
        | RsStubPayload::Macro2(_) => index_named_stub(stub, sink),
        RsStubPayload::ModDeclItem(_) => {
            index_named_stub(stub, sink);
            index_mod_decl(stub, sink);
        }
        RsStubPayload::ImplItem(_) => index_impl(stub, sink),
        RsStubPayload::Function(_) => {
            index_named_stub(stub, sink);
            index_lang_item(stub, sink);
        }
        RsStubPayload::TypeAlias(_) => {
            index_named_stub(stub, sink);
            if !is_impl_member(stub) {
                index_goto_class(stub, sink);
                index_type_alias_aliases(stub, sink);
            }
        }
        RsStubPayload::Alias(_) => index_use_alias(stub, sink),
        RsStubPayload::Macro(_) => {
            index_named_stub(stub, sink);
            index_macro(stub, sink);
        }
        RsStubPayload::InnerAttr(_) => index_inner_attr(stub, sink),
        RsStubPayload::MetaItem(_) if is_cfg_not_test(stub) => {
            sink.occurrence(
                &RS_CFG_NOT_TEST_INDEX,
                &SmolStr::new_static(RS_CFG_NOT_TEST_INDEX_KEY),
                stub.id(),
            );
        }
        _ => {}
    }
}

fn index_named_stub(stub: RsStubNode<'_>, sink: &mut IndexSink) {
    if let Some(name) = stub.name() {
        sink.occurrence(&RS_NAMED_ELEMENT_INDEX, &SmolStr::new(name), stub.id());
    }
}

fn index_goto_class(stub: RsStubNode<'_>, sink: &mut IndexSink) {
    if let Some(name) = stub.name() {
        sink.occurrence(&RS_GOTO_CLASS_INDEX, &SmolStr::new(name), stub.id());
    }
}

/// `RsLangItemIndex.index`
fn index_lang_item(stub: RsStubNode<'_>, sink: &mut IndexSink) {
    for meta in stub.traversed_raw_attributes(false) {
        if meta.meta_item_name() == Some("lang")
            && let Some(value) = meta.meta_item_value()
        {
            sink.occurrence(&RS_LANG_ITEM_INDEX, &SmolStr::new(value), stub.id());
        }
    }
}

/// `RsMacroIndex.index`
fn index_macro(stub: RsStubNode<'_>, sink: &mut IndexSink) {
    let is_exported = stub.traversed_raw_attributes(false).iter().any(|meta| {
        matches!(
            meta.meta_item_name(),
            Some("macro_export" | "rustc_doc_only_macro")
        )
    });
    if stub.name().is_some() && is_exported {
        sink.occurrence(
            &RS_MACRO_INDEX,
            &SmolStr::new_static(RS_MACRO_INDEX_KEY),
            stub.id(),
        );
    }
}

/// `RsModulesIndex.index`: keyed by the lowercase name of the file a `mod` declaration may refer
/// to, because certain file systems are case-insensitive.
fn index_mod_decl(stub: RsStubNode<'_>, sink: &mut IndexSink) {
    for key in mod_decl_keys(stub) {
        sink.occurrence(
            &RS_MODULES_INDEX,
            &SmolStr::new(key.to_lowercase()),
            stub.id(),
        );
    }
}

fn mod_decl_keys(stub: RsStubNode<'_>) -> Vec<String> {
    let path_attributes: Vec<RsStubNode<'_>> = stub
        .traversed_raw_attributes(false)
        .into_iter()
        .filter(|meta| meta.meta_item_name() == Some("path"))
        .collect();
    let name = stub.name().map(str::to_owned);
    if path_attributes.is_empty() {
        return name.into_iter().collect();
    }
    let is_under_cfg_attr = path_attributes.iter().any(|meta| {
        meta.parent()
            .is_none_or(|parent| !matches!(parent.kind(), OUTER_ATTR | INNER_ATTR))
    });
    let attr_keys = path_attributes.iter().filter_map(|meta| {
        let value = meta.meta_item_value()?;
        let file_name = path_file_name(value);
        Some(if file_name == "mod.rs" {
            // The name of the parent directory for `mod.rs` files, empty for `#[path = "mod.rs"]`.
            path_file_name(path_parent(value)).to_owned()
        } else {
            name_without_extension(file_name).to_owned()
        })
    });
    if is_under_cfg_attr {
        name.into_iter().chain(attr_keys).collect()
    } else {
        attr_keys.collect()
    }
}

fn is_path_separator(c: char) -> bool {
    c == '/' || c == '\\'
}

/// The last segment of a path, `PathUtil.getFileName`.
fn path_file_name(path: &str) -> &str {
    let path = path.strip_suffix(is_path_separator).unwrap_or(path);
    path.rfind(is_path_separator)
        .map_or(path, |index| &path[index + 1..])
}

/// The path without its last segment, `PathUtil.getParentPath`.
fn path_parent(path: &str) -> &str {
    let path = path.strip_suffix(is_path_separator).unwrap_or(path);
    path.rfind(is_path_separator)
        .map_or("", |index| &path[..index])
}

/// `FileUtil.getNameWithoutExtension`
fn name_without_extension(name: &str) -> &str {
    name.rfind('.').map_or(name, |index| &name[..index])
}

/// `RsImplIndex.index`
fn index_impl(stub: RsStubNode<'_>, sink: &mut IndexSink) {
    for fingerprint in impl_fingerprints(stub) {
        sink.occurrence(&RS_IMPL_INDEX, &fingerprint, stub.id());
    }
}

/// The fingerprints of the self type of an impl stub.
pub fn impl_fingerprints(impl_: RsStubNode<'_>) -> SmallVec<[SmolStr; 2]> {
    let Some(type_reference) = impl_.type_reference() else {
        return SmallVec::new();
    };
    let type_parameters: Vec<&str> = impl_
        .find_child_by_kind(TYPE_PARAMETER_LIST)
        .map(|list| {
            list.children_of_kind(TYPE_PARAMETER)
                .filter_map(|it| it.name())
                .collect()
        })
        .unwrap_or_default();
    ty_fingerprints(type_reference, &type_parameters)
}

/// `RsAliasIndex`: type aliases outside of impls by the fingerprints of the aliased type.
fn index_type_alias_aliases(stub: RsStubNode<'_>, sink: &mut IndexSink) {
    if stub.name().is_none() {
        return;
    }
    let Some(type_reference) = stub.type_reference() else {
        return;
    };
    for fingerprint in ty_fingerprints(type_reference, &[]) {
        sink.occurrence(&RS_ALIAS_INDEX, &fingerprint, stub.id());
    }
}

/// `RsAliasIndex`: `use foo::bar as baz` under the name `bar`.
fn index_use_alias(stub: RsStubNode<'_>, sink: &mut IndexSink) {
    if stub.name().is_none() {
        return;
    }
    let Some(use_speck) = stub.parent().filter(|parent| parent.kind() == USE_SPECK) else {
        return;
    };
    if matches!(use_speck.payload(), RsStubPayload::UseSpeck(speck) if speck.is_star_import) {
        return;
    }
    let aliased_name = use_speck
        .path()
        .and_then(|path| path.path_stub())
        .filter(|path| path.kind == PathKind::Identifier)
        .and_then(|path| path.reference_name.clone());
    if let Some(aliased_name) = aliased_name {
        sink.occurrence(&RS_ALIAS_INDEX, &aliased_name, stub.id());
    }
}

/// Whether the stub is a member of an impl, `ownerBySyntaxOnly is RsAbstractableOwner.Impl`.
fn is_impl_member(stub: RsStubNode<'_>) -> bool {
    stub.parent()
        .filter(|parent| parent.kind() == MEMBERS)
        .and_then(|members| members.parent())
        .is_some_and(|owner| owner.kind() == IMPL_ITEM)
}

/// The fingerprints of a type reference, `TyFingerprint.create(ref, typeParameters)`. Keep in
/// sync with the type inference of type references.
pub fn ty_fingerprints(
    type_reference: RsStubNode<'_>,
    type_parameters: &[&str],
) -> SmallVec<[SmolStr; 2]> {
    let mut ty = type_reference;
    while ty.kind() == PAREN_TYPE {
        match ty.type_reference() {
            Some(inner) => ty = inner,
            None => return SmallVec::new(),
        }
    }
    let fingerprint = match ty.payload() {
        RsStubPayload::Placeholder => match ty.kind() {
            TUPLE_TYPE => "(tuple)",
            UNIT_TYPE => "()",
            NEVER_TYPE => "!",
            MACRO_TYPE => TYPE_PARAMETER_OR_MACRO_FINGERPRINT,
            _ => return SmallVec::new(),
        },
        RsStubPayload::PathType(_) => {
            let Some(name) = ty
                .path()
                .and_then(|path| path.path_stub()?.reference_name.clone())
            else {
                return SmallVec::new();
            };
            if type_parameters.contains(&name.as_str()) {
                TYPE_PARAMETER_OR_MACRO_FINGERPRINT
            } else if INTEGER_TYPES.contains(&name.as_str()) {
                return smallvec![name, SmolStr::new_static(ANY_INTEGER_FINGERPRINT)];
            } else if FLOAT_TYPES.contains(&name.as_str()) {
                return smallvec![name, SmolStr::new_static(ANY_FLOAT_FINGERPRINT)];
            } else {
                return smallvec![name];
            }
        }
        RsStubPayload::RefLikeType(stub) => {
            if stub.is_pointer {
                "*T"
            } else {
                return ty
                    .type_reference()
                    .map(|referenced| ty_fingerprints(referenced, type_parameters))
                    .unwrap_or_default();
            }
        }
        RsStubPayload::ArrayType(stub) => {
            if stub.is_slice {
                "[T]"
            } else {
                "[T;]"
            }
        }
        RsStubPayload::FnPointerType(_) => "fn()",
        RsStubPayload::TraitType(stub) if !stub.is_impl => "dyn T",
        _ => return SmallVec::new(),
    };
    smallvec![SmolStr::new_static(fingerprint)]
}

/// `RsFeatureIndex.index`
fn index_inner_attr(stub: RsStubNode<'_>, sink: &mut IndexSink) {
    if let Some(meta) = stub.find_child_by_kind(META_ITEM) {
        index_feature_meta_item(stub, meta, sink);
    }
}

fn index_feature_meta_item(attr: RsStubNode<'_>, meta: RsStubNode<'_>, sink: &mut IndexSink) {
    match meta.meta_item_name() {
        Some("feature") => {
            for feature in meta.meta_item_args_list() {
                if let Some(feature_name) = feature.meta_item_name() {
                    sink.occurrence(&RS_FEATURE_INDEX, &SmolStr::new(feature_name), attr.id());
                }
            }
        }
        Some("cfg_attr") => {
            for child in meta.meta_item_args_list().into_iter().skip(1) {
                index_feature_meta_item(attr, child, sink);
            }
        }
        _ => {}
    }
}

/// `RsCfgNotTestIndex.isCfgNotTest`: `test` inside a `not(...)` of a cfg condition.
pub fn is_cfg_not_test(meta: RsStubNode<'_>) -> bool {
    if meta.meta_item_name() != Some("test") {
        return false;
    }
    let Some(parent) = meta
        .parent()
        .filter(|parent| parent.kind() == META_ITEM_ARGS)
    else {
        return false;
    };
    let Some(not) = parent
        .ancestors()
        .find(|it| it.kind() == META_ITEM && it.meta_item_name() == Some("not"))
    else {
        return false;
    };
    not.ancestors()
        .any(|it| it.kind() == META_ITEM && is_any_cfg_condition(it))
}

/// `RsPsiPattern.anyCfgCondition`: the condition of a `cfg_attr`, or a meta item directly in a
/// `cfg(...)` or `doc(cfg(...))` attribute.
fn is_any_cfg_condition(meta: RsStubNode<'_>) -> bool {
    let Some(grandparent) = meta.parent().and_then(|parent| parent.parent()) else {
        return false;
    };
    let is_cfg_attr_condition = is_root_meta_item_named(grandparent, "cfg_attr")
        && meta.parent().is_some_and(|parent| {
            parent.kind() == META_ITEM_ARGS && parent.meta_item_list().first() == Some(&meta)
        });
    let is_doc_cfg = || {
        grandparent.kind() == META_ITEM
            && grandparent.meta_item_name() == Some("cfg")
            && grandparent
                .parent()
                .and_then(|parent| parent.parent())
                .is_some_and(|doc| is_root_meta_item_named(doc, "doc"))
    };
    is_cfg_attr_condition || is_root_meta_item_named(grandparent, "cfg") || is_doc_cfg()
}

fn is_root_meta_item_named(meta: RsStubNode<'_>, name: &str) -> bool {
    meta.kind() == META_ITEM && meta.meta_item_name() == Some(name) && is_root_meta_item(meta)
}

/// `RsMetaItem.isRootMetaItem`: the meta item of an attribute, or an attribute in a `cfg_attr`.
fn is_root_meta_item(meta: RsStubNode<'_>) -> bool {
    let Some(parent) = meta.parent() else {
        return false;
    };
    match parent.kind() {
        OUTER_ATTR | INNER_ATTR => true,
        META_ITEM_ARGS => parent.parent().is_some_and(|parent_meta| {
            is_root_meta_item_named(parent_meta, "cfg_attr")
                && parent.meta_item_list().first() != Some(&meta)
        }),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use rover_base::vfs::VfsPath;
    use rover_db::Change;
    use rover_db::index::GlobalSearchScope;
    use rover_syntax::generated::SyntaxKind;
    use rover_syntax::generated::nodes::RsStructItem;

    use super::*;
    use crate::psi::element::PsiNode;

    const MAIN: &str = r#"
#![feature(never_type)]
#![cfg_attr(nightly, feature(specialization, min_specialization))]
#[path = "foo/bar.rs"] mod renamed;
#[cfg_attr(unix, path = "unix/mod.rs")] mod platform;
mod Plain;
#[lang = "sized"] pub trait Sized {}
pub struct S { pub a: i32, b: u8 }
enum E { V }
#[macro_export] macro_rules! exported { () => {} }
macro_rules! local { () => {} }
impl S { type Assoc = u8; fn method(&self) {} }
impl<T> Tr for T {}
impl Tr for [u8] {}
impl Tr for &mut u32 {}
impl Tr for (S) {}
type Alias = S;
use foo::Bar as Baz;
#[cfg(not(test))] fn not_test() {}
#[cfg(test)] fn only_test() {}
#[cfg(not(any(unix, test)))] fn nested_not_test() {}
#[cfg_attr(not(test), allow(x))] fn cfg_attr_not_test() {}
"#;

    fn db() -> RoverDb {
        let db = RoverDb::new();
        register_stub_indexing(&db);
        db
    }

    fn set_file(db: &RoverDb, path: &str, text: &str) -> FileId {
        let path = VfsPath::new_memory(path);
        db.apply_change(Change::new().set_file_text(path.clone(), text).clone())
            .unwrap();
        db.vfs().file_id(&path).unwrap()
    }

    /// The kinds and names of the stubs indexed under `key`.
    fn lookup<V>(
        db: &RoverDb,
        index: &StubIndex<SmolStr, V>,
        key: &str,
    ) -> Vec<(SyntaxKind, Option<String>)> {
        db.stub_index_get(index, &SmolStr::new(key), &GlobalSearchScope::All)
            .into_iter()
            .map(|(file_id, stub_id)| {
                let tree = db.file_stub(file_id).unwrap();
                let stub = RsStubNode::new(&tree, stub_id).unwrap();
                (stub.kind(), stub.name().map(str::to_owned))
            })
            .collect()
    }

    fn names<V>(db: &RoverDb, index: &StubIndex<SmolStr, V>, key: &str) -> Vec<String> {
        lookup(db, index, key)
            .into_iter()
            .map(|(kind, name)| name.unwrap_or_else(|| kind.debug_name().to_owned()))
            .collect()
    }

    fn keys<V>(db: &RoverDb, index: &StubIndex<SmolStr, V>) -> Vec<SmolStr> {
        db.stub_index_all_keys(index, &GlobalSearchScope::All)
    }

    #[test]
    fn named_element_and_goto_class_indices() {
        let db = db();
        set_file(&db, "/main.rs", MAIN);
        assert_eq!(
            keys(&db, &RS_NAMED_ELEMENT_INDEX),
            [
                "Alias",
                "Assoc",
                "E",
                "Plain",
                "S",
                "Sized",
                "V",
                "a",
                "b",
                "cfg_attr_not_test",
                "exported",
                "local",
                "method",
                "nested_not_test",
                "not_test",
                "only_test",
                "platform",
                "renamed",
            ]
        );
        assert_eq!(
            lookup(&db, &RS_NAMED_ELEMENT_INDEX, "S"),
            [(SyntaxKind::STRUCT_ITEM, Some("S".to_owned()))]
        );
        assert_eq!(
            lookup(&db, &RS_NAMED_ELEMENT_INDEX, "V"),
            [(SyntaxKind::ENUM_VARIANT, Some("V".to_owned()))]
        );
        assert_eq!(
            keys(&db, &RS_GOTO_CLASS_INDEX),
            ["Alias", "E", "S", "Sized"]
        );
    }

    #[test]
    fn modules_index() {
        let db = db();
        set_file(&db, "/main.rs", MAIN);
        assert_eq!(
            keys(&db, &RS_MODULES_INDEX),
            ["bar", "plain", "platform", "unix"]
        );
        assert_eq!(names(&db, &RS_MODULES_INDEX, "bar"), ["renamed"]);
        assert_eq!(names(&db, &RS_MODULES_INDEX, "unix"), ["platform"]);
        assert_eq!(names(&db, &RS_MODULES_INDEX, "platform"), ["platform"]);
        assert!(names(&db, &RS_MODULES_INDEX, "Plain").is_empty());
    }

    #[test]
    fn feature_cfg_lang_and_macro_indices() {
        let db = db();
        set_file(&db, "/main.rs", MAIN);
        assert_eq!(
            keys(&db, &RS_FEATURE_INDEX),
            ["min_specialization", "never_type", "specialization"]
        );
        assert_eq!(names(&db, &RS_FEATURE_INDEX, "never_type"), ["INNER_ATTR"]);
        assert_eq!(
            names(&db, &RS_CFG_NOT_TEST_INDEX, RS_CFG_NOT_TEST_INDEX_KEY).len(),
            3
        );
        assert_eq!(names(&db, &RS_LANG_ITEM_INDEX, "sized"), ["Sized"]);
        assert_eq!(
            names(&db, &RS_MACRO_INDEX, RS_MACRO_INDEX_KEY),
            ["exported"]
        );
    }

    #[test]
    fn impl_and_alias_indices() {
        let db = db();
        set_file(&db, "/main.rs", MAIN);
        assert_eq!(
            keys(&db, &RS_IMPL_INDEX),
            ["#T", "S", "[T]", "u32", "{integer}"]
        );
        assert_eq!(names(&db, &RS_IMPL_INDEX, "S"), ["IMPL_ITEM", "IMPL_ITEM"]);
        assert_eq!(names(&db, &RS_IMPL_INDEX, "{integer}"), ["IMPL_ITEM"]);
        assert_eq!(keys(&db, &RS_ALIAS_INDEX), ["Bar", "S"]);
        assert_eq!(names(&db, &RS_ALIAS_INDEX, "S"), ["Alias"]);
        assert_eq!(names(&db, &RS_ALIAS_INDEX, "Bar"), ["Baz"]);
    }

    #[test]
    fn indices_follow_file_updates() {
        let db = db();
        let main = set_file(&db, "/main.rs", MAIN);
        let lib = set_file(&db, "/lib.rs", "struct S; impl S {}");
        assert_eq!(names(&db, &RS_NAMED_ELEMENT_INDEX, "S"), ["S", "S"]);
        assert_eq!(names(&db, &RS_IMPL_INDEX, "S").len(), 3);

        set_file(
            &db,
            "/main.rs",
            "struct T; #[lang = \"copy\"] trait Copy {} mod m;",
        );
        fn files<V>(db: &RoverDb, index: &StubIndex<SmolStr, V>, key: &str) -> Vec<FileId> {
            db.stub_index_get(index, &SmolStr::new(key), &GlobalSearchScope::All)
                .into_iter()
                .map(|(file_id, _)| file_id)
                .collect()
        }
        assert_eq!(files(&db, &RS_GOTO_CLASS_INDEX, "S"), [lib]);
        assert!(files(&db, &RS_NAMED_ELEMENT_INDEX, "Sized").is_empty());
        assert!(files(&db, &RS_MODULES_INDEX, "bar").is_empty());
        assert!(files(&db, &RS_FEATURE_INDEX, "never_type").is_empty());
        assert!(files(&db, &RS_CFG_NOT_TEST_INDEX, RS_CFG_NOT_TEST_INDEX_KEY).is_empty());
        assert!(files(&db, &RS_LANG_ITEM_INDEX, "sized").is_empty());
        assert!(files(&db, &RS_MACRO_INDEX, RS_MACRO_INDEX_KEY).is_empty());
        assert!(files(&db, &RS_ALIAS_INDEX, "S").is_empty());
        assert_eq!(names(&db, &RS_NAMED_ELEMENT_INDEX, "S"), ["S"]);
        assert_eq!(names(&db, &RS_IMPL_INDEX, "S"), ["IMPL_ITEM"]);
        assert_eq!(names(&db, &RS_NAMED_ELEMENT_INDEX, "T"), ["T"]);
        assert_eq!(names(&db, &RS_LANG_ITEM_INDEX, "copy"), ["Copy"]);
        assert_eq!(names(&db, &RS_MODULES_INDEX, "m"), ["m"]);
        let in_main = db.stub_index_get(
            &RS_NAMED_ELEMENT_INDEX,
            &SmolStr::new("T"),
            &GlobalSearchScope::files([main]),
        );
        assert_eq!(in_main.len(), 1);

        db.apply_change(
            Change::new()
                .delete_file(VfsPath::new_memory("/lib.rs"))
                .clone(),
        )
        .unwrap();
        assert!(names(&db, &RS_NAMED_ELEMENT_INDEX, "S").is_empty());
        assert!(names(&db, &RS_IMPL_INDEX, "S").is_empty());
    }

    #[test]
    fn stub_only_traversal_from_index() {
        let db = db();
        let file = set_file(&db, "/main.rs", MAIN);
        db.unload_ast(file);
        db.check_ast_not_loaded(move |it| it == file);

        let [(file_id, stub_id)] = db.stub_index_get(
            &RS_GOTO_CLASS_INDEX,
            &SmolStr::new("S"),
            &GlobalSearchScope::All,
        )[..] else {
            panic!("expected a single `S`");
        };
        let tree = db.file_stub(file_id).unwrap();
        let structure = PsiNode::<RsStructItem>::from_stub_tree(file_id, &tree, stub_id).unwrap();
        assert!(structure.is_stub_based());
        let fields = structure
            .block_fields(&db)
            .unwrap()
            .named_field_decl_list(&db);
        let field_names: Vec<_> = fields
            .iter()
            .map(|field| {
                field
                    .stub(&db)
                    .unwrap()
                    .payload::<RsStubPayload>()
                    .unwrap()
                    .name()
                    .unwrap()
                    .to_owned()
            })
            .collect();
        assert_eq!(field_names, ["a", "b"]);
        assert!(fields[0].vis(&db).is_some());
        assert!(fields[1].vis(&db).is_none());
        assert!(structure.tuple_fields(&db).is_none());
        assert!(!db.is_ast_loaded(file));
    }

    #[test]
    fn fingerprints() {
        let (root, types) = {
            let text = "type A = ((i32)); type B = &&[u8; 2]; type C = *mut T; type D = fn(); type E = dyn Tr; \
                        type F = impl Tr; type G = _; type H = (); type I = !; type J = (u8, u8); type K = m!(); \
                        type L = f64; type M = Self;";
            let root = rover_syntax::parser::parse_file(text, FileId(0)).syntax_node();
            (
                root.clone(),
                crate::stubs::stub_builder::RsStubBuilder::build(&root),
            )
        };
        drop(root);
        let fingerprints: Vec<Vec<SmolStr>> = RsStubNode::root(&types)
            .unwrap()
            .children_of_kind(TYPE_ALIAS)
            .map(|alias| ty_fingerprints(alias.type_reference().unwrap(), &["T"]).into_vec())
            .collect();
        let expected: Vec<Vec<&str>> = vec![
            vec!["i32", "{integer}"],
            vec!["[T;]"],
            vec!["*T"],
            vec!["fn()"],
            vec!["dyn T"],
            vec![],
            vec![],
            vec!["()"],
            vec!["!"],
            vec!["(tuple)"],
            vec!["#T"],
            vec!["f64", "{float}"],
            vec!["Self"],
        ];
        assert_eq!(fingerprints, expected);
    }

    #[test]
    fn mod_path_helpers() {
        assert_eq!(path_file_name("a/b/c.rs"), "c.rs");
        assert_eq!(path_file_name("a\\b"), "b");
        assert_eq!(path_file_name("mod.rs"), "mod.rs");
        assert_eq!(path_parent("a/b/mod.rs"), "a/b");
        assert_eq!(path_parent("mod.rs"), "");
        assert_eq!(name_without_extension("foo.rs"), "foo");
        assert_eq!(name_without_extension("foo"), "foo");
    }
}
