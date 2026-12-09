//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/move/RsMoveTopLevelItemsHandler.kt

use indexmap::{IndexMap, IndexSet};
use rover_base::constants::RsLanguage;
use rover_base::openapiext::is_unit_test_mode;
use rover_base::text::{TextRange, TextSize};
use rover_base::user_data::Key;
use rover_base::vfs::VfsPath;
use rover_core::psi::element::{
    AnyRsItemElement, AnyRsMod, FromPsiNode, PsiElement, PsiNode, RsNode,
};
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsImplItem, RsModDeclItem};
use rover_syntax::red::SyntaxToken;

use crate::framework::editor::Editor;
use crate::framework::refactoring::{RefactoringContext, RefactoringHandler};

/// The module the items are moved to in unit tests; set on the file the items are moved from.
pub const MOVE_TARGET_MOD_KEY: Key<AnyRsMod> = Key::new("RS_MOVE_TARGET_MOD_KEY");

/// The path of the file the items are moved to in unit tests, the file is created if it does not
/// exist; set on the file the items are moved from.
pub const MOVE_TARGET_FILE_PATH_KEY: Key<VfsPath> = Key::new("RS_MOVE_TARGET_FILE_PATH_KEY");

#[derive(Debug, Clone, Copy, Default)]
pub struct RsMoveTopLevelItemsHandler;

impl RsMoveTopLevelItemsHandler {
    pub fn supports_language(&self, language: &str) -> bool {
        language == RsLanguage::ID
    }

    pub fn can_move(&self, db: &RoverDb, elements: &[PsiNode<RsNode>]) -> bool {
        todo!()
    }

    /// Invoked in non-editor context (e.g. file structure view).
    pub fn do_move_elements(&self, ctx: &mut RefactoringContext<'_>, elements: &[PsiNode<RsNode>]) {
        self.do_move(ctx, elements, false);
    }

    /// Invoked in editor context.
    pub fn try_to_move(&self, ctx: &mut RefactoringContext<'_>, element: &PsiNode<RsNode>) -> bool {
        let has_selection = ctx.editor.has_selection();
        if has_selection || element.kind() != SyntaxKind::FILE {
            return self.do_move(ctx, std::slice::from_ref(element), true);
        }
        false
    }

    fn do_move(
        &self,
        ctx: &mut RefactoringContext<'_>,
        elements: &[PsiNode<RsNode>],
        in_editor: bool,
    ) -> bool {
        todo!()
    }

    fn do_move_in_unit_test_mode(
        &self,
        ctx: &mut RefactoringContext<'_>,
        items_to_move: &IndexSet<AnyRsItemElement>,
        source_mod: &AnyRsMod,
    ) {
        todo!()
    }

    fn collect_initial_items(
        &self,
        db: &RoverDb,
        editor: &Editor,
        file: &RsFileBase,
    ) -> Option<(IndexSet<AnyRsItemElement>, AnyRsMod)> {
        todo!()
    }

    fn collect_items_inside_selection(
        &self,
        db: &RoverDb,
        file: &RsFileBase,
        selection: TextRange,
    ) -> Option<(IndexSet<AnyRsItemElement>, AnyRsMod)> {
        todo!()
    }

    fn collected_items_under_caret(
        &self,
        db: &RoverDb,
        file: &RsFileBase,
        caret_offset: TextSize,
    ) -> Option<(IndexSet<AnyRsItemElement>, AnyRsMod)> {
        todo!()
    }

    pub fn can_move_element(db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
        let Some(item) = AnyRsItemElement::from_psi_node(element.clone()) else {
            return false;
        };
        match item {
            AnyRsItemElement::ModItem(mod_item) => mod_item
                .descendant_of_type_strict::<PsiNode<RsModDeclItem>>(db)
                .is_none(),
            AnyRsItemElement::ModDeclItem(_)
            | AnyRsItemElement::UseItem(_)
            | AnyRsItemElement::ExternCrateItem(_)
            | AnyRsItemElement::ForeignModItem(_) => false,
            _ => true,
        }
    }
}

impl RefactoringHandler for RsMoveTopLevelItemsHandler {
    fn is_available_on_element_in_editor_and_file(
        &self,
        db: &RoverDb,
        _element: &SyntaxToken,
        editor: &Editor,
        file: &RsFileBase,
    ) -> bool {
        self.collect_initial_items(db, editor, file).is_some()
    }

    fn invoke(&self, ctx: &mut RefactoringContext<'_>) {
        let element = ctx.file.psi();
        self.try_to_move(ctx, &element);
    }
}

/// Mostly needed for case when `elements` contains only one `RsMod`.
fn find_common_ancestor_strict_of_type<T: FromPsiNode>(
    db: &RoverDb,
    elements: &[PsiNode<RsNode>],
) -> Option<T> {
    todo!()
}

fn collect_related_impl_items(
    db: &RoverDb,
    containing_mod: &AnyRsMod,
    items: &IndexSet<AnyRsItemElement>,
) -> Vec<PsiNode<RsImplItem>> {
    if is_unit_test_mode() {
        return Vec::new();
    }
    // For struct `Foo` we should collect:
    // * impl Foo { ... }
    // * impl ... for Foo { ... }
    // * Maybe also `impl From<Foo> for Bar { ... }`?
    //   if `Bar` belongs to same crate (but to different module from `Foo`)
    //
    // For trait `Foo` we should collect:
    // * impl Foo for ... { ... }
    group_impls_by_struct_or_trait(db, containing_mod, items)
        .into_values()
        .flatten()
        .collect()
}

pub fn group_impls_by_struct_or_trait(
    db: &RoverDb,
    containing_mod: &AnyRsMod,
    items: &IndexSet<AnyRsItemElement>,
) -> IndexMap<AnyRsItemElement, Vec<PsiNode<RsImplItem>>> {
    todo!()
}
