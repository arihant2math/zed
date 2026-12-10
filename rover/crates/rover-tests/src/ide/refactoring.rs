mod convert_to_named_fields_refactoring_test;
mod convert_to_tuple_refactoring_test;
mod implement_members_handler_test;
mod rename_test;
mod rs_change_signature_suggested_refactoring_test;
mod rs_change_signature_test;
mod rs_downgrade_module_to_file_test;
mod rs_extract_enum_variant_test;
mod rs_extract_struct_fields_test;
mod rs_extract_trait_test;
mod rs_import_optimizer_test;
mod rs_introduce_constant_test;
mod rs_introduce_parameter_test;
mod rs_introduce_variable_handler_test;
mod rs_move_file_test;
mod rs_name_suggestions_kt_test;
mod rs_promote_module_to_directory_action_test;

use rover_base::vfs::VfsPath;
use rover_db::RoverDb;
use rover_ide::framework::action::ActionContext;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};
use rover_test_harness::kotlin_dsl::file_tree_from_kotlin;

/// An action on the files and directories of the project view.
pub struct FileAction {
    pub is_enabled: fn(&RoverDb, &[VfsPath]) -> bool,
    pub invoke: fn(&mut ActionContext<'_>, &[VfsPath]),
}

/// `checkAvailable(target, before, after)` and `checkNotAvailable(target, before)`: creates
/// `before`, launches the action on `target` (`launchAnAction` with `shouldBeEnabled`) and
/// compares the project with `after`.
pub fn check_file_action(ctx: &DriverContext<'_>, action: &FileAction) -> Result<(), Unsupported> {
    let call = ctx.call;
    let target = call.string(0)?;
    let before = file_tree_from_kotlin(call.code(1)?)?;
    let after = match call.callee.as_str() {
        "checkAvailable" => Some(file_tree_from_kotlin(call.code(2)?)?),
        _ => None,
    };
    ctx.base().run(|fixture| {
        fixture.create_file_tree(&before);
        let elements = [fixture.path(target)];
        let db = fixture.db();
        let enabled = (action.is_enabled)(db, &elements);
        assert_eq!(enabled, after.is_some(), "the action enabled state");
        if let Some(after) = &after {
            let mut action_ctx = ActionContext::new(db);
            (action.invoke)(&mut action_ctx, &elements);
            action_ctx.commit().expect("the action applies");
            after.assert_equals(db, fixture.project_dir());
        }
    });
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    convert_to_named_fields_refactoring_test::register(runner);
    convert_to_tuple_refactoring_test::register(runner);
    implement_members_handler_test::register(runner);
    rename_test::register(runner);
    rs_move_file_test::register(runner);
    rs_name_suggestions_kt_test::register(runner);
    rs_change_signature_suggested_refactoring_test::register(runner);
    rs_change_signature_test::register(runner);
    rs_downgrade_module_to_file_test::register(runner);
    rs_extract_enum_variant_test::register(runner);
    rs_extract_struct_fields_test::register(runner);
    rs_extract_trait_test::register(runner);
    rs_import_optimizer_test::register(runner);
    rs_introduce_constant_test::register(runner);
    rs_introduce_parameter_test::register(runner);
    rs_introduce_variable_handler_test::register(runner);
    rs_promote_module_to_directory_action_test::register(runner);
}
