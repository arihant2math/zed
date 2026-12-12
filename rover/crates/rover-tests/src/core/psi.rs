mod proc_macro_attribute_test;
mod rs_attribute_test;
mod rs_code_fragment_factory_test;
mod rs_code_status_test;
mod rs_is_under_cfg_test_test;
mod rs_literal_offsets_test;
mod rs_numeric_literal_value_test;
mod rs_psi_file_internals_test;
mod rs_rust_structure_modification_tracker_test;
mod rs_rust_structure_modification_tracker_toolchain_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    proc_macro_attribute_test::register(runner);
    rs_attribute_test::register(runner);
    rs_code_status_test::register(runner);
    rs_code_fragment_factory_test::register(runner);
    rs_is_under_cfg_test_test::register(runner);
    rs_literal_offsets_test::register(runner);
    rs_numeric_literal_value_test::register(runner);
    rs_psi_file_internals_test::register(runner);
    rs_rust_structure_modification_tracker_test::register(runner);
    rs_rust_structure_modification_tracker_toolchain_test::register(runner);
}
