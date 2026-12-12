//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/template/EditorExt.kt

use rover_core::injected::InjectedFile;
use rover_core::psi::element::PsiElement;
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;

use super::rs_template_builder::RsTemplateBuilder;
use crate::framework::editor::{Editor, TemplateResult};

pub trait EditorExtExt {
    /// Runs an inline template over `elements_to_replace` inside `owner`. `on_finish` is called
    /// when the user finishes the template.
    fn build_and_run_template(
        &mut self,
        db: &RoverDb,
        owner: &impl PsiElement,
        elements_to_replace: impl IntoIterator<Item = impl PsiElement>,
        on_finish: Option<Box<dyn FnOnce() + Send>>,
    );

    /// `None` if `context` doesn't belong to a file.
    fn new_template_builder(
        &mut self,
        db: &RoverDb,
        context: &impl PsiElement,
    ) -> Option<RsTemplateBuilder<'_>>;

    fn can_run_template_for(&self, db: &RoverDb, element: &impl PsiElement) -> bool;
}

impl EditorExtExt for Editor {
    fn build_and_run_template(
        &mut self,
        db: &RoverDb,
        owner: &impl PsiElement,
        elements_to_replace: impl IntoIterator<Item = impl PsiElement>,
        on_finish: Option<Box<dyn FnOnce() + Send>>,
    ) {
        let Some(mut tpl) = self.new_template_builder(db, owner) else {
            return;
        };
        for element in elements_to_replace {
            tpl.replace_element(db, &element, None);
        }
        if let Some(on_finish) = on_finish {
            tpl.with_result_listener(move |result| {
                if result == TemplateResult::Finished {
                    on_finish();
                }
            });
        }
        tpl.run_inline(db);
    }

    fn new_template_builder(
        &mut self,
        db: &RoverDb,
        context: &impl PsiElement,
    ) -> Option<RsTemplateBuilder<'_>> {
        let contextual_psi_file = match self.macro_expansion_context() {
            Some(context) => context.original_file.clone(),
            None => top_level_file(db, context.containing_file(db)?),
        };
        Some(RsTemplateBuilder::new(contextual_psi_file, self))
    }

    fn can_run_template_for(&self, db: &RoverDb, element: &impl PsiElement) -> bool {
        let Some(file_id) = element
            .containing_file(db)
            .and_then(|file| file.as_file()?.file_id())
        else {
            return false;
        };
        match self.macro_expansion_context() {
            Some(context) => {
                file_id == self.file_id()
                    || Some(file_id)
                        == context
                            .original_file
                            .as_file()
                            .and_then(|file| file.file_id())
            }
            None => file_id == self.file_id(),
        }
    }
}

/// The physical file `file` is injected into, or `file` itself, IntelliJ's
/// `InjectedLanguageManager.getTopLevelFile`.
fn top_level_file(db: &RoverDb, file: RsFileBase) -> RsFileBase {
    file.as_file()
        .filter(|file| file.file_id().is_none())
        .and_then(|file| InjectedFile::of_root(&file.psi_node().syntax(db)))
        .and_then(|injected| RsFileBase::from_file_id(db, injected.host_file()?))
        .unwrap_or(file)
}
