//! Control flow graph, MIR building and MIR dataflow test bases.

use crate::descriptors::ProjectDescriptor;
use crate::fixture::RsTestBase;
use crate::golden::{GoldenDir, dirs};
use crate::hooks::{MirDataflowAnalysis, expect_hook};
use crate::util::{assert_same_lines, trim_indent};

test_base!(
    /// `RsControlFlowGraphTest`: the control flow graph of the first function in the DOT
    /// language.
    RsControlFlowGraphTestBase {}
);

impl Default for RsControlFlowGraphTestBase {
    fn default() -> Self {
        RsControlFlowGraphTestBase::new()
    }
}

impl RsControlFlowGraphTestBase {
    pub fn new() -> RsControlFlowGraphTestBase {
        RsControlFlowGraphTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `testCFG(code, expected)`: a file without functions has nothing to check.
    #[track_caller]
    pub fn test_cfg(&self, code: &str, expected: &str) {
        self.base.run(|fixture| {
            fixture.inline_main(code);
            let hooks = fixture.hooks();
            let Some(dot) =
                expect_hook(hooks.control_flow_graph_dot(fixture.db(), fixture.file_id()))
            else {
                return;
            };
            let expected = trim_indent(expected);
            let actual = dot.trim_end();
            assert!(
                actual == expected,
                "expected:\n{expected}\nactual:\n{actual}"
            );
        });
    }
}

test_base!(
    /// `MirBuildTest`: the MIR of `main` compared with `.mir` golden files.
    MirBuildTestBase {}
);

impl Default for MirBuildTestBase {
    fn default() -> Self {
        MirBuildTestBase::new()
    }
}

impl MirBuildTestBase {
    pub fn new() -> MirBuildTestBase {
        MirBuildTestBase {
            base: RsTestBase::new().descriptor(ProjectDescriptor::WithStdlib),
        }
    }

    /// `doTest()` of the test `test_name`.
    #[track_caller]
    pub fn do_test(&self, test_name: &str) {
        let case = GoldenDir::new(dirs::MIR).case(test_name);
        let code = case.load("rs");
        self.base.run(|fixture| {
            fixture.inline_main(code.trim());
            let mir = expect_hook(fixture.hooks().mir_dump(
                fixture.db(),
                fixture.file_id(),
                "main",
            ));
            case.assert_matches("mir", &mir);
        });
    }

    /// `test(code, mir)`.
    #[track_caller]
    pub fn check(&self, code: &str, expected: &str) {
        self.base.run(|fixture| {
            fixture.inline_main(code);
            let mir = expect_hook(fixture.hooks().mir_dump(
                fixture.db(),
                fixture.file_id(),
                "main",
            ));
            assert_same_lines(expected, &mir);
        });
    }
}

test_base!(
    /// `MirDataflowTestBase`: the MIR of `main` annotated with the fixpoint of a dataflow
    /// analysis.
    MirDataflowTestBase {
        analysis: MirDataflowAnalysis,
    }
);

impl MirDataflowTestBase {
    pub fn new(analysis: MirDataflowAnalysis) -> MirDataflowTestBase {
        MirDataflowTestBase {
            base: RsTestBase::new(),
            analysis,
        }
    }

    /// `doTest(code, mir)`.
    #[track_caller]
    pub fn do_test(&self, code: &str, mir: &str) {
        self.base.run(|fixture| {
            fixture.inline_main(code);
            let actual = expect_hook(fixture.hooks().mir_dataflow_dump(
                fixture.db(),
                fixture.file_id(),
                "main",
                self.analysis,
            ));
            let expected = trim_indent(mir);
            assert!(
                actual == expected,
                "expected:\n{expected}\nactual:\n{actual}"
            );
        });
    }
}
