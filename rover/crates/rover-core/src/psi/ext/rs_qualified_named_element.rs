//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsQualifiedNamedElement.kt

use std::fmt;
use std::hash::{Hash, Hasher};

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsConstant, RsEnumItem, RsEnumVariant, RsFunction, RsMacro, RsMacro2, RsModDeclItem, RsModItem,
    RsNamedFieldDecl, RsStructItem, RsTraitAlias, RsTraitItem, RsTypeAlias, RsTypeReference,
};
use rover_syntax::syntax_editor::SyntaxEditor;
use smol_str::SmolStr;

use crate::psi::element::{AnyRsElement, AnyRsMod, PsiNode, RsElement, RsFileNode, RsNode};
use crate::psi::ext::RsNamedElement;
use crate::psi::rs_file::RsFile;
use crate::resolve::scope_entry::Namespaces;

/// A named element that can be referred to by a path from the crate root.
pub trait RsQualifiedNamedElement: RsNamedElement {
    /// The path of the element relative to the crate root, starting with `::` unless empty.
    fn crate_relative_path(&self, db: &RoverDb) -> Option<String>;
}

any_rs_enum! {
    $ dispatch_qualified_named_element;
    /// An IntelliJ-Rust `RsQualifiedNamedElement`.
    AnyRsQualifiedNamedElement {
        File(RsFileNode) = FILE,
        Function(RsFunction) = FUNCTION,
        Constant(RsConstant) = CONSTANT,
        ModItem(RsModItem) = MOD_ITEM,
        ModDeclItem(RsModDeclItem) = MOD_DECL_ITEM,
        StructItem(RsStructItem) = STRUCT_ITEM,
        EnumItem(RsEnumItem) = ENUM_ITEM,
        EnumVariant(RsEnumVariant) = ENUM_VARIANT,
        NamedFieldDecl(RsNamedFieldDecl) = NAMED_FIELD_DECL,
        TraitItem(RsTraitItem) = TRAIT_ITEM,
        TraitAlias(RsTraitAlias) = TRAIT_ALIAS,
        TypeAlias(RsTypeAlias) = TYPE_ALIAS,
        Macro(RsMacro) = MACRO,
        Macro2(RsMacro2) = MACRO_2,
    }
}

macro_rules! qualified_named_elements {
    ($($node:ty),+ $(,)?) => {
        $(
            impl RsQualifiedNamedElement for PsiNode<$node> {
                fn crate_relative_path(&self, db: &RoverDb) -> Option<String> {
                    todo!()
                }
            }
        )+
    };
}

qualified_named_elements!(
    RsFileNode,
    RsFunction,
    RsConstant,
    RsModItem,
    RsModDeclItem,
    RsStructItem,
    RsEnumItem,
    RsEnumVariant,
    RsNamedFieldDecl,
    RsTraitItem,
    RsTraitAlias,
    RsTypeAlias,
    RsMacro,
    RsMacro2,
);

impl RsNamedElement for AnyRsQualifiedNamedElement {
    fn name(&self, db: &RoverDb) -> Option<SmolStr> {
        dispatch_qualified_named_element!(self, |it| it.name(db))
    }

    fn set_name(&self, db: &RoverDb, editor: &mut SyntaxEditor, name: &str) {
        dispatch_qualified_named_element!(self, |it| it.set_name(db, editor, name))
    }
}

impl RsQualifiedNamedElement for AnyRsQualifiedNamedElement {
    fn crate_relative_path(&self, db: &RoverDb) -> Option<String> {
        dispatch_qualified_named_element!(self, |it| it.crate_relative_path(db))
    }
}

pub trait RsQualifiedNamedElementExt: RsQualifiedNamedElement {
    /// The path of the element starting with the name of its crate.
    fn qualified_name(&self, db: &RoverDb) -> Option<String>;

    /// The path of the element starting with `crate` if `context` is in the same crate, with
    /// the crate name otherwise.
    fn qualified_name_in_crate(&self, db: &RoverDb, context: &impl RsElement) -> Option<String>;

    /// The path of the element relative to the module `context`: for `crate::inner1::inner2::foo`
    /// and `crate::inner1` it is `inner2::foo`.
    fn qualified_name_relative_to(&self, db: &RoverDb, context: &AnyRsMod) -> Option<String>;
}

impl<T: RsQualifiedNamedElement + ?Sized> RsQualifiedNamedElementExt for T {
    fn qualified_name(&self, db: &RoverDb) -> Option<String> {
        todo!()
    }

    fn qualified_name_in_crate(&self, db: &RoverDb, context: &impl RsElement) -> Option<String> {
        todo!()
    }

    fn qualified_name_relative_to(&self, db: &RoverDb, context: &AnyRsMod) -> Option<String> {
        todo!()
    }
}

/// `absolute_path` (starting with `crate`) relative to the module `context` if it is inside the
/// module, prefixed with `self::` if it could be confused with a crate name.
pub fn convert_path_to_relative_if_possible(
    db: &RoverDb,
    context: &AnyRsMod,
    absolute_path: &str,
) -> String {
    todo!()
}

/// The path of an item in rustdoc terms: the crate, the modules, the item page and the anchors
/// of the nested items, like `std/vec/struct.Vec.html#method.push`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsQualifiedName {
    pub crate_name: String,
    pub mod_segments: Vec<String>,
    pub parent_item: Item,
    pub child_items: Vec<Item>,
}

impl RsQualifiedName {
    fn new(
        crate_name: String,
        mod_segments: Vec<String>,
        parent_item: Item,
        child_items: Vec<Item>,
    ) -> RsQualifiedName {
        RsQualifiedName {
            crate_name,
            mod_segments,
            parent_item,
            child_items,
        }
    }

    fn item_type(&self) -> ItemType {
        self.child_items.last().unwrap_or(&self.parent_item).type_
    }

    /// The rustdoc URL path of the item, like `std/vec/struct.Vec.html#method.push`.
    pub fn to_url_path(&self) -> String {
        todo!()
    }

    /// The element this qualified name refers to, resolved in the context of `context`.
    pub fn find_psi_element(
        &self,
        db: &RoverDb,
        context: &AnyRsElement,
    ) -> Option<AnyRsQualifiedNamedElement> {
        todo!()
    }

    /// Resolves names of elements that can be referred to by a Rust path, unlike fields.
    fn resolve_to_path_based_element(
        &self,
        db: &RoverDb,
        crate_root: &RsFile,
    ) -> Option<AnyRsQualifiedNamedElement> {
        todo!()
    }

    fn resolve_to_field(
        &self,
        db: &RoverDb,
        crate_root: &RsFile,
    ) -> Option<PsiNode<RsNamedFieldDecl>> {
        todo!()
    }

    fn find_crate_root(db: &RoverDb, crate_name: &str, context: &AnyRsElement) -> Option<RsFile> {
        todo!()
    }

    /// Parses a rustdoc URL path, like `std/vec/struct.Vec.html#method.push`.
    pub fn from_string(path: &str) -> Option<RsQualifiedName> {
        todo!()
    }

    fn parent_item_from_string(prev_segment: &str, raw: &str) -> Option<Item> {
        todo!()
    }

    fn child_items_from_string(raw: &str) -> Option<Vec<Item>> {
        todo!()
    }

    /// The qualified name of an element.
    pub fn from_rs_qualified_named_element(
        db: &RoverDb,
        element: &AnyRsQualifiedNamedElement,
    ) -> Option<RsQualifiedName> {
        todo!()
    }

    /// The qualified name of a primitive type path or a keyword.
    pub fn from_psi_element(db: &RoverDb, element: &PsiNode<RsNode>) -> Option<RsQualifiedName> {
        todo!()
    }

    fn parent_item_of(db: &RoverDb, element: &AnyRsQualifiedNamedElement) -> Option<Item> {
        todo!()
    }

    fn type_reference_to_parent_item(
        db: &RoverDb,
        type_reference: &PsiNode<RsTypeReference>,
    ) -> Option<Item> {
        todo!()
    }

    fn to_parent_item(db: &RoverDb, element: &AnyRsQualifiedNamedElement) -> Option<Item> {
        todo!()
    }

    fn parent_item_type(
        db: &RoverDb,
        element: &AnyRsQualifiedNamedElement,
    ) -> Option<ParentItemType> {
        todo!()
    }

    fn to_child_items(db: &RoverDb, element: &AnyRsQualifiedNamedElement) -> Option<Vec<Item>> {
        todo!()
    }

    fn child_item_type(
        db: &RoverDb,
        element: &AnyRsQualifiedNamedElement,
    ) -> Option<ChildItemType> {
        todo!()
    }
}

/// A segment of a [`RsQualifiedName`] page or anchor: `type.name`. Equality ignores the
/// element.
#[derive(Debug, Clone)]
pub struct Item {
    pub name: String,
    pub type_: ItemType,
    pub element: Option<AnyRsElement>,
}

impl Item {
    pub fn new(name: impl Into<String>, type_: ItemType, element: Option<AnyRsElement>) -> Item {
        Item {
            name: name.into(),
            type_,
            element,
        }
    }

    pub fn primitive(name: impl Into<String>) -> Item {
        Item::new(name, ItemType::Parent(ParentItemType::Primitive), None)
    }

    pub fn keyword(name: impl Into<String>) -> Item {
        Item::new(name, ItemType::Parent(ParentItemType::Keyword), None)
    }
}

impl PartialEq for Item {
    fn eq(&self, other: &Item) -> bool {
        self.name == other.name && self.type_ == other.type_
    }
}

impl Eq for Item {}

impl Hash for Item {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.name.hash(state);
        self.type_.hash(state);
    }
}

impl fmt::Display for Item {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.type_, self.name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ItemType {
    Parent(ParentItemType),
    Child(ChildItemType),
}

impl ItemType {
    /// The namespaces the items of the type live in, `None` for primitives and keywords.
    fn namespace(self) -> Option<Namespaces> {
        todo!()
    }
}

impl fmt::Display for ItemType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ItemType::Parent(it) => fmt::Display::fmt(it, f),
            ItemType::Child(it) => fmt::Display::fmt(it, f),
        }
    }
}

/// The type of an item that has its own rustdoc page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ParentItemType {
    Struct,
    Union,
    Enum,
    Trait,
    Traitalias,
    Type,
    Fn,
    Constant,
    Macro,
    Attr,
    Derive,
    Primitive,
    Keyword,
    /// Rustdoc generates `path/mod_name/index.html` links for modules.
    Mod,
    /// Rustdoc generates `crate_name/index.html` links for crates.
    Crate,
}

impl ParentItemType {
    pub fn from_string(name: &str) -> Option<ParentItemType> {
        Some(match name {
            "struct" => ParentItemType::Struct,
            "union" => ParentItemType::Union,
            "enum" => ParentItemType::Enum,
            "trait" => ParentItemType::Trait,
            "traitalias" => ParentItemType::Traitalias,
            "type" => ParentItemType::Type,
            "fn" => ParentItemType::Fn,
            "constant" => ParentItemType::Constant,
            "macro" => ParentItemType::Macro,
            "attr" => ParentItemType::Attr,
            "derive" => ParentItemType::Derive,
            "primitive" => ParentItemType::Primitive,
            "keyword" => ParentItemType::Keyword,
            _ => {
                tracing::warn!("Unexpected parent item type: `{name}`");
                return None;
            }
        })
    }
}

impl fmt::Display for ParentItemType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ParentItemType::Struct => "struct",
            ParentItemType::Union => "union",
            ParentItemType::Enum => "enum",
            ParentItemType::Trait => "trait",
            ParentItemType::Traitalias => "traitalias",
            ParentItemType::Type => "type",
            ParentItemType::Fn => "fn",
            ParentItemType::Constant => "constant",
            ParentItemType::Macro => "macro",
            ParentItemType::Attr => "attr",
            ParentItemType::Derive => "derive",
            ParentItemType::Primitive => "primitive",
            ParentItemType::Keyword => "keyword",
            ParentItemType::Mod => "mod",
            ParentItemType::Crate => "crate",
        })
    }
}

/// The type of an item documented on the page of its parent item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChildItemType {
    Variant,
    Field,
    Structfield,
    Associatedtype,
    Associatedconstant,
    Tymethod,
    Method,
}

impl ChildItemType {
    pub fn from_string(name: &str) -> Option<ChildItemType> {
        Some(match name {
            "variant" => ChildItemType::Variant,
            "field" => ChildItemType::Field,
            "structfield" => ChildItemType::Structfield,
            "associatedtype" => ChildItemType::Associatedtype,
            "associatedconstant" => ChildItemType::Associatedconstant,
            "tymethod" => ChildItemType::Tymethod,
            "method" => ChildItemType::Method,
            _ => {
                tracing::warn!("Unexpected child item type: `{name}`");
                return None;
            }
        })
    }
}

impl fmt::Display for ChildItemType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ChildItemType::Variant => "variant",
            ChildItemType::Field => "field",
            ChildItemType::Structfield => "structfield",
            ChildItemType::Associatedtype => "associatedtype",
            ChildItemType::Associatedconstant => "associatedconstant",
            ChildItemType::Tymethod => "tymethod",
            ChildItemType::Method => "method",
        })
    }
}
