//! Rename: `myFixture.renameElement(myFixture.elementAtCaret, newName)`, a `RenameProcessor`
//! running the Rust rename processor without a dialog.

use rustc_hash::FxHashSet;

use rover_core::psi::rs_psi_impl_util::SearchScope;
use rover_db::GlobalSearchScope;
use rover_ide::framework::RefactoringContext;
use rover_ide::refactoring::{AllRenames, RenameTarget, RsRenameProcessor, UsageInfo};
use rover_test_harness::hooks::{HookError, HookResult};

use super::resolve::element_at_caret;

fn failed(message: impl std::fmt::Display) -> HookError {
    HookError::Failed(message.to_string())
}

/// Renames the element at the caret to the `new_name` option: prepares the renaming of the
/// substituted element and of the elements renamed along with it, finds their usages, refuses
/// to proceed on conflicts and renames the elements with their usages.
pub fn rename(ctx: &mut RefactoringContext<'_>, options: &serde_json::Value) -> HookResult<()> {
    let db = ctx.db;
    let new_name = options
        .get("new_name")
        .and_then(|it| it.as_str())
        .ok_or_else(|| failed("no `new_name` option"))?;
    let element = element_at_caret(db, ctx.editor).ok_or_else(|| {
        failed(format!(
            "element not found in file at caret position offset {}",
            u32::from(ctx.editor.caret_offset())
        ))
    })?;
    let processor = RsRenameProcessor;
    let primary = processor.substitute_element_to_rename(
        db,
        &RenameTarget::Element(element),
        Some(ctx.editor),
    );
    if !processor.can_process_element(&primary) {
        return Err(HookError::Unsupported(format!(
            "renaming {primary:?} is not supported"
        )));
    }

    let scope = SearchScope::Global(GlobalSearchScope::Project);
    let mut all_renames = AllRenames::default();
    all_renames.insert(primary.clone(), new_name.to_owned());
    processor.prepare_renaming_with_scope(db, &primary, new_name, &mut all_renames, &scope);
    processor.prepare_renaming(db, &primary, new_name, &mut all_renames);

    let mut seen = FxHashSet::default();
    let usages: Vec<Vec<UsageInfo>> = all_renames
        .keys()
        .map(|target| {
            processor
                .find_references(db, target, &scope, true)
                .into_iter()
                .map(|reference| UsageInfo::from_reference(db, reference))
                .filter(|usage| seen.insert((usage.element.clone(), usage.range_in_element)))
                .collect()
        })
        .collect();

    let mut conflicts = Vec::new();
    processor.find_existing_name_conflicts(db, &primary, new_name, &mut conflicts);
    if !ctx.check_conflicts(conflicts) {
        return Ok(());
    }

    for ((target, name), usages) in all_renames.iter().zip(&usages) {
        processor
            .rename_element(db, &mut ctx.transaction, target, name, usages)
            .map_err(|error| failed(format!("cannot rename {target:?}: {error}")))?;
    }
    Ok(())
}
