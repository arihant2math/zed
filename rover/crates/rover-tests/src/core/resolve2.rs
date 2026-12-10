mod rs_def_map_macro_index_consistency_test;
mod rs_def_map_update_change_single_file_test;
mod rs_def_map_update_create_new_file_test;
mod rs_multiple_def_maps_update_test;
mod test_all_stdlib_files_are_indexed;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    rs_def_map_macro_index_consistency_test::register(runner);
    rs_def_map_update_change_single_file_test::register(runner);
    rs_def_map_update_create_new_file_test::register(runner);
    rs_multiple_def_maps_update_test::register(runner);
    test_all_stdlib_files_are_indexed::register(runner);
}
