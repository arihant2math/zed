//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/move/common/RsMovePathHelper.kt

use std::cmp::Reverse;

use rover_core::import::RsImportHelper;
use rover_core::psi::element::{AnyRsElement, AnyRsMod, FromPsiNode, PsiElement, PsiNode};
use rover_core::psi::ext::{
    AnyRsQualifiedNamedElement, RsElementExt, RsMod, RsNamedElement, RsQualifiedNamedElementExt,
    RsReferenceElement, RsVisibility, RsVisibilityOwner, RsVisible,
    convert_path_to_relative_if_possible,
};
use rover_core::psi::rs_code_fragment_factory::RsCodeFragmentFactory;
use rover_core::resolve::Namespaces;
use rover_db::{GlobalSearchScope, RoverDb};
use rover_syntax::generated::nodes::{RsPath, RsUseItem};
use rover_syntax::parser::rust_parser_util::PathParsingMode;

use super::RsMoveUtil;

/// Finds the paths to use for an item moved to `mod_`, which have to be computed before the
/// move to check visibility conflicts.
///
/// The candidates are tried in order:
/// 1. the path to a public item of `mod_` (found with `RsImportHelper`), with its last
///    segment replaced by the name of the moved item;
/// 2. the path to `mod_` (found with `RsImportHelper`), with the name of the moved item
///    appended.
///
/// It doesn't work if items of `mod_` are reexported with a glob import and `mod_` has no
/// public items.
pub struct RsMovePathHelper<'db> {
    pub db: &'db RoverDb,
    mod_: AnyRsMod,
    code_fragment_factory: RsCodeFragmentFactory<'db>,
    existing_public_item: Option<AnyRsQualifiedNamedElement>,
}

impl<'db> RsMovePathHelper<'db> {
    pub fn new(db: &'db RoverDb, mod_: AnyRsMod) -> RsMovePathHelper<'db> {
        let existing_public_item = find_existing_public_item(db, &mod_);
        RsMovePathHelper {
            db,
            mod_,
            code_fragment_factory: RsCodeFragmentFactory::new(db),
            existing_public_item,
        }
    }

    /// The path to `element` from `context` once `element` is moved to the module of the
    /// helper.
    pub fn find_path_after_move(
        &self,
        context: &AnyRsElement,
        element: &AnyRsQualifiedNamedElement,
    ) -> Option<PsiNode<RsPath>> {
        let db = self.db;
        let element_name = match element {
            AnyRsQualifiedNamedElement::File(file) => RsMod::mod_name(file, db),
            _ => None,
        }
        .or_else(|| element.name(db))?;
        if context.containing_mod_or_self(db).as_ref() == Some(&self.mod_) {
            return self.create_path(&element_name, context);
        }

        self.find_path_after_move_using_other_item_in_mod(context, &element_name)
            .or_else(|| self.find_path_after_move_using_mod(context, &element_name))
    }

    fn find_path_after_move_using_other_item_in_mod(
        &self,
        context: &AnyRsElement,
        element_name: &str,
    ) -> Option<PsiNode<RsPath>> {
        let db = self.db;
        let secondary_element = self.existing_public_item.as_ref()?;
        let secondary_element_name = secondary_element.name(db)?;
        let secondary_path_text = self.find_path(context, secondary_element)?;
        let secondary_path = self.create_path(&secondary_path_text, context)?;
        let resolved = secondary_path.reference(db)?.resolve(db)?;
        if resolved.psi() != secondary_element.psi() {
            return None;
        }

        if !secondary_path_text.ends_with(&format!("::{secondary_element_name}")) {
            return None;
        }
        let prefix = secondary_path_text.strip_suffix(secondary_element_name.as_str())?;
        self.create_path(&format!("{prefix}{element_name}"), context)
    }

    fn find_path_after_move_using_mod(
        &self,
        context: &AnyRsElement,
        element_name: &str,
    ) -> Option<PsiNode<RsPath>> {
        let mod_element = AnyRsQualifiedNamedElement::from_psi_node(self.mod_.psi())?;
        let mod_path = self.find_path(context, &mod_element)?;
        self.create_path(&format!("{mod_path}::{element_name}"), context)
    }

    /// The crate relative path of `element`, or another path found with `RsImportHelper` if
    /// that one is inaccessible from `context` (e.g. because of reexports).
    fn find_path(
        &self,
        context: &AnyRsElement,
        element: &AnyRsQualifiedNamedElement,
    ) -> Option<String> {
        let db = self.db;
        if let Some(path_simple) = self.find_path_simple(context, element) {
            return Some(path_simple);
        }

        let path = RsImportHelper::find_path(db, context, element)?;
        let context_mod = context.containing_mod_or_self(db)?;
        Some(convert_path_to_relative_if_possible(
            db,
            &context_mod,
            &path,
        ))
    }

    /// The crate relative path of `element` if it is accessible from `context`.
    fn find_path_simple(
        &self,
        context: &AnyRsElement,
        element: &AnyRsQualifiedNamedElement,
    ) -> Option<String> {
        let db = self.db;
        let context_mod = context.containing_mod_or_self(db)?;
        let path_text = element.qualified_name_relative_to(db, &context_mod)?;
        let path = self.create_path(&path_text, context)?;
        RsMoveUtil::resolves_to_and_accessible(db, &path, element).then(|| path.text(db))
    }

    fn create_path(&self, text: &str, context: &AnyRsElement) -> Option<PsiNode<RsPath>> {
        self.code_fragment_factory.create_path(
            text,
            context,
            PathParsingMode::Type,
            Namespaces::TYPES_N_VALUES,
        )
    }
}

/// A named public item of `mod_` that is not reexported by a non-glob public import, since such
/// a reexport can't be used for the moved item. Longer names first, since searching references
/// to uncommon names is faster.
fn find_existing_public_item(db: &RoverDb, mod_: &AnyRsMod) -> Option<AnyRsQualifiedNamedElement> {
    let mut items: Vec<_> = mod_
        .children_of_type::<AnyRsQualifiedNamedElement>(db)
        .into_iter()
        .filter(|item| is_public_visibility_owner(db, item) && item.name(db).is_some())
        .collect();
    items.sort_by_key(|item| Reverse(item.name(db).map_or(0, |name| name.encode_utf16().count())));
    items.into_iter().find(|item| {
        item.search_references(db, Some(GlobalSearchScope::Project))
            .iter()
            .all(|usage| {
                !usage
                    .element()
                    .ancestor_strict::<PsiNode<RsUseItem>>(db)
                    .is_some_and(|use_item| RsVisibilityOwner::vis(&use_item, db).is_some())
            })
    })
}

fn is_public_visibility_owner(db: &RoverDb, element: &AnyRsQualifiedNamedElement) -> bool {
    use AnyRsQualifiedNamedElement as E;
    let visibility = match element {
        E::Function(it) => it.visibility(db),
        E::Constant(it) => it.visibility(db),
        E::ModItem(it) => it.visibility(db),
        E::ModDeclItem(it) => it.visibility(db),
        E::StructItem(it) => it.visibility(db),
        E::EnumItem(it) => it.visibility(db),
        E::EnumVariant(it) => it.visibility(db),
        E::NamedFieldDecl(it) => it.visibility(db),
        E::TraitItem(it) => it.visibility(db),
        E::TraitAlias(it) => it.visibility(db),
        E::TypeAlias(it) => it.visibility(db),
        E::Macro2(it) => it.visibility(db),
        E::File(_) | E::Macro(_) => return false,
    };
    visibility == RsVisibility::Public
}
