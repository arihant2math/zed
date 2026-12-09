//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/extractTrait/RsExtractTraitHandler.kt

use rover_base::openapiext::is_unit_test_mode;
use rover_base::text::TextRange;
use rover_base::user_data::Key;
use rover_core::psi::element::{AnyRsItemElement, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{AnyRsTraitOrImpl, RsTraitOrImpl};
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_syntax::names_validator::is_valid_rust_variable_identifier;
use rover_syntax::red::SyntaxToken;

use crate::framework::action::find_element_at;
use crate::framework::editor::Editor;
use crate::framework::refactoring::{
    ExtractTraitData, ExtractTraitInput, MoveUi, RefactoringContext, RefactoringHandler,
    RsMemberInfo,
};
use crate::refactoring::extract_trait::rs_extract_trait_processor::RsExtractTraitProcessor;
use crate::refactoring::rs_member_selection_panel::RsMemberSelectionTable;

pub struct RsExtractTraitHandler;

impl RefactoringHandler for RsExtractTraitHandler {
    fn is_available_on_element_in_editor_and_file(
        &self,
        _db: &RoverDb,
        _element: &SyntaxToken,
        _editor: &Editor,
        _file: &RsFileBase,
    ) -> bool {
        true
    }

    fn invoke(&self, ctx: &mut RefactoringContext<'_>) {
        let db = ctx.db;
        let offset = ctx.editor.caret_offset();
        let root = ctx.file.psi().syntax(db);
        let Some(element) = find_element_at(&root, offset) else {
            return;
        };
        let Some(trait_or_impl) = element.parent().and_then(|parent| {
            PsiNode::new(RsNode::from(parent)).ancestor_or_self::<AnyRsTraitOrImpl>(db)
        }) else {
            return;
        };
        match &trait_or_impl {
            AnyRsTraitOrImpl::ImplItem(impl_) if impl_.trait_ref(db).is_some() => return,
            // TODO
            AnyRsTraitOrImpl::TraitItem(trait_) if trait_.type_parameter_list(db).is_some() => {
                return;
            }
            _ => {}
        }

        let Some(members) = RsTraitOrImpl::members(&trait_or_impl, db) else {
            return;
        };
        let members = members.children_of_type::<AnyRsItemElement>(db);
        if members.is_empty() {
            return;
        }
        let member_infos = members
            .into_iter()
            .map(|member| RsMemberInfo::from_member(db, member, false))
            .collect();

        if is_unit_test_mode() {
            self.invoke_in_unit_test_mode(ctx, trait_or_impl);
        } else {
            let mut dialog = RsExtractTraitDialog::new(trait_or_impl, member_infos);
            dialog.show(ctx);
        }
    }
}

impl RsExtractTraitHandler {
    fn invoke_in_unit_test_mode(
        &self,
        ctx: &mut RefactoringContext<'_>,
        trait_or_impl: AnyRsTraitOrImpl,
    ) {
        let db = ctx.db;
        let members = RsTraitOrImpl::members(&trait_or_impl, db)
            .map(|members| members.children_of_type::<AnyRsItemElement>(db))
            .unwrap_or_default();
        let root = trait_or_impl.syntax(db).root();
        let marked = if root
            .tree_root()
            .user_data()
            .get(&RS_EXTRACT_TRAIT_MEMBER_IS_SELECTED)
            .is_some()
        {
            let caret = ctx.editor.caret_offset();
            let marked_range = ctx
                .editor
                .selection_range()
                .unwrap_or_else(|| TextRange::empty(caret));
            let caret_item = find_element_at(&root, caret)
                .and_then(|token| token.parent())
                .and_then(|parent| {
                    PsiNode::new(RsNode::from(parent)).ancestor_or_self::<AnyRsItemElement>(db)
                });
            members
                .into_iter()
                .filter(|member| {
                    caret_item.as_ref() == Some(member)
                        || member
                            .syntax(db)
                            .text_range()
                            .intersect(marked_range)
                            .is_some_and(|range| !range.is_empty())
                })
                .collect()
        } else {
            Vec::new()
        };
        let processor = RsExtractTraitProcessor::new(trait_or_impl, "Trait".to_owned(), marked);
        processor.run(ctx);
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
        debug_assert!(!is_unit_test_mode());
        let members = RsMemberSelectionTable::new(self.member_infos.clone()).rows(ctx.db);
        let data = ExtractTraitData {
            suggested_name: String::new(),
            members,
        };
        let Some(input) = ctx.ui.extract_trait(data) else {
            return;
        };
        self.apply_input(&input);
        if self.are_buttons_valid(&input.name) {
            self.do_action(ctx, &input.name);
        }
    }

    /// Checks exactly the members of `input`, which refer to `member_infos` by index.
    pub fn apply_input(&mut self, input: &ExtractTraitInput) {
        for (id, info) in self.member_infos.iter_mut().enumerate() {
            info.is_checked = input.selected.contains(&(id as u32));
        }
    }

    pub fn are_buttons_valid(&self, trait_name: &str) -> bool {
        is_valid_rust_variable_identifier(trait_name)
            && self.member_infos.iter().any(|it| it.is_checked)
    }

    pub fn do_action(&self, ctx: &mut RefactoringContext<'_>, trait_name: &str) {
        let members = self
            .member_infos
            .iter()
            .filter(|it| it.is_checked)
            .map(|it| it.member.clone())
            .collect();
        let processor = RsExtractTraitProcessor::new(
            self.trait_or_impl.clone(),
            trait_name.to_owned(),
            members,
        );
        processor.run(ctx);
    }
}

/// Marks the members of a trait or an impl that the refactoring moves in unit tests.
pub static RS_EXTRACT_TRAIT_MEMBER_IS_SELECTED: Key<bool> =
    Key::new("RS_EXTRACT_TRAIT_MEMBER_IS_SELECTED");
