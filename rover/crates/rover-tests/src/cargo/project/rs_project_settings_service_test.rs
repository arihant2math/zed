//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/project/RsProjectSettingsServiceTestBase.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/project/RustProjectSettingsServiceTest.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/project/RustfmtProjectSettingsServiceTest.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/project/RsExternalLinterProjectSettingsServiceTest.kt

use std::collections::BTreeMap;

use rover_cargo::project::settings::{
    MacroExpansionEngine, RsExternalLinterProjectSettingsService, RsProjectSettingsBase,
    RsProjectSettingsServiceBase, RustProjectSettingsService, RustfmtProjectSettingsService,
};
use rover_cargo::toolchain::{ExternalLinter, RustChannel};
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::util::trim_indent;
use rover_test_harness::xml::{deserialize_bean, element_from_xml_string, serialize_bean};

type TestFn = fn(&MethodContext<'_>);

pub fn register(runner: &mut CorpusRunner) {
    let tests: &[(&str, &str, TestFn)] = &[
        (
            "RsExternalLinterProjectSettingsServiceTest",
            "test serialization",
            external_linter_serialization,
        ),
        (
            "RustProjectSettingsServiceTest",
            "test serialization",
            rust_serialization,
        ),
        (
            "RustProjectSettingsServiceTest",
            "test serialization with old fields",
            rust_serialization_with_old_fields,
        ),
        (
            "RustfmtProjectSettingsServiceTest",
            "test serialization",
            rustfmt_serialization,
        ),
    ];
    for &(class, name, test) in tests {
        runner.register_ported(class, name, test);
    }
}

/// `RsProjectSettingsServiceBase.loadStateAndCheck(xml, expected)`.
#[track_caller]
fn load_state_and_check<T: RsProjectSettingsBase>(
    service: &RsProjectSettingsServiceBase<T>,
    xml: &str,
    expected: &str,
) {
    let element = element_from_xml_string(&trim_indent(xml));
    let state: T = deserialize_bean(&element);
    service.load_state(state);
    let actual = serialize_bean(&element.name, &service.state()).to_xml_string();
    assert_eq!(trim_indent(expected), actual);
}

fn external_linter_serialization(_ctx: &MethodContext<'_>) {
    let service = RsExternalLinterProjectSettingsService::default();
    let xml = r#"
            <RsExternalLinterProjectSettings>
              <option name="additionalArguments" value="--unstable-features" />
              <option name="channel" value="nightly" />
              <option name="envs">
                <map>
                  <entry key="ABC" value="123" />
                </map>
              </option>
              <option name="runOnTheFly" value="false" />
              <option name="tool" value="Clippy" />
            </RsExternalLinterProjectSettings>
        "#;
    load_state_and_check(&service, xml, xml);
    assert_eq!("--unstable-features", service.additional_arguments());
    assert_eq!(RustChannel::Nightly, service.channel());
    assert_eq!(
        BTreeMap::from([("ABC".to_owned(), "123".to_owned())]),
        service.envs()
    );
    assert_eq!(ExternalLinter::Clippy, service.tool());
    // The linter runs on the fly by default, so only turning it off is serialized
    assert!(!service.run_on_the_fly());
}

fn rust_serialization(_ctx: &MethodContext<'_>) {
    let service = RustProjectSettingsService::default();
    let xml = r#"
            <RustProjectSettings>
              <option name="autoUpdateEnabled" value="false" />
              <option name="compileAllTargets" value="false" />
              <option name="doctestInjectionEnabled" value="false" />
              <option name="explicitPathToStdlib" value="/stdlib" />
              <option name="macroExpansionEngine" value="DISABLED" />
              <option name="toolchainHomeDirectory" value="/" />
              <option name="useOffline" value="true" />
            </RustProjectSettings>
        "#;
    load_state_and_check(&service, xml, xml);
    assert_eq!(
        Some("/".to_owned()),
        service
            .toolchain()
            .map(|it| it.location().as_str().to_owned())
    );
    assert!(!service.auto_update_enabled());
    assert_eq!(
        Some("/stdlib".to_owned()),
        service.explicit_path_to_stdlib()
    );
    assert!(!service.compile_all_targets());
    assert!(service.use_offline());
    assert_eq!(
        MacroExpansionEngine::Disabled,
        service.macro_expansion_engine()
    );
    assert!(!service.doctest_injection_enabled());
}

fn rust_serialization_with_old_fields(_ctx: &MethodContext<'_>) {
    let service = RustProjectSettingsService::default();
    load_state_and_check(
        &service,
        r#"
            <RustProjectSettings>
              <option name="autoUpdateEnabled" value="false" />
              <option name="compileAllTargets" value="false" />
              <option name="doctestInjectionEnabled" value="false" />
              <option name="explicitPathToStdlib" value="/stdlib" />
              <option name="externalLinter" value="Clippy" />
              <option name="externalLinterArguments" value="--no-default-features" />
              <option name="macroExpansionEngine" value="DISABLED" />
              <option name="runExternalLinterOnTheFly" value="true" />
              <option name="toolchainHomeDirectory" value="/" />
              <option name="useOffline" value="true" />
            </RustProjectSettings>
        "#,
        r#"
            <RustProjectSettings>
              <option name="autoUpdateEnabled" value="false" />
              <option name="compileAllTargets" value="false" />
              <option name="doctestInjectionEnabled" value="false" />
              <option name="explicitPathToStdlib" value="/stdlib" />
              <option name="macroExpansionEngine" value="DISABLED" />
              <option name="toolchainHomeDirectory" value="/" />
              <option name="useOffline" value="true" />
            </RustProjectSettings>
        "#,
    );
}

fn rustfmt_serialization(_ctx: &MethodContext<'_>) {
    let service = RustfmtProjectSettingsService::default();
    let xml = r#"
            <RustfmtProjectSettings>
              <option name="additionalArguments" value="--unstable-features" />
              <option name="channel" value="nightly" />
              <option name="envs">
                <map>
                  <entry key="ABC" value="123" />
                </map>
              </option>
              <option name="runRustfmtOnSave" value="true" />
              <option name="useRustfmt" value="true" />
            </RustfmtProjectSettings>
        "#;
    // `useRustfmt` is enabled by default, so it isn't serialized
    let expected = r#"
            <RustfmtProjectSettings>
              <option name="additionalArguments" value="--unstable-features" />
              <option name="channel" value="nightly" />
              <option name="envs">
                <map>
                  <entry key="ABC" value="123" />
                </map>
              </option>
              <option name="runRustfmtOnSave" value="true" />
            </RustfmtProjectSettings>
        "#;
    load_state_and_check(&service, xml, expected);
    assert_eq!("--unstable-features", service.additional_arguments());
    assert_eq!(RustChannel::Nightly, service.channel());
    assert_eq!(
        BTreeMap::from([("ABC".to_owned(), "123".to_owned())]),
        service.envs()
    );
    assert!(service.use_rustfmt());
    assert!(service.run_rustfmt_on_save());
}
