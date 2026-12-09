//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/RsPsiImplUtil.kt

use rover_base::vfs::VfsPath;
use rover_cargo::project::workspace::TargetKind;
use rover_db::{GlobalSearchScope, RoverDb};

use crate::crate_::Crate;
use crate::macros::RsExpandedElementPsiElementExt;
use crate::psi::element::{
    AnyRsElement, AnyRsItemElement, AnyRsMod, AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode,
    RsElement, RsNode,
};
use crate::psi::ext::{
    AnyRsFieldDecl, AnyRsFieldsOwner, AnyRsGenericDeclaration, RsElementExt, RsEnumVariantExt,
    RsItemsOwnerExt, RsMod, RsModExt, RsNamedElement, RsQualifiedNamedElement, RsTraitRefExt,
    RsVisibility, RsVisible,
};
use crate::resolve2::FacadeMetaInfoRsModExt;

/// IntelliJ's `LocalSearchScope`: the subtrees of the given elements.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LocalSearchScope {
    pub scope: Vec<PsiNode<RsNode>>,
}

impl LocalSearchScope {
    pub fn new(element: PsiNode<RsNode>) -> LocalSearchScope {
        LocalSearchScope {
            scope: vec![element],
        }
    }
}

/// IntelliJ's `SearchScope`: where to search for usages of an element.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchScope {
    Local(LocalSearchScope),
    Global(GlobalSearchScope),
    /// The files of the directory `path`, and of its subdirectories if `with_subdirectories`,
    /// IntelliJ's `GlobalSearchScopes.directoryScope`.
    Directory {
        path: VfsPath,
        with_subdirectories: bool,
    },
    Union(Vec<SearchScope>),
}

/// Implementations of PSI interface methods shared by several elements.
pub struct RsPsiImplUtil;

impl RsPsiImplUtil {
    pub fn crate_relative_path(db: &RoverDb, element: &AnyRsNamedElement) -> Option<String> {
        let name = element.name(db)?;
        let qualifier = element.containing_mod(db)?.crate_relative_path(db)?;
        Some(format!("{qualifier}::{name}"))
    }

    pub fn mod_crate_relative_path(db: &RoverDb, mod_: &AnyRsMod) -> Option<String> {
        let mut super_mods = mod_.super_mods(db);
        super_mods.reverse();
        let segments = super_mods
            .iter()
            .skip(1)
            .map(|it| it.mod_name(db))
            .collect::<Option<Vec<_>>>()?;
        if segments.is_empty() {
            return Some(String::new());
        }
        Some(format!("::{}", segments.join("::")))
    }

    /// The use scope of a type, lifetime or const parameter, or `None` if the default scope
    /// should be used.
    pub fn get_parameter_use_scope(db: &RoverDb, element: &AnyRsElement) -> Option<SearchScope> {
        let owner = element.context_strict::<AnyRsGenericDeclaration>(db)?;
        Some(SearchScope::Local(
            RsPsiImplUtil::local_or_macro_search_scope(db, &owner),
        ))
    }

    /// The use scope of a visible (`RsVisible`) declaration, or `None` if the default scope
    /// should be used.
    pub fn get_declaration_use_scope(db: &RoverDb, element: &AnyRsElement) -> Option<SearchScope> {
        RsPsiImplUtil::get_declaration_use_scope_with_restricted_vis(
            db,
            element,
            RsVisibility::Public,
        )
    }

    fn get_declaration_use_scope_with_restricted_vis(
        db: &RoverDb,
        element: &AnyRsElement,
        restricted_vis: RsVisibility,
    ) -> Option<SearchScope> {
        match element {
            AnyRsElement::EnumVariant(variant) => {
                let parent_enum = AnyRsElement::from_psi_node(variant.parent_enum(db).upcast())?;
                return RsPsiImplUtil::get_declaration_use_scope_with_restricted_vis(
                    db,
                    &parent_enum,
                    restricted_vis,
                );
            }
            AnyRsElement::NamedFieldDecl(_) | AnyRsElement::TupleFieldDecl(_) => {
                let field = AnyRsFieldDecl::from_psi_node(element.psi())?;
                let owner = element.context_strict::<AnyRsFieldsOwner>(db)?;
                let owner = AnyRsElement::from_psi_node(owner.psi())?;
                return RsPsiImplUtil::get_declaration_use_scope_with_restricted_vis(
                    db,
                    &owner,
                    field.visibility(db),
                );
            }
            _ => {}
        }

        let owner = element.contexts(db).skip(1).find(|node| {
            AnyRsItemElement::can_cast(node.raw_kind()) || AnyRsMod::can_cast(node.raw_kind())
        })?;
        let owner = AnyRsElement::from_psi_node(owner)?;

        match &owner {
            // Trait members inherit visibility from the trait
            AnyRsElement::TraitItem(_) => RsPsiImplUtil::get_declaration_use_scope(db, &owner),

            AnyRsElement::ImplItem(impl_item) => {
                // Members of `impl Trait for ...` inherit visibility from the implemented trait
                if let Some(trait_ref) = impl_item.trait_ref(db) {
                    let trait_ =
                        AnyRsElement::from_psi_node(trait_ref.resolve_to_trait(db)?.upcast())?;
                    return RsPsiImplUtil::get_declaration_use_scope(db, &trait_);
                }

                // Inherent impl members
                RsPsiImplUtil::get_top_level_declaration_use_scope(
                    db,
                    element,
                    &owner.containing_mod(db)?,
                    restricted_vis,
                )
            }

            AnyRsElement::File(_) | AnyRsElement::ModItem(_) => {
                let owner = AnyRsMod::from_psi_node(owner.psi())?;
                RsPsiImplUtil::get_top_level_declaration_use_scope(
                    db,
                    element,
                    &owner,
                    restricted_vis,
                )
            }
            AnyRsElement::ForeignModItem(_) => RsPsiImplUtil::get_top_level_declaration_use_scope(
                db,
                element,
                &owner.containing_mod(db)?,
                restricted_vis,
            ),

            // In this case `owner` is function or code block, i.e. it's local scope
            _ => Some(SearchScope::Local(
                RsPsiImplUtil::local_or_macro_search_scope(db, &owner),
            )),
        }
    }

    fn get_top_level_declaration_use_scope(
        db: &RoverDb,
        element: &AnyRsElement,
        containing_mod: &AnyRsMod,
        restricted_vis: RsVisibility,
    ) -> Option<SearchScope> {
        let visibility = restricted_vis.intersect(db, &visibility_of(db, element)?);
        let restricted_mod = match visibility {
            RsVisibility::Public => {
                let crate_ = containing_mod.containing_crate(db);
                if crate_.is_fake() || matches!(crate_.kind(), TargetKind::Lib(_)) {
                    return None;
                }
                AnyRsMod::from(crate_.root_mod(db)?)
            }
            RsVisibility::Private => containing_mod.clone(),
            RsVisibility::Restricted(in_mod) => in_mod,
        };

        let restricted_mod_scope = SearchScope::Local(RsPsiImplUtil::local_or_macro_search_scope(
            db,
            &restricted_mod,
        ));
        if !has_child_files(db, &restricted_mod) {
            return Some(restricted_mod_scope);
        }

        let contained_directory = restricted_mod.get_directory_contained_all_child_files(db)?;
        let contained_directory_scope = SearchScope::Directory {
            path: db.file_path(contained_directory)?,
            with_subdirectories: true,
        };
        Some(SearchScope::Union(vec![
            contained_directory_scope,
            restricted_mod_scope,
        ]))
    }

    /// If `scope` is inside a macro expansion, we can't use it as a local search scope because
    /// elements inside the scope can be referenced from the macro call body via
    /// `RsMacroBodyReferenceDelegateImpl`. We use the macro call as a search scope in this case.
    pub fn local_or_macro_search_scope(db: &RoverDb, scope: &impl PsiElement) -> LocalSearchScope {
        match scope.find_macro_call_expanded_from(db) {
            Some(call) => LocalSearchScope::new(call.psi()),
            None => LocalSearchScope::new(scope.psi()),
        }
    }
}

/// The visibility of an element implementing `RsVisible`.
fn visibility_of(db: &RoverDb, element: &AnyRsElement) -> Option<RsVisibility> {
    let psi = element.psi();
    if let Some(item) = AnyRsItemElement::from_psi_node(psi.clone()) {
        return Some(item.visibility(db));
    }
    if let Some(field) = AnyRsFieldDecl::from_psi_node(psi.clone()) {
        return Some(field.visibility(db));
    }
    AnyRsMod::from_psi_node(psi).map(|mod_| mod_.visibility(db))
}

// TODO support local modules, e.g. `fn foo() { #[path = "baz.rs"] mod bar; }`
fn has_child_files(db: &RoverDb, mod_: &AnyRsMod) -> bool {
    mod_.expanded_items_except_impls_and_uses(db)
        .iter()
        .any(|it| match it {
            AnyRsItemElement::ModDeclItem(_) => true,
            AnyRsItemElement::ModItem(mod_item) => {
                has_child_files(db, &AnyRsMod::ModItem(mod_item.clone()))
                    || it.is_expanded_from_include_macro(db)
            }
            _ => it.is_expanded_from_include_macro(db),
        })
}
