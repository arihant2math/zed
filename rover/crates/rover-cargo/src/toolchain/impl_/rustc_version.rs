//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/toolchain/impl/RustcVersion.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/toolchain/RustChannel.kt

use std::fmt;
use std::sync::LazyLock;

use regex::Regex;
use semver::Version;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RustcVersion {
    pub semver: Version,
    pub host: String,
    pub channel: RustChannel,
    pub commit_hash: Option<String>,
    pub commit_date: Option<LocalDate>,
}

impl RustcVersion {
    pub fn new(semver: Version, host: impl Into<String>, channel: RustChannel) -> RustcVersion {
        RustcVersion {
            semver,
            host: host.into(),
            channel,
            commit_hash: None,
            commit_date: None,
        }
    }
}

/// Parses the output of `rustc --version --verbose`:
///
/// ```text
/// rustc 1.8.0-beta.1 (facbfdd71 2016-03-02)
/// binary: rustc
/// commit-hash: facbfdd71cb6ed0aeaeb06b6b8428f333de4072b
/// commit-date: 2016-03-02
/// host: x86_64-unknown-linux-gnu
/// release: 1.8.0-beta.1
/// ```
///
/// Vendor builds such as Ferrocene may annotate the version lines, e.g.
/// `rustc 1.83.0 (90b35a623 2024-11-26) (Ferrocene by Ferrous Systems)`.
pub fn parse_rustc_version<S: AsRef<str>>(lines: &[S]) -> Option<RustcVersion> {
    static RELEASE_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^release: (\d+\.\d+\.\d+\S*)").expect("valid regex"));
    static HOST_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^host: (.*)$").expect("valid regex"));
    static COMMIT_HASH_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^commit-hash: ([A-Fa-f0-9]{40})$").expect("valid regex"));
    static COMMIT_DATE_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^commit-date: (\d{4}-\d{2}-\d{2})$").expect("valid regex"));

    let find = |regex: &Regex| {
        lines.iter().find_map(|line| {
            let captures = regex.captures(line.as_ref())?;
            Some(captures.get(1)?.as_str().to_owned())
        })
    };

    let version_text = find(&RELEASE_RE)?;
    let host = find(&HOST_RE)?;
    let commit_hash = find(&COMMIT_HASH_RE);
    let commit_date = find(&COMMIT_DATE_RE).and_then(|date| LocalDate::parse(&date));

    let semver = Version::parse(&version_text).ok()?;
    let channel = RustChannel::from_pre_release(semver.pre.as_str());
    Some(RustcVersion {
        semver,
        host,
        channel,
        commit_hash,
        commit_date,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum RustChannel {
    #[default]
    Default,
    Stable,
    Beta,
    Nightly,
    Dev,
}

impl RustChannel {
    pub const ALL: [RustChannel; 5] = [
        RustChannel::Default,
        RustChannel::Stable,
        RustChannel::Beta,
        RustChannel::Nightly,
        RustChannel::Dev,
    ];

    pub fn index(self) -> i32 {
        self as i32
    }

    pub fn channel(self) -> Option<&'static str> {
        match self {
            RustChannel::Default => None,
            RustChannel::Stable => Some("stable"),
            RustChannel::Beta => Some("beta"),
            RustChannel::Nightly => Some("nightly"),
            RustChannel::Dev => Some("dev"),
        }
    }

    pub fn from_index(index: i32) -> RustChannel {
        RustChannel::ALL
            .into_iter()
            .find(|channel| channel.index() == index)
            .unwrap_or_default()
    }

    pub fn from_pre_release(release_suffix: &str) -> RustChannel {
        if release_suffix.is_empty() {
            RustChannel::Stable
        } else if release_suffix.starts_with("beta") {
            RustChannel::Beta
        } else if release_suffix.starts_with("nightly") {
            RustChannel::Nightly
        } else if release_suffix.starts_with("dev") {
            RustChannel::Dev
        } else {
            RustChannel::Default
        }
    }
}

impl fmt::Display for RustChannel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.channel().unwrap_or("[default]"))
    }
}

/// A calendar date in the ISO-8601 calendar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LocalDate {
    pub year: i32,
    pub month: u8,
    pub day: u8,
}

impl LocalDate {
    pub fn new(year: i32, month: u8, day: u8) -> Option<LocalDate> {
        let is_leap_year = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let days_in_month = match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if is_leap_year => 29,
            2 => 28,
            _ => return None,
        };
        (1..=days_in_month)
            .contains(&day)
            .then_some(LocalDate { year, month, day })
    }

    /// Parses a date in the `YYYY-MM-DD` format.
    pub fn parse(text: &str) -> Option<LocalDate> {
        let mut parts = text.splitn(3, '-');
        let year = parts.next()?;
        let month = parts.next()?;
        let day = parts.next()?;
        if year.len() != 4 || month.len() != 2 || day.len() != 2 {
            return None;
        }
        let all_digits = |part: &str| part.bytes().all(|byte| byte.is_ascii_digit());
        if !(all_digits(year) && all_digits(month) && all_digits(day)) {
            return None;
        }
        LocalDate::new(year.parse().ok()?, month.parse().ok()?, day.parse().ok()?)
    }
}

impl fmt::Display for LocalDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(input: &str, expected: Option<RustcVersion>) {
        let lines: Vec<&str> = input.lines().map(str::trim).collect();
        assert_eq!(parse_rustc_version(&lines), expected);
    }

    fn version(
        semver: &str,
        host: &str,
        channel: RustChannel,
        commit_hash: Option<&str>,
        commit_date: Option<&str>,
    ) -> RustcVersion {
        RustcVersion {
            semver: Version::parse(semver).unwrap(),
            host: host.to_owned(),
            channel,
            commit_hash: commit_hash.map(str::to_owned),
            commit_date: commit_date.map(|date| LocalDate::parse(date).unwrap()),
        }
    }

    #[test]
    fn stable() {
        check(
            "rustc 1.37.0 (eae3437df 2019-08-13)
             binary: rustc
             commit-hash: eae3437dfe991621e8afdc82734f4a172d7ddf9b
             commit-date: 2019-08-13
             host: x86_64-apple-darwin
             release: 1.37.0
             LLVM version: 8.0",
            Some(version(
                "1.37.0",
                "x86_64-apple-darwin",
                RustChannel::Stable,
                Some("eae3437dfe991621e8afdc82734f4a172d7ddf9b"),
                Some("2019-08-13"),
            )),
        );
    }

    #[test]
    fn nightly() {
        check(
            "rustc 1.39.0-nightly (9af17757b 2019-09-02)
             binary: rustc
             commit-hash: 9af17757be1cc3f672928ecf06c40a662c5ec26d
             commit-date: 2019-09-02
             host: x86_64-unknown-linux-gnu
             release: 1.39.0-nightly
             LLVM version: 9.0",
            Some(version(
                "1.39.0-nightly",
                "x86_64-unknown-linux-gnu",
                RustChannel::Nightly,
                Some("9af17757be1cc3f672928ecf06c40a662c5ec26d"),
                Some("2019-09-02"),
            )),
        );
    }

    #[test]
    fn beta() {
        check(
            "rustc 1.38.0-beta.2 (641586c1a 2019-08-21)
             binary: rustc
             commit-hash: 641586c1a54f1b1740f8dd796d7501e34c044da2
             commit-date: 2019-08-21
             host: x86_64-apple-darwin
             release: 1.38.0-beta.2
             LLVM version: 9.0",
            Some(version(
                "1.38.0-beta.2",
                "x86_64-apple-darwin",
                RustChannel::Beta,
                Some("641586c1a54f1b1740f8dd796d7501e34c044da2"),
                Some("2019-08-21"),
            )),
        );
    }

    #[test]
    fn unknown_commit() {
        check(
            "rustc 1.37.0
             binary: rustc
             commit-hash: unknown
             commit-date: unknown
             host: x86_64-unknown-linux-gnu
             release: 1.37.0
             LLVM version: 8.0",
            Some(version(
                "1.37.0",
                "x86_64-unknown-linux-gnu",
                RustChannel::Stable,
                None,
                None,
            )),
        );
    }

    #[test]
    fn ferrocene() {
        check(
            "rustc 1.83.0 (90b35a623 2024-11-26) (Ferrocene by Ferrous Systems)
             binary: rustc
             commit-hash: 90b35a6239c3d8bdabc530a6a0816f7ff89a0aaf
             commit-date: 2024-11-26
             host: x86_64-unknown-linux-gnu
             release: 1.83.0 (Ferrocene by Ferrous Systems)
             LLVM version: 19.1.1",
            Some(version(
                "1.83.0",
                "x86_64-unknown-linux-gnu",
                RustChannel::Stable,
                Some("90b35a6239c3d8bdabc530a6a0816f7ff89a0aaf"),
                Some("2024-11-26"),
            )),
        );
    }

    #[test]
    fn missing_release_or_host() {
        check("binary: rustc\nhost: x86_64-unknown-linux-gnu", None);
        check("binary: rustc\nrelease: 1.37.0", None);
        check("host: x86_64-unknown-linux-gnu\nrelease: 1.37", None);
    }

    #[test]
    fn dates() {
        assert_eq!(LocalDate::parse("2020-02-29"), LocalDate::new(2020, 2, 29));
        assert!(LocalDate::new(2020, 2, 29).is_some());
        assert_eq!(LocalDate::parse("2019-02-29"), None);
        assert_eq!(LocalDate::parse("2019-13-01"), None);
        assert_eq!(LocalDate::parse("2019-1-01"), None);
        assert!(LocalDate::parse("2019-08-13") < LocalDate::parse("2019-09-02"));
        assert_eq!(
            LocalDate::parse("2019-08-13").unwrap().to_string(),
            "2019-08-13"
        );
    }

    #[test]
    fn channels() {
        assert_eq!(RustChannel::from_pre_release(""), RustChannel::Stable);
        assert_eq!(RustChannel::from_pre_release("beta.1"), RustChannel::Beta);
        assert_eq!(
            RustChannel::from_pre_release("nightly"),
            RustChannel::Nightly
        );
        assert_eq!(RustChannel::from_pre_release("dev"), RustChannel::Dev);
        assert_eq!(RustChannel::from_pre_release("rc1"), RustChannel::Default);
        assert_eq!(RustChannel::from_index(3), RustChannel::Nightly);
        assert_eq!(RustChannel::from_index(42), RustChannel::Default);
        assert_eq!(RustChannel::Default.to_string(), "[default]");
    }
}
