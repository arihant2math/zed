//! Regression tests for `RsUnusedImportInspection` on real-world code.

use rover_base::openapiext::set_unit_test_mode;
use rover_test_harness::harness::{HighlightFlags, RsInspectionsTestBase};

use std::sync::Arc;

use crate::engine::RoverEngine;

#[test]
fn underscore_imports_of_extern_crates_are_used() {
    set_unit_test_mode(true);
    RsInspectionsTestBase::with_inspection("RsUnusedImportInspection")
        .hooks(Arc::new(RoverEngine::new()))
        .check_by_file_tree(
            r#"
        //- lib.rs
            pub fn f() {}
        //- main.rs
            /*caret*/
            use test_package as _;
            use ::test_package as _;
            <warning descr="Unused import: `test_package::f as _`">use test_package::f as _;</warning>
            fn main() {}
        "#,
            HighlightFlags::default(),
            false,
        );
}
