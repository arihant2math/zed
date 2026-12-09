//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/toolchain/RustcVersionParsingTest.kt

use rover_cargo::toolchain::RustChannel;
use rover_cargo::toolchain::impl_::rustc_version::{LocalDate, RustcVersion, parse_rustc_version};
use rover_cargo::util::toolchain_util::ToolchainUtilStrExt;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;
use rover_test_harness::util::trim_indent;

fn version(
    semver: &str,
    host: &str,
    channel: RustChannel,
    commit_hash: Option<&str>,
    commit_date: Option<&str>,
) -> RustcVersion {
    RustcVersion {
        commit_hash: commit_hash.map(str::to_owned),
        commit_date: commit_date.map(|it| LocalDate::parse(it).expect("a valid date")),
        ..RustcVersion::new(semver.parse_semver(), host, channel)
    }
}

fn test(_: &MethodContext<'_>) {
    let data = [
        (
            "
                rustc 1.37.0 (eae3437df 2019-08-13)
                binary: rustc
                commit-hash: eae3437dfe991621e8afdc82734f4a172d7ddf9b
                commit-date: 2019-08-13
                host: x86_64-apple-darwin
                release: 1.37.0
                LLVM version: 8.0
            ",
            version(
                "1.37.0",
                "x86_64-apple-darwin",
                RustChannel::Stable,
                Some("eae3437dfe991621e8afdc82734f4a172d7ddf9b"),
                Some("2019-08-13"),
            ),
        ),
        (
            "
                rustc 1.39.0-nightly (9af17757b 2019-09-02)
                binary: rustc
                commit-hash: 9af17757be1cc3f672928ecf06c40a662c5ec26d
                commit-date: 2019-09-02
                host: x86_64-unknown-linux-gnu
                release: 1.39.0-nightly
                LLVM version: 9.0
            ",
            version(
                "1.39.0-nightly",
                "x86_64-unknown-linux-gnu",
                RustChannel::Nightly,
                Some("9af17757be1cc3f672928ecf06c40a662c5ec26d"),
                Some("2019-09-02"),
            ),
        ),
        (
            "
                rustc 1.38.0-beta.2 (641586c1a 2019-08-21)
                binary: rustc
                commit-hash: 641586c1a54f1b1740f8dd796d7501e34c044da2
                commit-date: 2019-08-21
                host: x86_64-apple-darwin
                release: 1.38.0-beta.2
                LLVM version: 9.0
            ",
            version(
                "1.38.0-beta.2",
                "x86_64-apple-darwin",
                RustChannel::Beta,
                Some("641586c1a54f1b1740f8dd796d7501e34c044da2"),
                Some("2019-08-21"),
            ),
        ),
        (
            "
                rustc 1.37.0
                binary: rustc
                commit-hash: unknown
                commit-date: unknown
                host: x86_64-unknown-linux-gnu
                release: 1.37.0
                LLVM version: 8.0
            ",
            version(
                "1.37.0",
                "x86_64-unknown-linux-gnu",
                RustChannel::Stable,
                None,
                None,
            ),
        ),
    ];
    for (input, expected_version) in data {
        let input = trim_indent(input);
        let lines: Vec<&str> = input.lines().collect();
        assert_eq!(Some(expected_version), parse_rustc_version(&lines));
    }
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(runner, "RustcVersionParsingTest", [test]);
}
