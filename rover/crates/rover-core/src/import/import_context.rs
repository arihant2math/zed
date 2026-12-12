//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/import/ImportContext.kt

use std::fmt;
use std::sync::Arc;

use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsMacroCall, RsMetaItem, RsPatBinding, RsPath, RsPathExpr, RsStructLiteral, RsTraitRef,
    RsTypeReference,
};
use rover_syntax::parser::rust_parser_util::PathParsingMode;
use rover_syntax::red::SyntaxElement;
use smol_str::SmolStr;

use crate::lang_core::rs_psi_pattern::RsPsiPattern;
use crate::psi::element::{AnyRsMod, AnyRsNamedElement, PsiNode, RsElement};
use crate::psi::ext::{
    AnyRsQualifiedNamedElement, RsFieldsOwner, RsFunctionExt, RsMetaItemExt, RsPathExt,
    RsReferenceElementBase,
};
use crate::resolve::namespace::NamespaceRsNamedElementExt;
use crate::resolve::scope_entry::Namespaces;
use crate::resolve2::{CrateDefMap, ModData, RsModInfo, get_mod_info};

/// The place where auto-import or completion of out-of-scope items is invoked.
pub struct ImportContext {
    /// Info of the mod in which auto-import or completion is called.
    pub root_info: RsModInfo,
    /// The mod in which auto-import or completion is called.
    pub root_mod: AnyRsMod,
    pub type_: Type,
    pub path_info: Option<PathInfo>,
}

impl ImportContext {
    pub fn root_mod_data(&self) -> &ModData {
        &self.root_info.mod_data
    }

    pub fn root_def_map(&self) -> &CrateDefMap {
        &self.root_info.def_map
    }

    pub fn from_rs_path(
        db: &RoverDb,
        path: &PsiNode<RsPath>,
        type_: Type,
    ) -> Option<ImportContext> {
        let path_info = PathInfo::from(db, path, type_ == Type::Completion);
        ImportContext::from_rs_element(db, path, type_, Some(path_info))
    }

    pub fn from_rs_element(
        db: &RoverDb,
        context: &impl RsElement,
        type_: Type,
        path_info: Option<PathInfo>,
    ) -> Option<ImportContext> {
        let root_mod = context.containing_mod(db)?;
        let root_info = get_mod_info(db, &root_mod.clone().into())?;
        Some(ImportContext {
            root_info,
            root_mod,
            type_,
            path_info,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Type {
    AutoImport,
    Completion,
    Other,
}

/// Decides whether a candidate fits the namespaces the path being imported can refer to.
pub type NamespaceFilter = Arc<dyn Fn(&RoverDb, &AnyRsQualifiedNamedElement) -> bool + Send + Sync>;

/// Information about the path being imported, used to filter and check candidates.
#[derive(Clone)]
pub struct PathInfo {
    pub root_path_text: Option<String>,
    pub root_path_parsing_mode: Option<PathParsingMode>,
    pub root_path_allowed_namespaces: Option<Namespaces>,
    pub next_segments: Option<Vec<SmolStr>>,
    pub namespace_filter: NamespaceFilter,
    pub parent_is_meta_item: bool,
}

impl PathInfo {
    pub fn from(db: &RoverDb, path: &PsiNode<RsPath>, is_completion: bool) -> PathInfo {
        let root_path = Some(path.root_path(db)).filter(|root_path| root_path != path);
        PathInfo {
            root_path_text: root_path.as_ref().map(|root_path| root_path.text(db)),
            root_path_parsing_mode: root_path
                .as_ref()
                .map(|root_path| root_path.path_parsing_mode(db)),
            root_path_allowed_namespaces: root_path.as_ref().map(|root_path| {
                root_path.allowed_namespaces(db, is_completion, root_path.parent(db).as_ref())
            }),
            next_segments: get_next_segments(db, path),
            namespace_filter: namespace_filter(db, path, is_completion),
            parent_is_meta_item: path
                .parent(db)
                .is_some_and(|parent| RsMetaItem::can_cast(parent.raw_kind())),
        }
    }
}

impl fmt::Debug for PathInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PathInfo")
            .field("root_path_text", &self.root_path_text)
            .field("root_path_parsing_mode", &self.root_path_parsing_mode)
            .field(
                "root_path_allowed_namespaces",
                &self.root_path_allowed_namespaces,
            )
            .field("next_segments", &self.next_segments)
            .field("parent_is_meta_item", &self.parent_is_meta_item)
            .finish_non_exhaustive()
    }
}

/// ```text
/// foo1::foo2::foo3::foo4
/// ~~~~~~~~~~ path
///             ~~~~~~~~~~ next segments
/// ```
fn get_next_segments(db: &RoverDb, path: &PsiNode<RsPath>) -> Option<Vec<SmolStr>> {
    let mut segments = Vec::new();
    let mut current = path.parent(db)?.cast::<RsPath>()?;
    loop {
        segments.push(RsReferenceElementBase::reference_name(&current, db)?);
        match current
            .parent(db)
            .and_then(|parent| parent.cast::<RsPath>())
        {
            Some(parent) => current = parent,
            None => return Some(segments),
        }
    }
}

fn namespace_filter(db: &RoverDb, path: &PsiNode<RsPath>, is_completion: bool) -> NamespaceFilter {
    use AnyRsQualifiedNamedElement as E;

    let Some(context) = path.context(db) else {
        return Arc::new(|_, _| true);
    };
    let kind = context.raw_kind();
    if RsTypeReference::can_cast(kind) {
        Arc::new(|_, e| {
            matches!(
                e,
                E::EnumItem(_)
                    | E::StructItem(_)
                    | E::TraitItem(_)
                    | E::TypeAlias(_)
                    | E::Macro(_)
                    | E::Macro2(_)
            )
        })
    } else if RsPathExpr::can_cast(kind) {
        Arc::new(move |_, e| match e {
            E::EnumItem(_) => is_completion,
            E::StructItem(_)
            | E::EnumVariant(_)
            | E::Constant(_)
            | E::Function(_)
            | E::TypeAlias(_)
            | E::Macro(_)
            | E::Macro2(_) => true,
            _ => false,
        })
    } else if RsTraitRef::can_cast(kind) {
        Arc::new(|_, e| matches!(e, E::TraitItem(_)))
    } else if RsStructLiteral::can_cast(kind) {
        Arc::new(|db, e| match e {
            E::StructItem(it) => RsFieldsOwner::block_fields(it, db).is_some(),
            E::EnumVariant(it) => RsFieldsOwner::block_fields(it, db).is_some(),
            E::TypeAlias(_) => true,
            _ => false,
        })
    } else if RsPatBinding::can_cast(kind) {
        Arc::new(|_, e| {
            matches!(
                e,
                E::EnumItem(_)
                    | E::EnumVariant(_)
                    | E::StructItem(_)
                    | E::TypeAlias(_)
                    | E::Constant(_)
                    | E::Function(_)
            )
        })
    } else if RsPath::can_cast(kind) {
        Arc::new(|db, e| has_namespaces(db, e, Namespaces::TYPES))
    } else if RsMacroCall::can_cast(kind) {
        Arc::new(|db, e| has_namespaces(db, e, Namespaces::MACROS))
    } else if let Some(meta_item) = context.cast::<RsMetaItem>() {
        if meta_item.is_root_meta_item(db, None) {
            Arc::new(|db, e| match e {
                E::Function(it) => it.is_attribute_proc_macro_def(db),
                _ => false,
            })
        } else if RsPsiPattern::derived_trait_meta_item()
            .accepts(&SyntaxElement::from(meta_item.syntax(db)))
        {
            Arc::new(|db, e| match e {
                E::Function(it) => it.is_custom_derive_proc_macro_def(db),
                _ => false,
            })
        } else {
            Arc::new(|_, _| true)
        }
    } else {
        Arc::new(|_, _| true)
    }
}

fn has_namespaces(
    db: &RoverDb,
    element: &AnyRsQualifiedNamedElement,
    namespaces: Namespaces,
) -> bool {
    element
        .cast::<AnyRsNamedElement>()
        .is_some_and(|element| element.namespaces(db).intersects(namespaces))
}

pub trait ImportContextExt {
    fn path_parsing_mode(&self, db: &RoverDb) -> PathParsingMode;
}

impl ImportContextExt for PsiNode<RsPath> {
    fn path_parsing_mode(&self, db: &RoverDb) -> PathParsingMode {
        match self.parent(db).map(|parent| parent.kind()) {
            Some(
                SyntaxKind::PATH_EXPR
                | SyntaxKind::STRUCT_LITERAL
                | SyntaxKind::PAT_STRUCT
                | SyntaxKind::PAT_TUPLE_STRUCT,
            ) => PathParsingMode::Value,
            _ => PathParsingMode::Type,
        }
    }
}
