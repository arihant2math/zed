//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/util/CargoArgsParser.kt

use std::sync::LazyLock;

use regex::Regex;
use rustc_hash::FxHashMap;

pub struct CargoArgsParser<'a> {
    cargo_args: &'a [String],
    options_to_args_count_range: &'static FxHashMap<&'static str, OptionArgsCountRange>,
}

impl<'a> CargoArgsParser<'a> {
    pub fn parse_args(command_name: &str, cargo_args: &[String]) -> ParsedCargoArgs {
        match command_name {
            "run" => CargoArgsParser::parse_run_args(cargo_args),
            "test" | "bench" => CargoArgsParser::parse_test_args(cargo_args),
            _ => {
                tracing::error!("Unsupported command: {command_name}");
                ParsedCargoArgs {
                    command_arguments: cargo_args.to_vec(),
                    executable_arguments: Vec::new(),
                }
            }
        }
    }

    fn parse_run_args(cargo_args: &[String]) -> ParsedCargoArgs {
        let args_parser = CargoArgsParser {
            cargo_args,
            options_to_args_count_range: &RUN_OPTIONS,
        };
        let SplitCargoArgs {
            command_options,
            mut positional_arguments,
        } = args_parser.split_args();
        if positional_arguments.first().is_some_and(|it| it == "--") {
            positional_arguments.remove(0);
        }
        ParsedCargoArgs {
            command_arguments: command_options,
            executable_arguments: positional_arguments,
        }
    }

    fn parse_test_args(cargo_args: &[String]) -> ParsedCargoArgs {
        let args_parser = CargoArgsParser {
            cargo_args,
            options_to_args_count_range: &TEST_OPTIONS,
        };
        let SplitCargoArgs {
            command_options,
            positional_arguments,
        } = args_parser.split_args();
        let (positional_pre, positional_post) = split_on_double_dash(&positional_arguments);

        // Don't drop the last element of `positional_pre` so that Cargo will check the arguments
        let mut command_arguments = command_options;
        command_arguments.extend(positional_pre.iter().cloned());

        // The last positional argument before `--` and all arguments after are passed to the
        // test binary
        let executable_arguments = positional_pre
            .last()
            .cloned()
            .into_iter()
            .chain(positional_post)
            .collect();

        ParsedCargoArgs {
            command_arguments,
            executable_arguments,
        }
    }

    fn split_args(&self) -> SplitCargoArgs {
        let mut command_options = Vec::new();
        let mut positional_arguments = Vec::new();

        let mut i = 0;
        while i < self.cargo_args.len() {
            let arg = &self.cargo_args[i];
            if arg == "--" {
                // End of options: collect the remaining arguments as positional-only arguments
                positional_arguments.extend_from_slice(&self.cargo_args[i..]);
                break;
            } else if arg.starts_with('-') {
                let option_args_count = self.get_actual_option_args_count(i);
                let option_with_args = &self.cargo_args[i..i + option_args_count + 1];
                command_options.extend_from_slice(option_with_args);
                i += option_with_args.len();
            } else {
                positional_arguments.push(arg.clone());
                i += 1;
            }
        }

        SplitCargoArgs {
            command_options,
            positional_arguments,
        }
    }

    fn get_actual_option_args_count(&self, option_idx: usize) -> usize {
        let option = self.cargo_args[option_idx].as_str();
        // Unknown options are assumed to be flags
        let max_args_count = self
            .options_to_args_count_range
            .get(option)
            .unwrap_or(&OptionArgsCountRange::ZERO)
            .max;
        self.cargo_args[option_idx + 1..]
            .iter()
            .take_while(|it| *it != "--" && !OPTION_NAME_RE.is_match(it))
            .take(max_args_count)
            .count()
    }
}

/// The maximum number of arguments an option takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct OptionArgsCountRange {
    max: usize,
}

impl OptionArgsCountRange {
    const ZERO: OptionArgsCountRange = OptionArgsCountRange { max: 0 };
    const ONE: OptionArgsCountRange = OptionArgsCountRange { max: 1 };
    const MANY: OptionArgsCountRange = OptionArgsCountRange { max: usize::MAX };
}

struct SplitCargoArgs {
    command_options: Vec<String>,
    positional_arguments: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ParsedCargoArgs {
    pub command_arguments: Vec<String>,
    pub executable_arguments: Vec<String>,
}

/// Splits `arguments` into the parts before and after the first `--`.
pub fn split_on_double_dash(arguments: &[String]) -> (Vec<String>, Vec<String>) {
    match arguments.iter().position(|it| it == "--") {
        Some(idx) => (arguments[..idx].to_vec(), arguments[idx + 1..].to_vec()),
        None => (arguments.to_vec(), Vec::new()),
    }
}

static OPTION_NAME_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:-[a-zA-Z0-9]|--[a-zA-Z0-9]+(?:[-_.][a-zA-Z0-9]+)*)$").expect("valid regex")
});

static RUN_OPTIONS: LazyLock<FxHashMap<&'static str, OptionArgsCountRange>> = LazyLock::new(|| {
    [
        ("--bin", OptionArgsCountRange::ONE),
        ("--example", OptionArgsCountRange::ONE),
        ("-p", OptionArgsCountRange::ONE),
        ("--package", OptionArgsCountRange::ONE),
        ("-j", OptionArgsCountRange::ONE),
        ("--jobs", OptionArgsCountRange::ONE),
        ("--color", OptionArgsCountRange::ONE),
        ("--profile", OptionArgsCountRange::ONE),
        ("-F", OptionArgsCountRange::MANY),
        ("--features", OptionArgsCountRange::MANY),
        ("--config", OptionArgsCountRange::ONE),
        ("-Z", OptionArgsCountRange::ONE),
        ("--target", OptionArgsCountRange::ONE),
        ("--target-dir", OptionArgsCountRange::ONE),
        ("--manifest-path", OptionArgsCountRange::ONE),
        ("--message-format", OptionArgsCountRange::ONE),
    ]
    .into_iter()
    .collect()
});

static TEST_OPTIONS: LazyLock<FxHashMap<&'static str, OptionArgsCountRange>> =
    LazyLock::new(|| {
        let mut options = RUN_OPTIONS.clone();
        options.extend([
            ("--test", OptionArgsCountRange::ONE),
            ("--bench", OptionArgsCountRange::ONE),
            ("--exclude", OptionArgsCountRange::ONE),
        ]);
        options
    });

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::ParametersListUtil;

    const CASES: &[(&str, &str, &str, &str)] = &[
        ("run", "a", "", "a"),
        ("run", "a b", "", "a b"),
        ("run", "-- a b", "", "a b"),
        ("run", "a -- b", "", "a -- b"),
        ("run", "a -- -- b", "", "a -- -- b"),
        ("run", "-- -- a", "", "-- a"),
        ("run", "--bin a", "--bin a", ""),
        ("run", "--bin a b", "--bin a", "b"),
        ("run", "--test a", "--test", "a"),
        ("run", "-F a b", "-F a b", ""),
        ("run", "--features a b", "--features a b", ""),
        ("run", "--qwe a", "--qwe", "a"),
        ("run", "--color always", "--color always", ""),
        ("run", "--profile debuginfo", "--profile debuginfo", ""),
        ("run", "--config KEY=VALUE", "--config KEY=VALUE", ""),
        ("test", "a", "a", "a"),
        ("test", "a b", "a b", "b"),
        ("test", "-- a b", "", "a b"),
        ("test", "a -- b", "a", "a b"),
        ("test", "a -- -- b", "a", "a -- b"),
        ("test", "-- -- a", "", "-- a"),
        ("test", "--bin a", "--bin a", ""),
        ("test", "--test a", "--test a", ""),
        ("test", "--bin a b", "--bin a b", "b"),
        ("test", "-F a b", "-F a b", ""),
        ("test", "--features a b", "--features a b", ""),
        ("test", "--qwe a", "--qwe a", "a"),
        ("test", "--color always", "--color always", ""),
        ("test", "--profile debuginfo", "--profile debuginfo", ""),
        ("test", "--config KEY=VALUE", "--config KEY=VALUE", ""),
    ];

    #[test]
    fn parse_args() {
        for (index, &(command, additional_arguments, command_arguments, executable_arguments)) in
            CASES.iter().enumerate()
        {
            assert_eq!(
                CargoArgsParser::parse_args(
                    command,
                    &ParametersListUtil::parse(additional_arguments)
                ),
                ParsedCargoArgs {
                    command_arguments: ParametersListUtil::parse(command_arguments),
                    executable_arguments: ParametersListUtil::parse(executable_arguments),
                },
                "{index}: {command} {additional_arguments}"
            );
        }
    }

    #[test]
    fn split_on_double_dash() {
        let args = |text: &str| ParametersListUtil::parse(text);
        assert_eq!(
            super::split_on_double_dash(&args("--release -- foo bar")),
            (args("--release"), args("foo bar"))
        );
        assert_eq!(
            super::split_on_double_dash(&args("a -- b -- c")),
            (args("a"), args("b -- c"))
        );
        assert_eq!(
            super::split_on_double_dash(&args("a b")),
            (args("a b"), vec![])
        );
    }

    #[test]
    fn option_names() {
        for option in ["-p", "--bin", "--target-dir", "--foo_bar.baz", "-Z"] {
            assert!(OPTION_NAME_RE.is_match(option), "{option}");
        }
        for not_option in ["-", "--", "-pp", "--a-", "a", "--a b"] {
            assert!(!OPTION_NAME_RE.is_match(not_option), "{not_option}");
        }
    }
}
