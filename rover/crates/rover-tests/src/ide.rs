//! Hand ports of the IDE tests that are not fully literal.

mod actions;
mod annotator;
mod completion;
mod formatter;
mod inspections;
mod intentions;
mod line_markers;
mod navigation;
mod new_project;
mod refactoring;
mod runconfig;
mod structure;
mod template;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    actions::register(runner);
    annotator::register(runner);
    completion::register(runner);
    formatter::register(runner);
    inspections::register(runner);
    intentions::register(runner);
    line_markers::register(runner);
    navigation::register(runner);
    new_project::register(runner);
    refactoring::register(runner);
    runconfig::register(runner);
    structure::register(runner);
    template::register(runner);
}
