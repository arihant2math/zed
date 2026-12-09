//! Hand ports of the IDE tests that are not fully literal.

mod actions;
mod annotator;
mod commenter;
mod completion;
mod descriptions;
mod docs;
mod formatter;
mod hints;
mod inspections;
mod intentions;
mod line_markers;
mod navigation;
mod new_project;
mod refactoring;
mod runconfig;
mod search;
mod structure;
mod surround_with;
mod template;
mod typing;
mod word_selection;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    actions::register(runner);
    annotator::register(runner);
    commenter::register(runner);
    completion::register(runner);
    descriptions::register(runner);
    docs::register(runner);
    formatter::register(runner);
    hints::register(runner);
    inspections::register(runner);
    intentions::register(runner);
    line_markers::register(runner);
    navigation::register(runner);
    new_project::register(runner);
    refactoring::register(runner);
    runconfig::register(runner);
    search::register(runner);
    structure::register(runner);
    surround_with::register(runner);
    template::register(runner);
    typing::register(runner);
    word_selection::register(runner);
}
