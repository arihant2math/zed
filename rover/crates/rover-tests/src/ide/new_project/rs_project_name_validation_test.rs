//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/newProject/RsProjectNameValidationTest.kt

use rover_ide::new_project::RsPackageNameValidator;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

/// `(name, isBinary, isValid)`.
const DATA: &[(&str, bool, bool)] = &[
    ("valid-package_name", false, true),
    ("crate", false, false),
    ("build", false, true),
    ("build", true, false),
    ("1name", false, false),
    ("package.name", false, false),
    ("パッケージ", false, true),
    ("test", false, false),
    ("async", false, false),
    ("dyn", false, false),
    ("native", true, true),
];

fn test(_: &MethodContext<'_>) {
    for (index, &(name, is_binary, is_valid)) in DATA.iter().enumerate() {
        let message = RsPackageNameValidator::validate(name, is_binary);
        assert_eq!(
            message.is_none(),
            is_valid,
            "{index}: \"{name}\" is valid: {is_valid}, message: {message:?}"
        );
    }
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(runner, "RsProjectNameValidationTest", [test]);
}
