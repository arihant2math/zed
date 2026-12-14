//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/CargoConfig.kt

use rustc_hash::FxHashMap;
use serde::Deserialize;

/// <https://doc.rust-lang.org/cargo/reference/config.html>
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CargoConfig {
    pub build_targets: Vec<String>,
    pub env: FxHashMap<String, EnvValue>,
    /// `build.rustflags`.
    pub build_rustflags: Vec<String>,
    /// `target.<triple>.rustflags` by triple.
    pub target_rustflags: FxHashMap<String, Vec<String>>,
}

impl CargoConfig {
    /// The flags Cargo passes to `rustc` when compiling for `target`: the first of
    /// `CARGO_ENCODED_RUSTFLAGS`, `RUSTFLAGS`, `target.<triple>.rustflags` and
    /// `build.rustflags` that is set.
    pub fn rustflags(&self, target: Option<&str>) -> Vec<String> {
        if let Ok(flags) = std::env::var("CARGO_ENCODED_RUSTFLAGS") {
            return flags
                .split('\x1f')
                .filter(|it| !it.is_empty())
                .map(str::to_owned)
                .collect();
        }
        if let Ok(flags) = std::env::var("RUSTFLAGS") {
            return flags.split_whitespace().map(str::to_owned).collect();
        }
        target
            .and_then(|target| self.target_rustflags.get(target))
            .unwrap_or(&self.build_rustflags)
            .clone()
    }
}

/// The options among `rustflags` that change the `cfg` options of a target: `--cfg`,
/// `-C target-cpu` and `-C target-feature`, with their values.
pub fn cfg_affecting_rustflags(rustflags: &[String]) -> Vec<String> {
    let mut result = Vec::new();
    let mut flags = rustflags.iter();
    while let Some(flag) = flags.next() {
        let affects = |option: &str| {
            option.starts_with("target-cpu=") || option.starts_with("target-feature=")
        };
        match flag.as_str() {
            "--cfg" | "-C" | "--codegen" => {
                let Some(value) = flags.next() else {
                    break;
                };
                if flag == "--cfg" || affects(value) {
                    result.extend([flag.clone(), value.clone()]);
                }
            }
            flag if flag.starts_with("--cfg=") => result.push(flag.to_owned()),
            flag if flag.strip_prefix("-C").is_some_and(affects) => result.push(flag.to_owned()),
            _ => {}
        }
    }
    result
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
pub struct EnvValue {
    pub value: String,
    #[serde(rename = "force", default)]
    pub is_forced: bool,
    #[serde(rename = "relative", default)]
    pub is_relative: bool,
}

impl EnvValue {
    pub fn new(value: impl Into<String>) -> EnvValue {
        EnvValue {
            value: value.into(),
            is_forced: false,
            is_relative: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cfg_affecting_flags() {
        let flags: Vec<String> = [
            "-C",
            "link-arg=-Tlink.x",
            "-C",
            "target-cpu=cortex-m33",
            "--cfg",
            "board=\"v2\"",
            "-Ctarget-feature=+dsp",
            "--cfg=fast",
            "-Copt-level=s",
            "-Z",
            "x",
        ]
        .map(str::to_owned)
        .into();
        assert_eq!(
            cfg_affecting_rustflags(&flags),
            [
                "-C",
                "target-cpu=cortex-m33",
                "--cfg",
                "board=\"v2\"",
                "-Ctarget-feature=+dsp",
                "--cfg=fast",
            ]
        );
    }

    #[test]
    fn env_value_defaults() {
        let value: EnvValue = serde_json::from_str(r#"{"value": "foo", "unknown": 1}"#).unwrap();
        assert_eq!(value, EnvValue::new("foo"));

        let value: EnvValue =
            serde_json::from_str(r#"{"value": "bar", "force": true, "relative": true}"#).unwrap();
        assert!(value.is_forced && value.is_relative);
    }
}
