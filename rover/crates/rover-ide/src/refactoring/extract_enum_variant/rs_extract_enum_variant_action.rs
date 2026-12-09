//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/extractEnumVariant/RsExtractEnumVariantAction.kt

use rover_core::lang_core::compiler_feature::{CompilerFeature, FeatureAvailability};
use rover_core::psi::element::{PsiElement, PsiNode, RsElement};
use rover_core::psi::ext::RsFieldsOwnerExt;
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsEnumVariant;
use rover_syntax::red::SyntaxToken;

use crate::framework::action::find_element_at;
use crate::framework::editor::Editor;
use crate::framework::refactoring::{RefactoringContext, RefactoringHandler};
use crate::refactoring::extract_enum_variant::rs_extract_enum_variant_processor::RsExtractEnumVariantProcessor;

#[derive(Debug, Clone, Copy, Default)]
pub struct RsExtractEnumVariantAction;

impl RsExtractEnumVariantAction {
    fn find_applicable_context(
        db: &RoverDb,
        editor: &Editor,
        file: &RsFileBase,
    ) -> Option<PsiNode<RsEnumVariant>> {
        let root = file.syntax(db);
        let token = find_element_at(&root, editor.caret_offset())?;
        let variant = token
            .parent_ancestors()
            .find_map(RsEnumVariant::cast)
            .map(PsiNode::new)?;

        if variant.is_fieldless(db) {
            return None;
        }

        if variant.syntax_node(db).variant_discriminant().is_some() {
            let available = variant.containing_mod(db).is_some_and(|mod_| {
                CompilerFeature::arbitrary_enum_discriminant().availability(db, &mod_)
                    == FeatureAvailability::Available
            });
            if !available {
                return None;
            }
        }

        Some(variant)
    }
}

impl RefactoringHandler for RsExtractEnumVariantAction {
    fn is_available_on_element_in_editor_and_file(
        &self,
        db: &RoverDb,
        _element: &SyntaxToken,
        editor: &Editor,
        file: &RsFileBase,
    ) -> bool {
        RsExtractEnumVariantAction::find_applicable_context(db, editor, file).is_some()
    }

    fn invoke(&self, ctx: &mut RefactoringContext<'_>) {
        let Some(variant) =
            RsExtractEnumVariantAction::find_applicable_context(ctx.db, ctx.editor, &ctx.file)
        else {
            return;
        };
        RsExtractEnumVariantProcessor::new(variant).run(ctx);
    }
}
