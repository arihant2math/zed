//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/psi/RsNumericLiteralValueTest.kt

use rover_syntax::generated::SyntaxKind::FLOAT_LITERAL;
use rover_syntax::literal::RsLiteralKind;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

fn f64(text: &str) -> RsLiteralKind {
    RsLiteralKind::from_token(FLOAT_LITERAL, text).expect("a float literal")
}

type Constructor = fn(&str) -> RsLiteralKind;

const DATA: &[(Constructor, &str, f64)] = &[
    (f64, "1.0", 1.0),
    (f64, "1.0_1", 1.01),
    (f64, "2.4e8", 2.4e8),
    (f64, "10_E-6", 10e-6),
    (f64, "9.", 9.0),
];

fn test(_: &MethodContext<'_>) {
    for (index, &(constructor, input, expected_output)) in DATA.iter().enumerate() {
        let elem = constructor(input);
        assert_eq!(
            Some(expected_output),
            elem.float_value(),
            "{index}: {input}"
        );
    }
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(runner, "RsNumericLiteralValueTest", [test]);
}
