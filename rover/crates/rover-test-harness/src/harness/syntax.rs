//! Lexer and parser test bases checked against golden files.

use rover_syntax::lexer::RsEscapesLexer;

use crate::fixture::RsTestBase;
use crate::golden::{
    GoldenCase, GoldenDir, check_escapes_lexer_golden, check_highlighting_lexer_golden,
    check_lexer_golden, check_parsing_golden, dirs, parse_test_file, print_rust_tokens,
    psi_to_string,
};
use crate::util::assert_same_lines;

test_base!(
    /// `RsLexingTestCaseBase`: token dumps compared with `.txt` golden files.
    RsLexerTestBase { data_path: String }
);

impl Default for RsLexerTestBase {
    fn default() -> Self {
        RsLexerTestBase::new(dirs::LEXER)
    }
}

impl RsLexerTestBase {
    pub fn new(data_path: &str) -> RsLexerTestBase {
        RsLexerTestBase {
            base: RsTestBase::new(),
            data_path: data_path.to_owned(),
        }
    }

    /// `doTest()` of the test `test_name`.
    #[track_caller]
    pub fn do_test(&self, test_name: &str) {
        check_lexer_golden(&GoldenDir::new(&self.data_path).case(test_name));
    }

    /// `doTest(lexer)` of the test `test_name` with an escapes lexer.
    #[track_caller]
    pub fn do_escapes_test(&self, test_name: &str, lexer: RsEscapesLexer) {
        check_escapes_lexer_golden(&GoldenDir::new(&self.data_path).case(test_name), lexer);
    }

    /// `doTest()` of the test `test_name` with the highlighting lexer.
    #[track_caller]
    pub fn do_highlighting_test(&self, test_name: &str) {
        check_highlighting_lexer_golden(&GoldenDir::new(&self.data_path).case(test_name));
    }

    /// Compares the token dump of `text` with `expected`.
    #[track_caller]
    pub fn check_tokens(&self, text: &str, expected: &str) {
        assert_same_lines(expected.trim_end(), print_rust_tokens(text).trim_end());
    }
}

test_base!(
    /// `RsParsingTestCaseBase`: syntax tree dumps compared with `.txt` golden files.
    RsParsingTestBase { data_path: String }
);

impl RsParsingTestBase {
    /// `data_path` is `complete` or `partial`, below the parser fixtures.
    pub fn new(data_path: &str) -> RsParsingTestBase {
        RsParsingTestBase {
            base: RsTestBase::new(),
            data_path: format!("org/rust/lang/core/parser/fixtures/{data_path}"),
        }
    }

    pub fn case(&self, test_name: &str) -> GoldenCase {
        GoldenDir::new(&self.data_path).case(test_name)
    }

    /// `doTest(checkResult = true)`: returns whether the file has parse errors.
    #[track_caller]
    pub fn do_test(&self, test_name: &str) -> bool {
        check_parsing_golden(&self.case(test_name))
    }

    /// `RsCompleteParsingTestCase.doTest`: the tree matches and has no errors.
    #[track_caller]
    pub fn do_complete_test(&self, test_name: &str) {
        assert!(
            !self.do_test(test_name),
            "unexpected parse errors in {test_name}"
        );
    }

    /// `RsPartialParsingTestCase.doTest`: the tree matches and has errors.
    #[track_caller]
    pub fn do_partial_test(&self, test_name: &str) {
        assert!(
            self.do_test(test_name),
            "expected parse errors in {test_name}"
        );
    }

    /// `checkFileParsed`: parsing terminates.
    pub fn check_file_parsed(&self, test_name: &str) {
        let text = self.case(test_name).load("rs");
        parse_test_file(text.trim());
    }

    /// Compares the tree of `code` with `expected`.
    #[track_caller]
    pub fn check_tree(&self, code: &str, expected: &str) {
        let root = parse_test_file(code).syntax_node();
        assert_same_lines(expected.trim_end(), psi_to_string(&root).trim_end());
    }
}
