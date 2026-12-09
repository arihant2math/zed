//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/extractTrait/RsExtractTraitHandler.kt

use rover_base::user_data::Key;
use rover_core::psi::ext::AnyRsTraitOrImpl;
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxToken;

use crate::framework::editor::Editor;
use crate::framework::refactoring::{
    ExtractTraitInput, RefactoringContext, RefactoringHandler, RsMemberInfo,
};

pub struct RsExtractTraitHandler;

impl RefactoringHandler for RsExtractTraitHandler {
    fn is_available_on_element_in_editor_and_file(
        &self,
        db: &RoverDb,
        element: &SyntaxToken,
        editor: &Editor,
        file: &RsFileBase,
    ) -> bool {
        todo!()
    }

    fn invoke(&self, ctx: &mut RefactoringContext<'_>) {
        todo!()
    }
}

impl RsExtractTraitHandler {
    fn invoke_in_unit_test_mode(
        &self,
        ctx: &mut RefactoringContext<'_>,
        trait_or_impl: AnyRsTraitOrImpl,
    ) {
        todo!()
    }
}

/// The "Extract trait" dialog: the trait name and the members to move, answered by the user
/// through [`MoveUi::extract_trait`].
///
/// [`MoveUi::extract_trait`]: crate::framework::refactoring::MoveUi::extract_trait
pub struct RsExtractTraitDialog {
    trait_or_impl: AnyRsTraitOrImpl,
    member_infos: Vec<RsMemberInfo>,
}

impl RsExtractTraitDialog {
    pub fn new(
        trait_or_impl: AnyRsTraitOrImpl,
        member_infos: Vec<RsMemberInfo>,
    ) -> RsExtractTraitDialog {
        RsExtractTraitDialog {
            trait_or_impl,
            member_infos,
        }
    }

    pub fn trait_or_impl(&self) -> &AnyRsTraitOrImpl {
        &self.trait_or_impl
    }

    pub fn member_infos(&self) -> &[RsMemberInfo] {
        &self.member_infos
    }

    /// Shows the dialog and runs the refactoring with the answer of the user.
    pub fn show(&mut self, ctx: &mut RefactoringContext<'_>) {
        todo!()
    }

    /// Checks exactly the members of `input`, which refer to `member_infos` by index.
    pub fn apply_input(&mut self, input: &ExtractTraitInput) {
        for (id, info) in self.member_infos.iter_mut().enumerate() {
            info.is_checked = input.selected.contains(&(id as u32));
        }
    }

    pub fn are_buttons_valid(&self, trait_name: &str) -> bool {
        todo!()
    }

    pub fn do_action(&self, ctx: &mut RefactoringContext<'_>, trait_name: &str) {
        todo!()
    }
}

/// Marks the members of a trait or an impl that the refactoring moves in unit tests.
pub static RS_EXTRACT_TRAIT_MEMBER_IS_SELECTED: Key<bool> =
    Key::new("RS_EXTRACT_TRAIT_MEMBER_IS_SELECTED");
