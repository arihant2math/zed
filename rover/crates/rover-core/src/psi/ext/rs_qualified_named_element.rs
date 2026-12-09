//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsQualifiedNamedElement.kt

use std::fmt;
use std::hash::{Hash, Hasher};

use rover_cargo::project::workspace::PackageOrigin;
use rover_cargo::util::rust_crate_util::AutoInjectedCrates;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsArrayType, RsConstant, RsEnumItem, RsEnumVariant, RsFunction, RsMacro, RsMacro2,
    RsModDeclItem, RsModItem, RsNamedFieldDecl, RsPath, RsPathType, RsRefLikeType, RsStructItem,
    RsTraitAlias, RsTraitItem, RsTypeAlias, RsTypeReference,
};
use rover_syntax::parser::rust_parser_util::PathParsingMode;
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;
use smol_str::SmolStr;

use crate::crate_::CrateExt;
use crate::psi::element::{
    AnyRsElement, AnyRsMod, AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode, RsElement,
    RsFileNode, RsNode,
};
use crate::psi::ext::{
    AnyRsAbstractable, AnyRsFieldsOwner, PsiElementSyntaxElementExt, RsAbstractable,
    RsAbstractableExt, RsAbstractableOwner, RsArrayTypeExt, RsElementExt, RsEnumVariantExt,
    RsFieldDeclExt, RsFieldsOwnerExt, RsFunctionExt, RsMod, RsModExt, RsNamedElement,
    RsRefLikeTypeExt, RsReferenceElement, RsStructItemExt, RsStructKind, RsTypeReferenceExt,
};
use crate::psi::rs_code_fragment_factory::RsCodeFragmentFactory;
use crate::psi::rs_file::RsFile;
use crate::psi::rs_psi_impl_util::RsPsiImplUtil;
use crate::resolve::scope_entry::Namespaces;
use crate::types::ty::ty_primitive::TyPrimitive;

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
    ($($node:ty => $path:expr),+ $(,)?) => {
        $(
            impl RsQualifiedNamedElement for PsiNode<$node> {
                fn crate_relative_path(&self, db: &RoverDb) -> Option<String> {
                    $path(db, self)
                }
            }
        )+
    };
}

qualified_named_elements!(
    RsFileNode => mod_path,
    RsFunction => named_path,
    RsConstant => named_path,
    RsModItem => mod_path,
    RsModDeclItem => named_path,
    RsStructItem => named_path,
    RsEnumItem => named_path,
    RsEnumVariant => enum_variant_path,
    RsNamedFieldDecl => named_path,
    RsTraitItem => named_path,
    RsTraitAlias => named_path,
    RsTypeAlias => named_path,
    RsMacro => macro_path,
    RsMacro2 => named_path,
);

fn named_path<N: AstNode + Clone>(db: &RoverDb, element: &PsiNode<N>) -> Option<String>
where
    AnyRsNamedElement: From<PsiNode<N>>,
{
    RsPsiImplUtil::crate_relative_path(db, &PsiNode::clone(element).into())
}

fn mod_path<N: AstNode + Clone>(db: &RoverDb, element: &PsiNode<N>) -> Option<String>
where
    AnyRsMod: From<PsiNode<N>>,
{
    RsPsiImplUtil::mod_crate_relative_path(db, &PsiNode::clone(element).into())
}

fn macro_path(db: &RoverDb, element: &PsiNode<RsMacro>) -> Option<String> {
    element.name(db).map(|name| format!("::{name}"))
}

fn enum_variant_path(db: &RoverDb, element: &PsiNode<RsEnumVariant>) -> Option<String> {
    let variant_name = element.name(db)?;
    let enum_path = element.parent_enum(db).crate_relative_path(db)?;
    Some(format!("{enum_path}::{variant_name}"))
}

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
        let in_crate_path = self.crate_relative_path(db)?;
        let crate_ = self.containing_crate(db).as_not_fake()?;
        Some(format!("{}{in_crate_path}", crate_.norm_name()))
    }

    fn qualified_name_in_crate(&self, db: &RoverDb, context: &impl RsElement) -> Option<String> {
        let crate_relative_path = self.crate_relative_path(db);
        let Some(crate_relative_path) = crate_relative_path else {
            return self.qualified_name(db);
        };
        if context.crate_root(db) != self.crate_root(db) {
            return self.qualified_name(db);
        }

        debug_assert!(crate_relative_path.is_empty() || crate_relative_path.starts_with("::"));
        Some(format!("crate{crate_relative_path}"))
    }

    fn qualified_name_relative_to(&self, db: &RoverDb, context: &AnyRsMod) -> Option<String> {
        let absolute_path = self.qualified_name_in_crate(db, context)?;
        let is_inside_context = self
            .containing_mod(db)
            .is_some_and(|it| it.super_mods(db).contains(context));
        if !is_inside_context {
            return Some(absolute_path);
        }
        Some(convert_path_to_relative_if_possible(
            db,
            context,
            &absolute_path,
        ))
    }
}

/// `absolute_path` (starting with `crate`) relative to the module `context` if it is inside the
/// module, prefixed with `self::` if it could be confused with a crate name.
pub fn convert_path_to_relative_if_possible(
    db: &RoverDb,
    context: &AnyRsMod,
    absolute_path: &str,
) -> String {
    let Some(context_mod_path) = context.crate_relative_path(db) else {
        return absolute_path.to_owned();
    };
    let context_mod_path_prefix = format!("crate{context_mod_path}::");
    let Some(relative_path) = absolute_path.strip_prefix(&context_mod_path_prefix) else {
        return absolute_path.to_owned();
    };

    let Some(cargo_workspace) = context.cargo_workspace(db) else {
        return relative_path.to_owned();
    };
    let conflicts_with_package = cargo_workspace.packages().any(|package| {
        relative_path
            .strip_prefix(&package.norm_name())
            .is_some_and(|rest| rest.starts_with("::"))
    });
    if conflicts_with_package {
        return format!("self::{relative_path}");
    }
    relative_path.to_owned()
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
        let mut segments = vec![self.crate_name.clone()];
        segments.extend(self.mod_segments.iter().cloned());
        let (page_name, anchor) = match self.parent_item.type_ {
            ItemType::Parent(ParentItemType::Mod | ParentItemType::Crate) => {
                ("index.html".to_owned(), String::new())
            }
            _ => {
                let anchor = if self.child_items.is_empty() {
                    String::new()
                } else {
                    let children: Vec<_> = self.child_items.iter().map(Item::to_string).collect();
                    format!("#{}", children.join("."))
                };
                (format!("{}.html", self.parent_item), anchor)
            }
        };
        segments.push(page_name);
        format!("{}{anchor}", segments.join("/"))
    }

    /// The element this qualified name refers to, resolved in the context of `context`.
    pub fn find_psi_element(
        &self,
        db: &RoverDb,
        context: &AnyRsElement,
    ) -> Option<AnyRsQualifiedNamedElement> {
        let crate_root = RsQualifiedName::find_crate_root(db, &self.crate_name, context)?;
        match self.item_type() {
            ItemType::Parent(ParentItemType::Crate) => {
                Some(AnyRsQualifiedNamedElement::File(crate_root.into_psi_node()))
            }
            ItemType::Child(ChildItemType::Field | ChildItemType::Structfield) => self
                .resolve_to_field(db, &crate_root)
                .map(AnyRsQualifiedNamedElement::NamedFieldDecl),
            _ => self.resolve_to_path_based_element(db, &crate_root),
        }
    }

    /// Resolves names of elements that can be referred to by a Rust path, unlike fields.
    fn resolve_to_path_based_element(
        &self,
        db: &RoverDb,
        crate_root: &RsFile,
    ) -> Option<AnyRsQualifiedNamedElement> {
        let item_type = self.item_type();
        let mut segments = vec!["crate"];
        segments.extend(self.mod_segments.iter().map(String::as_str));
        if item_type != ItemType::Parent(ParentItemType::Mod) {
            segments.push(&self.parent_item.name);
        }
        segments.extend(self.child_items.iter().map(|it| it.name.as_str()));
        let path_text = segments.join("::");

        let ns = item_type.namespace()?;
        let context = AnyRsElement::from(crate_root.clone());
        let path = RsCodeFragmentFactory::new(db).create_path(
            &path_text,
            &context,
            PathParsingMode::Type,
            ns,
        )?;
        let results = path.reference(db)?.multi_resolve(db);
        results
            .into_iter()
            .filter_map(|it| AnyRsQualifiedNamedElement::from_psi_node(it.psi()))
            .find(|it| match item_type {
                ItemType::Child(type_) => Some(type_) == RsQualifiedName::child_item_type(db, it),
                ItemType::Parent(type_) => Some(type_) == RsQualifiedName::parent_item_type(db, it),
            })
    }

    fn resolve_to_field(
        &self,
        db: &RoverDb,
        crate_root: &RsFile,
    ) -> Option<PsiNode<RsNamedFieldDecl>> {
        let mut owner_item = self.clone();
        let field_item = owner_item.child_items.pop()?;
        let owner = match owner_item.resolve_to_path_based_element(db, crate_root)? {
            AnyRsQualifiedNamedElement::StructItem(it) => AnyRsFieldsOwner::StructItem(it),
            AnyRsQualifiedNamedElement::EnumVariant(it) => AnyRsFieldsOwner::EnumVariant(it),
            _ => return None,
        };
        // Tuple fields are not supported: they are not qualified named elements.
        owner
            .named_fields(db)
            .into_iter()
            .find(|it| it.name(db).as_deref() == Some(field_item.name.as_str()))
    }

    fn find_crate_root(db: &RoverDb, crate_name: &str, context: &AnyRsElement) -> Option<RsFile> {
        let workspace = context.cargo_workspace(db)?;
        let mut target = None;
        'packages: for package in workspace.packages() {
            let lib_target = package.lib_target();
            if let Some(lib_target) = lib_target.filter(|it| it.norm_name() == crate_name) {
                // there is a fake std crate used as a placeholder for dependencies of std
                if package.origin() == PackageOrigin::StdlibDependency
                    && matches!(crate_name, "std" | "core" | "alloc")
                {
                    continue;
                }
                target = Some(lib_target);
                break;
            }
            for it in package.targets() {
                if it.norm_name() == crate_name {
                    target = Some(it);
                    break 'packages;
                }
            }
        }
        let crate_root = target?.crate_root();
        let file = db.vfs().find_file(&crate_root)?;
        RsFile::from_file_id(db, file.file_id())
    }

    /// Parses a rustdoc URL path, like `std/vec/struct.Vec.html#method.push`.
    pub fn from_string(path: &str) -> Option<RsQualifiedName> {
        let segments: Vec<&str> = path.split('/').collect();
        if segments.len() < 2 {
            return None;
        }
        let last_index = segments.len() - 1;

        let (parent_item, child_items) = if segments.len() == 2 && segments[1] == "index.html" {
            (
                Item::new(segments[0], ItemType::Parent(ParentItemType::Crate), None),
                Vec::new(),
            )
        } else {
            // The last segment contains the item type and name and has the structure
            // `parentItem ( '#' childItem (. childItem)? )?`
            let mut item_parts = segments[last_index].split('#');
            let parent_raw = item_parts.next()?;
            let children_raw = item_parts.next();

            let parent_item =
                RsQualifiedName::parent_item_from_string(segments[last_index - 1], parent_raw)?;
            let child_items = match children_raw {
                Some(raw) => RsQualifiedName::child_items_from_string(raw)?,
                None => Vec::new(),
            };
            (parent_item, child_items)
        };

        Some(RsQualifiedName::new(
            segments[0].to_owned(),
            segments[1..last_index]
                .iter()
                .map(|it| (*it).to_owned())
                .collect(),
            parent_item,
            child_items,
        ))
    }

    fn parent_item_from_string(prev_segment: &str, raw: &str) -> Option<Item> {
        if raw == "index.html" {
            return Some(Item::new(
                prev_segment,
                ItemType::Parent(ParentItemType::Mod),
                None,
            ));
        }
        // The string representation of a parent item has the structure `type.Name.html`
        let parts: Vec<&str> = raw.split('.').collect();
        if parts.len() != 3 || parts[2] != "html" {
            return None;
        }
        let type_ = ParentItemType::from_string(parts[0])?;
        Some(Item::new(parts[1], ItemType::Parent(type_), None))
    }

    fn child_items_from_string(raw: &str) -> Option<Vec<Item>> {
        let parts: Vec<&str> = raw.split('.').collect();
        if parts.len() != 2 && parts.len() != 4 {
            return None;
        }
        parts
            .chunks(2)
            .map(|pair| {
                let type_ = ChildItemType::from_string(pair[0])?;
                Some(Item::new(pair[1], ItemType::Child(type_), None))
            })
            .collect()
    }

    /// The qualified name of an element.
    pub fn from_rs_qualified_named_element(
        db: &RoverDb,
        element: &AnyRsQualifiedNamedElement,
    ) -> Option<RsQualifiedName> {
        let (parent_item, child_items) = match RsQualifiedName::parent_item_of(db, element) {
            Some(parent_item) => (parent_item, RsQualifiedName::to_child_items(db, element)?),
            None => (RsQualifiedName::to_parent_item(db, element)?, Vec::new()),
        };
        let parent_type = parent_item.type_;
        let is_primitive_or_keyword = matches!(
            parent_type,
            ItemType::Parent(ParentItemType::Primitive | ParentItemType::Keyword)
        );
        let crate_name = if is_primitive_or_keyword {
            AutoInjectedCrates::STD.to_owned()
        } else {
            element.containing_crate(db).as_not_fake()?.norm_name()
        };

        let parent_element = parent_item.element.as_ref();
        let without_mod_segments = is_primitive_or_keyword
            || parent_type == ItemType::Parent(ParentItemType::Macro)
                && parent_element.is_some_and(|it| it.kind() == SyntaxKind::MACRO);
        let mod_segments = if without_mod_segments {
            Vec::new()
        } else {
            let parent_element = parent_element?;
            let mod_ = match parent_element.cast::<AnyRsMod>() {
                Some(it) => it,
                None => parent_element.containing_mod(db)?,
            };
            let mut mods = mod_.super_mods(db);
            mods.reverse();
            mods.iter()
                .skip(1)
                .map(|it| it.mod_name(db).map(|name| name.to_string()))
                .collect::<Option<Vec<_>>>()?
        };

        Some(RsQualifiedName::new(
            crate_name,
            mod_segments,
            parent_item,
            child_items,
        ))
    }

    /// The qualified name of a primitive type path or a keyword.
    pub fn from_psi_element(db: &RoverDb, element: &PsiNode<RsNode>) -> Option<RsQualifiedName> {
        let std = || AutoInjectedCrates::STD.to_owned();
        if let Some(path) = element.cast::<RsPath>() {
            let primitive_type = TyPrimitive::from_path(db, &path, true, None)?;
            return Some(RsQualifiedName::new(
                std(),
                Vec::new(),
                Item::primitive(primitive_type.name()),
                Vec::new(),
            ));
        }
        if SyntaxElement::from(element.syntax(db)).is_keyword_like(db) {
            return Some(RsQualifiedName::new(
                std(),
                Vec::new(),
                Item::keyword(element.text(db)),
                Vec::new(),
            ));
        }
        None
    }

    fn parent_item_of(db: &RoverDb, element: &AnyRsQualifiedNamedElement) -> Option<Item> {
        let abstractable = match element {
            AnyRsQualifiedNamedElement::Function(it) => {
                Some(AnyRsAbstractable::Function(it.clone()))
            }
            AnyRsQualifiedNamedElement::Constant(it) => {
                Some(AnyRsAbstractable::Constant(it.clone()))
            }
            AnyRsQualifiedNamedElement::TypeAlias(it) => {
                Some(AnyRsAbstractable::TypeAlias(it.clone()))
            }
            _ => None,
        };
        let parent_item = if let Some(abstractable) = abstractable {
            match abstractable.owner(db) {
                RsAbstractableOwner::Trait(trait_) => AnyRsQualifiedNamedElement::TraitItem(trait_),
                RsAbstractableOwner::Impl { impl_, .. } => {
                    let type_reference = impl_.type_reference(db)?;
                    return RsQualifiedName::type_reference_to_parent_item(db, &type_reference);
                }
                _ => return None,
            }
        } else {
            match element {
                AnyRsQualifiedNamedElement::EnumVariant(it) => {
                    AnyRsQualifiedNamedElement::EnumItem(it.parent_enum(db))
                }
                AnyRsQualifiedNamedElement::NamedFieldDecl(it) => match it.owner(db)? {
                    AnyRsFieldsOwner::EnumVariant(variant) => {
                        AnyRsQualifiedNamedElement::EnumItem(variant.parent_enum(db))
                    }
                    AnyRsFieldsOwner::StructItem(struct_item) => {
                        AnyRsQualifiedNamedElement::StructItem(struct_item)
                    }
                },
                _ => return None,
            }
        };
        RsQualifiedName::to_parent_item(db, &parent_item)
    }

    fn type_reference_to_parent_item(
        db: &RoverDb,
        type_reference: &PsiNode<RsTypeReference>,
    ) -> Option<Item> {
        let type_ = type_reference.skip_parens(db);
        match type_.kind() {
            SyntaxKind::TUPLE_TYPE => Some(Item::primitive("tuple")),
            SyntaxKind::FN_POINTER_TYPE => Some(Item::primitive("fn")),
            SyntaxKind::ARRAY_TYPE => {
                let is_slice = type_.cast::<RsArrayType>()?.is_slice(db);
                Some(Item::primitive(if is_slice { "slice" } else { "array" }))
            }
            SyntaxKind::REF_LIKE_TYPE => {
                let ref_like = type_.cast::<RsRefLikeType>()?;
                if ref_like.is_ref(db) {
                    Some(Item::primitive("reference"))
                } else if ref_like.is_pointer(db) {
                    Some(Item::primitive("pointer"))
                } else {
                    None
                }
            }
            SyntaxKind::UNIT_TYPE => Some(Item::primitive("unit")),
            SyntaxKind::NEVER_TYPE => Some(Item::primitive("never")),
            SyntaxKind::PATH_TYPE => {
                let path = type_.cast::<RsPathType>()?.path(db)?;
                if let Some(primitive_type) = TyPrimitive::from_path(db, &path, true, None) {
                    return Some(Item::primitive(primitive_type.name()));
                }
                let resolved = path.reference(db)?.resolve(db)?;
                let element = AnyRsQualifiedNamedElement::from_psi_node(resolved.psi())?;
                RsQualifiedName::to_parent_item(db, &element)
            }
            _ => None,
        }
    }

    fn to_parent_item(db: &RoverDb, element: &AnyRsQualifiedNamedElement) -> Option<Item> {
        let item_type = RsQualifiedName::parent_item_type(db, element)?;

        let name = match item_type {
            ParentItemType::Crate => element
                .containing_crate(db)
                .as_not_fake()
                .map(|it| it.norm_name()),
            ParentItemType::Mod => element
                .cast::<AnyRsMod>()
                .and_then(|it| it.mod_name(db))
                .map(|it| it.to_string()),
            ParentItemType::Derive => match element {
                AnyRsQualifiedNamedElement::Function(it) => {
                    it.proc_macro_name(db).map(|it| it.to_string())
                }
                _ => None,
            },
            _ => element.name(db).map(|it| it.to_string()),
        }?;

        Some(Item::new(
            name,
            ItemType::Parent(item_type),
            AnyRsElement::from_psi_node(element.psi()),
        ))
    }

    fn parent_item_type(
        db: &RoverDb,
        element: &AnyRsQualifiedNamedElement,
    ) -> Option<ParentItemType> {
        Some(match element {
            AnyRsQualifiedNamedElement::StructItem(it) => match it.struct_kind(db) {
                RsStructKind::Struct => ParentItemType::Struct,
                RsStructKind::Union => ParentItemType::Union,
            },
            AnyRsQualifiedNamedElement::EnumItem(_) => ParentItemType::Enum,
            AnyRsQualifiedNamedElement::TraitItem(_) => ParentItemType::Trait,
            AnyRsQualifiedNamedElement::TraitAlias(_) => ParentItemType::Traitalias,
            AnyRsQualifiedNamedElement::TypeAlias(_) => ParentItemType::Type,
            AnyRsQualifiedNamedElement::Function(it) => {
                if !it.is_proc_macro_def(db) {
                    ParentItemType::Fn
                } else if it.is_custom_derive_proc_macro_def(db) {
                    ParentItemType::Derive
                } else if it.is_attribute_proc_macro_def(db) {
                    ParentItemType::Attr
                } else if it.is_bang_proc_macro_def(db) {
                    ParentItemType::Macro
                } else {
                    return None;
                }
            }
            AnyRsQualifiedNamedElement::Constant(_) => ParentItemType::Constant,
            AnyRsQualifiedNamedElement::Macro(_) | AnyRsQualifiedNamedElement::Macro2(_) => {
                ParentItemType::Macro
            }
            AnyRsQualifiedNamedElement::File(it) => {
                if it.is_crate_root(db) {
                    ParentItemType::Crate
                } else {
                    ParentItemType::Mod
                }
            }
            AnyRsQualifiedNamedElement::ModItem(it) => {
                if it.is_crate_root(db) {
                    ParentItemType::Crate
                } else {
                    ParentItemType::Mod
                }
            }
            AnyRsQualifiedNamedElement::ModDeclItem(_) => ParentItemType::Mod,
            AnyRsQualifiedNamedElement::EnumVariant(_)
            | AnyRsQualifiedNamedElement::NamedFieldDecl(_) => {
                tracing::warn!("Unexpected type: `{element:?}`");
                return None;
            }
        })
    }

    fn to_child_items(db: &RoverDb, element: &AnyRsQualifiedNamedElement) -> Option<Vec<Item>> {
        let name = element.name(db)?;
        let type_ = RsQualifiedName::child_item_type(db, element)?;
        let mut result = Vec::new();
        if type_ == ChildItemType::Field {
            // The only case when `child_item_type` returns `Field`
            let AnyRsQualifiedNamedElement::NamedFieldDecl(field) = element else {
                return None;
            };
            let Some(AnyRsFieldsOwner::EnumVariant(owner)) = field.owner(db) else {
                return None;
            };
            let variant_name = owner.name(db)?;
            result.push(Item::new(
                variant_name.to_string(),
                ItemType::Child(ChildItemType::Variant),
                AnyRsElement::from_psi_node(owner.psi()),
            ));
        }
        result.push(Item::new(
            name.to_string(),
            ItemType::Child(type_),
            AnyRsElement::from_psi_node(element.psi()),
        ));
        Some(result)
    }

    fn child_item_type(
        db: &RoverDb,
        element: &AnyRsQualifiedNamedElement,
    ) -> Option<ChildItemType> {
        match element {
            AnyRsQualifiedNamedElement::EnumVariant(_) => Some(ChildItemType::Variant),
            AnyRsQualifiedNamedElement::NamedFieldDecl(it) => match it.owner(db)? {
                AnyRsFieldsOwner::StructItem(_) => Some(ChildItemType::Structfield),
                AnyRsFieldsOwner::EnumVariant(_) => Some(ChildItemType::Field),
            },
            AnyRsQualifiedNamedElement::TypeAlias(_) => Some(ChildItemType::Associatedtype),
            AnyRsQualifiedNamedElement::Constant(_) => Some(ChildItemType::Associatedconstant),
            AnyRsQualifiedNamedElement::Function(it) => Some(if it.is_abstract(db) {
                ChildItemType::Tymethod
            } else {
                ChildItemType::Method
            }),
            _ => None,
        }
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
        Some(match self {
            ItemType::Parent(ParentItemType::Struct) => Namespaces::TYPES_N_VALUES,
            ItemType::Parent(
                ParentItemType::Union
                | ParentItemType::Enum
                | ParentItemType::Trait
                | ParentItemType::Traitalias
                | ParentItemType::Type
                | ParentItemType::Mod
                | ParentItemType::Crate,
            ) => Namespaces::TYPES,
            ItemType::Parent(ParentItemType::Fn | ParentItemType::Constant) => Namespaces::VALUES,
            // including bang proc macros
            ItemType::Parent(
                ParentItemType::Macro | ParentItemType::Attr | ParentItemType::Derive,
            ) => Namespaces::MACROS,
            ItemType::Parent(ParentItemType::Primitive | ParentItemType::Keyword) => return None,
            ItemType::Child(ChildItemType::Variant) => Namespaces::TYPES_N_VALUES,
            ItemType::Child(ChildItemType::Field | ChildItemType::Structfield) => {
                tracing::error!("fields are handled separately");
                return None;
            }
            ItemType::Child(ChildItemType::Associatedtype) => Namespaces::TYPES,
            ItemType::Child(
                ChildItemType::Associatedconstant | ChildItemType::Tymethod | ChildItemType::Method,
            ) => Namespaces::VALUES,
        })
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

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(path: &str) {
        let name = RsQualifiedName::from_string(path).unwrap();
        assert_eq!(name.to_url_path(), path);
    }

    #[test]
    fn url_paths_round_trip() {
        round_trip("std/index.html");
        round_trip("std/vec/index.html");
        round_trip("std/vec/struct.Vec.html");
        round_trip("std/vec/struct.Vec.html#method.push");
        round_trip("std/option/enum.Option.html#variant.Some");
        round_trip("foo/enum.E.html#variant.V.field.x");
    }

    #[test]
    fn parses_items() {
        let name = RsQualifiedName::from_string("std/vec/struct.Vec.html#method.push").unwrap();
        assert_eq!(name.crate_name, "std");
        assert_eq!(name.mod_segments, ["vec"]);
        assert_eq!(
            name.parent_item,
            Item::new("Vec", ItemType::Parent(ParentItemType::Struct), None)
        );
        assert_eq!(
            name.child_items,
            [Item::new(
                "push",
                ItemType::Child(ChildItemType::Method),
                None
            )]
        );
        assert_eq!(name.item_type(), ItemType::Child(ChildItemType::Method));
    }

    #[test]
    fn rejects_malformed_paths() {
        assert!(RsQualifiedName::from_string("std").is_none());
        assert!(RsQualifiedName::from_string("std/vec/Vec.html").is_none());
        assert!(RsQualifiedName::from_string("std/vec/bogus.Vec.html").is_none());
        assert!(RsQualifiedName::from_string("std/vec/struct.Vec.html#method").is_none());
        assert!(RsQualifiedName::from_string("std/vec/struct.Vec.html#method.a.b").is_none());
    }
}
