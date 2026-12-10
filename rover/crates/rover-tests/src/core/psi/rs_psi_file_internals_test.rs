//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/psi/RsPsiFileInternalsTest.kt

use rover_core::psi::rs_file::RsFile;
use rover_core::psi::rs_psi_file_internals::RsPsiFileInternals;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};

const CLASS: &str = "RsPsiFileInternalsTest";

pub fn register(runner: &mut CorpusRunner) {
    runner.register(CLASS, "assertNotNull", assert_not_null_driver);
}

/// `assertNotNull(RsPsiFileInternals.setStubTreeMethod)`: the stub tree of a file can be set.
fn assert_not_null_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    match ctx.call.positional().as_slice() {
        [arg] if arg.symbol_name() == Some("setStubTreeMethod") => {}
        args => {
            return Err(Unsupported::new(format!("`assertNotNull` of {args:?}")));
        }
    }
    ctx.base().run(|fixture| {
        let file_id = fixture.configure_by_text("fn main() {}");
        let db = fixture.db();
        let file = RsFile::from_file_id(db, file_id).expect("`main.rs` is a Rust file");
        let stub = db.file_stub(file_id).expect("`main.rs` has a stub tree");
        assert!(
            RsPsiFileInternals::set_stub_tree(db, &file, stub),
            "`RsPsiFileInternals.setStubTree` is not available"
        );
    });
    Ok(())
}
