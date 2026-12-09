//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/move/common/RsMoveRetargetReferencesProcessor.kt

use indexmap::IndexSet;
use rover_core::psi::element::{AnyRsElement, AnyRsMod, PsiElement, PsiNode};
use rover_core::psi::rs_code_fragment_factory::RsCodeFragmentFactory;
use rover_core::psi::rs_file::RsFile;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_db::edit::{PsiTransaction, PsiTransactionError};
use rover_syntax::generated::nodes::{RsPatIdent, RsPath, RsUseItem};
use rover_syntax::syntax_editor::SyntaxEditor;
use rustc_hash::FxBuildHasher;

use super::RsMoveReferenceInfo;

/// Replaces the old paths of references with their new paths, adding imports where needed.
pub struct RsMoveRetargetReferencesProcessor<'db> {
    pub db: &'db RoverDb,
    source_mod: AnyRsMod,
    target_mod: AnyRsMod,
    psi_factory: RsPsiFactory,
    code_fragment_factory: RsCodeFragmentFactory<'db>,
    files_to_optimize_imports: IndexSet<RsFile, FxBuildHasher>,
}

impl<'db> RsMoveRetargetReferencesProcessor<'db> {
    pub fn new(
        db: &'db RoverDb,
        source_mod: AnyRsMod,
        target_mod: AnyRsMod,
    ) -> RsMoveRetargetReferencesProcessor<'db> {
        let files_to_optimize_imports = [&source_mod, &target_mod]
            .into_iter()
            .filter_map(|mod_| mod_.containing_file(db)?.as_file().cloned())
            .collect();
        RsMoveRetargetReferencesProcessor {
            db,
            source_mod,
            target_mod,
            psi_factory: RsPsiFactory::new(),
            code_fragment_factory: RsCodeFragmentFactory::new(db),
            files_to_optimize_imports,
        }
    }

    pub fn retarget_references(
        &mut self,
        references_all: &[RsMoveReferenceInfo],
        transaction: &mut PsiTransaction,
    ) -> Result<(), PsiTransactionError> {
        todo!()
    }

    fn retarget_reference_directly(
        &mut self,
        editor: &mut SyntaxEditor,
        reference: &RsMoveReferenceInfo,
    ) {
        todo!()
    }

    /// Keeps the style of the old path: `foo` stays `foo` and gets an import of `foo`,
    /// `mod1::foo` becomes `mod2::foo` and gets an import of `mod2`, and so on.
    fn try_retarget_reference_keep_existing_style(
        &mut self,
        editor: &mut SyntaxEditor,
        reference: &RsMoveReferenceInfo,
    ) -> bool {
        todo!()
    }

    fn do_retarget_reference_keep_existing_style(
        &mut self,
        editor: &mut SyntaxEditor,
        reference: &RsMoveReferenceInfo,
        path_new_segments: &[&str],
        path_new_short_number_segments: usize,
    ) -> bool {
        todo!()
    }

    /// Structs, enums and other items are imported themselves, functions through their
    /// containing module (the idiomatic `use` paths).
    fn adjust_path_new_number_segments(
        &self,
        reference: &RsMoveReferenceInfo,
        number_segments: usize,
    ) -> usize {
        todo!()
    }

    fn replace_path_old(
        &mut self,
        editor: &mut SyntaxEditor,
        reference: &RsMoveReferenceInfo,
        path_new: &PsiNode<RsPath>,
    ) {
        todo!()
    }

    fn replace_path_old_in_pat_ident(
        &self,
        editor: &mut SyntaxEditor,
        path_old_original: &PsiNode<RsPatIdent>,
        path_new: &PsiNode<RsPath>,
    ) {
        todo!()
    }

    /// Replaces the `mod1::func` part of `mod1::func::<T>` with `path_new_text`, keeping the
    /// elements of the type arguments, which can contain paths that are replaced later.
    fn replace_path_old_with_type_arguments(
        &self,
        editor: &mut SyntaxEditor,
        path_old_original: &PsiNode<RsPath>,
        path_new_text: &str,
    ) -> bool {
        todo!()
    }

    /// Moving `foo1` and `foo2` from `mod1` to `mod2` replaces `use mod1::{foo1, foo2};` with
    /// `use mod2::{foo1, foo2};`. Complex use groups (`use mod1::{foo1, foo2::{inner1, inner2}};`)
    /// currently get two imports.
    fn try_replace_path_old_in_use_group(
        &mut self,
        editor: &mut SyntaxEditor,
        path_old: &PsiNode<RsPath>,
        path_new: &PsiNode<RsPath>,
    ) -> bool {
        todo!()
    }

    fn insert_use_item_and_copy_attributes(
        &mut self,
        editor: &mut SyntaxEditor,
        use_speck_text: &str,
        existing_use_item: &PsiNode<RsUseItem>,
    ) {
        todo!()
    }

    fn add_import(
        &mut self,
        editor: &mut SyntaxEditor,
        context: &AnyRsElement,
        use_path: &str,
        alias: Option<&str>,
    ) {
        todo!()
    }

    pub fn optimize_imports(
        &self,
        transaction: &mut PsiTransaction,
    ) -> Result<(), PsiTransactionError> {
        todo!()
    }
}
