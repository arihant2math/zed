//! Hand ports of the language core tests that are not fully literal.

mod completion;
mod doc;
mod ext;
mod lexer;
mod macros;
mod psi;
mod resolve;
mod resolve2;
mod stdext;
pub(crate) mod stubs;
mod type_;
mod utils;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    completion::register(runner);
    doc::register(runner);
    ext::register(runner);
    lexer::register(runner);
    macros::register(runner);
    psi::register(runner);
    resolve::register(runner);
    resolve2::register(runner);
    stdext::register(runner);
    stubs::register(runner);
    type_::register(runner);
    utils::register(runner);
}
