mod borrowck;
mod convert_to_ty_using_from_str_fix_test;
mod convert_to_ty_using_trait_method_fix_test;
mod rs_detached_file_inspection_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    borrowck::register(runner);
    convert_to_ty_using_from_str_fix_test::register(runner);
    convert_to_ty_using_trait_method_fix_test::register(runner);
    rs_detached_file_inspection_test::register(runner);
}
