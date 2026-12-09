//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/toolchain/CargoTest.kt

use std::process::Command;
use std::sync::Arc;

use rover_cargo::project::settings::rust_project_settings_service::RustProjectSettingsService;
use rover_cargo::toolchain::tools::{Cargo, CargoExt};
use rover_cargo::toolchain::{CargoCommandLine, RsLocalToolchain, RsToolchainBase, RustChannel};
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext, Unsupported};
use rover_test_harness::register_ported;
use rover_test_harness::util::trim_indent;

const WD: &str = "/my-crate";

fn cargo() -> Cargo {
    let toolchain: Arc<dyn RsToolchainBase> = Arc::new(RsLocalToolchain::new("/usr/bin"));
    toolchain.cargo()
}

fn command_line(command: &str, arguments: &[&str]) -> CargoCommandLine {
    CargoCommandLine::with_arguments(
        command,
        WD,
        arguments.iter().map(|it| (*it).to_owned()).collect(),
    )
}

/// `GeneralCommandLine.debug()`: the command line and the environment set for it.
fn debug(command: &Command) -> String {
    let mut env: Vec<(String, String)> = command
        .get_envs()
        .filter_map(|(key, value)| {
            Some((
                key.to_string_lossy().into_owned(),
                value?.to_string_lossy().into_owned(),
            ))
        })
        .collect();
    env.sort();
    let command_line_string = std::iter::once(command.get_program())
        .chain(command.get_args())
        .map(|it| it.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(" ");
    let env = env
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join(", ");
    format!("cmd: {command_line_string}\nenv: {env}")
}

/// `checkCommandLine(cmd, expected, expectedWin)`.
#[track_caller]
fn check_command_line(command: &Command, expected: &str, expected_win: &str) {
    let cleaned = trim_indent(if cfg!(windows) {
        expected_win
    } else {
        expected
    });
    assert_eq!(cleaned, debug(command).trim());
}

/// Runs `check` with the Cargo project context of the test project.
fn run(ctx: &MethodContext<'_>, check: impl Fn(&TestFixture)) {
    ctx.run(|fixture| check(fixture));
}

fn colored(fixture: &TestFixture, command_line: &CargoCommandLine) -> Command {
    cargo().to_colored_command_line(&**fixture.cargo_projects().service(), command_line)
}

fn test_run_arguments_preserved(ctx: &MethodContext<'_>) {
    run(ctx, |fixture| {
        check_command_line(
            &colored(
                fixture,
                &command_line("run", &["--bin", "parity", "--", "--prune", "archive"]),
            ),
            "
        cmd: /usr/bin/cargo run --color=always --bin parity -- --prune archive
        env: RUSTC=/usr/bin/rustc, RUST_BACKTRACE=short, TERM=ansi
        ",
            "
        cmd: C:/usr/bin/cargo.exe run --color=always --bin parity -- --prune archive
        env: RUSTC=C:/usr/bin/rustc.exe, RUST_BACKTRACE=short, TERM=ansi
    ",
        );
    });
}

fn test_basic_command(ctx: &MethodContext<'_>) {
    run(ctx, |fixture| {
        check_command_line(
            &cargo().to_general_command_line(
                &**fixture.cargo_projects().service(),
                &command_line("test", &["--all"]),
            ),
            "
        cmd: /usr/bin/cargo test --all
        env: RUSTC=/usr/bin/rustc, RUST_BACKTRACE=short, TERM=ansi
        ",
            "
        cmd: C:/usr/bin/cargo.exe test --all
        env: RUSTC=C:/usr/bin/rustc.exe, RUST_BACKTRACE=short, TERM=ansi
    ",
        );
    });
}

fn test_adds_colors_for_common_commands(ctx: &MethodContext<'_>) {
    run(ctx, |fixture| {
        check_command_line(
            &colored(fixture, &command_line("run", &["--release", "--", "foo"])),
            "
        cmd: /usr/bin/cargo run --color=always --release -- foo
        env: RUSTC=/usr/bin/rustc, RUST_BACKTRACE=short, TERM=ansi
        ",
            "
        cmd: C:/usr/bin/cargo.exe run --color=always --release -- foo
        env: RUSTC=C:/usr/bin/rustc.exe, RUST_BACKTRACE=short, TERM=ansi
    ",
        );
    });
}

fn test_don_t_add_color_for_unknown_command(ctx: &MethodContext<'_>) {
    run(ctx, |fixture| {
        check_command_line(
            &colored(fixture, &command_line("tree", &[])),
            "
        cmd: /usr/bin/cargo tree
        env: RUSTC=/usr/bin/rustc, RUST_BACKTRACE=short, TERM=ansi
        ",
            "
        cmd: C:/usr/bin/cargo.exe tree
        env: RUSTC=C:/usr/bin/rustc.exe, RUST_BACKTRACE=short, TERM=ansi
    ",
        );
    });
}

fn test_adds_nightly_channel(ctx: &MethodContext<'_>) {
    run(ctx, |fixture| {
        let command_line = CargoCommandLine {
            channel: RustChannel::Nightly,
            ..command_line("run", &["--release", "--", "foo"])
        };
        check_command_line(
            &colored(fixture, &command_line),
            "
        cmd: /usr/bin/cargo +nightly run --color=always --release -- foo
        env: RUSTC=/usr/bin/rustc, RUST_BACKTRACE=short, TERM=ansi
        ",
            "
        cmd: C:/usr/bin/cargo.exe +nightly run --color=always --release -- foo
        env: RUSTC=C:/usr/bin/rustc.exe, RUST_BACKTRACE=short, TERM=ansi
    ",
        );
    });
}

fn test_use_nightly_explicitly(ctx: &MethodContext<'_>) {
    run(ctx, |fixture| {
        let command_line = CargoCommandLine {
            toolchain: Some("nightly".to_owned()),
            ..command_line("run", &[])
        };
        check_command_line(
            &colored(fixture, &command_line),
            "
        cmd: /usr/bin/cargo +nightly run --color=always
        env: RUSTC=/usr/bin/rustc, RUST_BACKTRACE=short, TERM=ansi
        ",
            "
        cmd: C:/usr/bin/cargo.exe +nightly run --color=always
        env: RUSTC=C:/usr/bin/rustc.exe, RUST_BACKTRACE=short, TERM=ansi
    ",
        );
    });
}

fn test_override_explicitly_used_toolchain_flag_if_channel_is_set(ctx: &MethodContext<'_>) {
    run(ctx, |fixture| {
        let command_line = CargoCommandLine {
            toolchain: Some("nightly".to_owned()),
            channel: RustChannel::Beta,
            ..command_line("run", &[])
        };
        check_command_line(
            &colored(fixture, &command_line),
            "
        cmd: /usr/bin/cargo +beta run --color=always
        env: RUSTC=/usr/bin/rustc, RUST_BACKTRACE=short, TERM=ansi
        ",
            "
        cmd: C:/usr/bin/cargo.exe +beta run --color=always
        env: RUSTC=C:/usr/bin/rustc.exe, RUST_BACKTRACE=short, TERM=ansi
    ",
        );
    });
}

fn test_adds_offline_option(ctx: &MethodContext<'_>) {
    run(ctx, |fixture| {
        let settings = fixture.db().service::<RustProjectSettingsService>();
        let old_status = settings.use_offline();
        settings.modify(|it| it.use_offline = true);
        let command = colored(fixture, &command_line("run", &["--release", "--", "foo"]));
        settings.modify(|it| it.use_offline = old_status);
        check_command_line(
            &command,
            "
            cmd: /usr/bin/cargo --offline run --color=always --release -- foo
            env: RUSTC=/usr/bin/rustc, RUST_BACKTRACE=short, TERM=ansi
            ",
            "
            cmd: C:/usr/bin/cargo.exe --offline run --color=always --release -- foo
            env: RUSTC=C:/usr/bin/rustc.exe, RUST_BACKTRACE=short, TERM=ansi
        ",
        );
    });
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "CargoTest",
        [
            test_run_arguments_preserved,
            test_basic_command,
            test_adds_colors_for_common_commands,
            test_don_t_add_color_for_unknown_command,
            test_adds_nightly_channel,
            test_use_nightly_explicitly,
            test_override_explicitly_used_toolchain_flag_if_channel_is_set,
            test_adds_offline_option
        ]
    );
    runner.register_method("CargoTest", "test propagates proxy settings", |_| {
        Err(Unsupported::new(
            "HTTP proxy settings (`Cargo.setHttp`) are not supported by the engine",
        ))
    });
}
