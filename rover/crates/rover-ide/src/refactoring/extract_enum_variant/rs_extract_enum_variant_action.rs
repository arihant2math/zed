//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/extractEnumVariant/RsExtractEnumVariantAction.kt

use rover_core::psi::element::PsiNode;
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsEnumVariant;
use rover_syntax::red::SyntaxToken;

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
        todo!()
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
