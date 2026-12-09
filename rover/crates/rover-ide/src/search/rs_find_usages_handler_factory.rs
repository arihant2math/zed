//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/search/RsFindUsagesHandlerFactory.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{AnyRsElement, AnyRsNamedElement, FromPsiNode, PsiElement};
use rover_core::psi::ext::{
    AnyRsAbstractable, RsAbstractableExt, RsAbstractableOwner, RsAbstractableRsTraitOrImplExt,
    RsTraitItemExt,
};
use rover_db::RoverDb;

use crate::search::RsFindUsagesHandler;

/// The dialogs find usages shows.
pub trait FindUsagesUi {
    /// Asks a yes/no question, returns whether the user answered yes.
    fn show_yes_no_dialog(&mut self, title: &str, message: &str) -> bool;
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RsFindUsagesHandlerFactory;

impl RsFindUsagesHandlerFactory {
    pub fn can_find_usages(&self, element: &AnyRsElement) -> bool {
        AnyRsNamedElement::from_psi_node(element.psi()).is_some()
    }

    pub fn create_find_usages_handler(
        &self,
        db: &RoverDb,
        element: &AnyRsElement,
        for_highlight_usages: bool,
        ui: &mut dyn FindUsagesUi,
    ) -> RsFindUsagesHandler {
        let secondary_elements = if for_highlight_usages {
            Vec::new()
        } else {
            find_secondary_elements(db, element, ui)
        };
        RsFindUsagesHandler::new(element.clone(), secondary_elements)
    }
}

fn find_secondary_elements(
    db: &RoverDb,
    element: &AnyRsElement,
    ui: &mut dyn FindUsagesUi,
) -> Vec<AnyRsElement> {
    let Some(element) = AnyRsAbstractable::from_psi_node(element.psi()) else {
        return Vec::new();
    };

    if matches!(element.owner(db), RsAbstractableOwner::Trait(_)) {
        return into_elements(find_impl_declarations(db, &element));
    }

    let Some(super_item) = element.super_item(db) else {
        return Vec::new();
    };
    if !ask_whether_should_search_for_usages_of_super_item(ui) {
        return Vec::new();
    }
    let mut declarations = find_impl_declarations(db, &super_item);
    if let Some(position) = declarations.iter().position(|it| *it == element) {
        declarations.remove(position);
    }
    declarations.push(super_item);
    into_elements(declarations)
}

fn find_impl_declarations(db: &RoverDb, declaration: &AnyRsAbstractable) -> Vec<AnyRsAbstractable> {
    let RsAbstractableOwner::Trait(trait_) = declaration.owner(db) else {
        return Vec::new();
    };
    trait_
        .search_for_implementations(db)
        .iter()
        .filter_map(|impl_| impl_.find_corresponding_element(db, declaration))
        .collect()
}

fn into_elements(declarations: Vec<AnyRsAbstractable>) -> Vec<AnyRsElement> {
    declarations.into_iter().map(AnyRsElement::from).collect()
}

fn ask_whether_should_search_for_usages_of_super_item(ui: &mut dyn FindUsagesUi) -> bool {
    ui.show_yes_no_dialog(
        &RsBundle::message("dialog.title.find.usages", &[]),
        &RsBundle::message(
            "dialog.message.do.you.want.to.find.usages.base.declaration",
            &[],
        ),
    )
}
