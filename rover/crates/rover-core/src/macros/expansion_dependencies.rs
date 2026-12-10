//! The inputs of a macro expansion besides the macro call and the macro definition: external
//! files a procedural macro reads (reported by the proc macro server, referenced by
//! `include_str!`/`include_bytes!` in the expansion, or listed as `cargo:rerun-if-changed`
//! inputs of the build script of the package) and the location of the macro call, if the macro
//! asked for it (`Span::local_file()`, `Span::line()`, ...).
//!
//! The dependencies are recorded while a macro is expanded and checked before a cached
//! expansion is reused, so that editing a `.proto` or `.slint` file re-expands the macros that
//! read it.

use std::cell::RefCell;
use std::fs;
use std::sync::Arc;
use std::time::SystemTime;

use camino::{Utf8Path, Utf8PathBuf};

/// The number of directory entries scanned to fingerprint a tracked directory.
const MAX_DIRECTORY_ENTRIES: usize = 4096;

/// The file containing a macro call, as seen by a procedural macro.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcMacroCallSite {
    /// The local path of the file.
    pub path: Utf8PathBuf,
    /// The text of the file.
    pub text: Arc<str>,
    /// The offset of the macro call body in the file. The offsets of the call body (see
    /// `MacroCallBody`) are relative to it.
    pub body_offset: u32,
}

impl ProcMacroCallSite {
    /// The 1-based line and column (in characters) of `offset` in the file.
    pub fn line_column(&self, offset: u32) -> (u32, u32) {
        let offset = (offset as usize).min(self.text.len());
        let offset = (0..=offset)
            .rev()
            .find(|it| self.text.is_char_boundary(*it))
            .unwrap_or(0);
        let before = &self.text[..offset];
        let line_start = before.rfind('\n').map_or(0, |it| it + 1);
        let line = before.matches('\n').count() + 1;
        let column = before[line_start..].chars().count() + 1;
        (line as u32, column as u32)
    }

    fn key(&self) -> CallSiteKey {
        CallSiteKey {
            path: self.path.clone(),
            body_offset: self.body_offset,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct CallSiteKey {
    path: Utf8PathBuf,
    body_offset: u32,
}

/// The modification stamp of a tracked file or directory: `None` if it does not exist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Stamp {
    modified: Option<SystemTime>,
    len: u64,
}

/// An external file (or directory) an expansion depends on, with its stamp at the time of the
/// expansion.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TrackedFile {
    pub path: Utf8PathBuf,
    stamp: Option<Stamp>,
}

impl TrackedFile {
    /// The current state of `path`. A directory is stamped with its newest file (Rust sources
    /// excluded, since they are tracked by name resolution).
    pub fn current(path: &Utf8Path) -> TrackedFile {
        TrackedFile {
            path: path.to_owned(),
            stamp: stamp(path),
        }
    }

    pub fn is_up_to_date(&self) -> bool {
        stamp(&self.path) == self.stamp
    }
}

fn stamp(path: &Utf8Path) -> Option<Stamp> {
    let metadata = fs::metadata(path).ok()?;
    if !metadata.is_dir() {
        return Some(Stamp {
            modified: metadata.modified().ok(),
            len: metadata.len(),
        });
    }
    let mut newest = None;
    let mut count = 0u64;
    let mut stack = vec![path.to_owned()];
    'walk: while let Some(dir) = stack.pop() {
        let Ok(entries) = dir.read_dir_utf8() else {
            continue;
        };
        for entry in entries.flatten() {
            if count as usize >= MAX_DIRECTORY_ENTRIES {
                break 'walk;
            }
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_dir() {
                stack.push(entry.path().to_owned());
            } else if entry.path().extension() != Some("rs") {
                count += 1;
                let modified = entry.metadata().ok().and_then(|it| it.modified().ok());
                newest = newest.max(modified);
            }
        }
    }
    Some(Stamp {
        modified: newest,
        len: count,
    })
}

/// What a macro expansion depends on besides the macro call body and the macro definition.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExpansionDependencies {
    files: Vec<TrackedFile>,
    call_site: Option<CallSiteKey>,
    /// The id of the proc macro server process that made the expansion. A procedural macro
    /// that keeps state between invocations has it in this process only.
    server_process: Option<u64>,
}

impl ExpansionDependencies {
    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.call_site.is_none() && self.server_process.is_none()
    }

    pub fn server_process(&self) -> Option<u64> {
        self.server_process
    }

    pub fn files(&self) -> impl Iterator<Item = &Utf8Path> {
        self.files.iter().map(|it| it.path.as_path())
    }

    /// Whether an expansion made with these dependencies can be reused for a macro call at
    /// `call_site`: the tracked files did not change, and the macro call did not move if the
    /// expansion depends on its location.
    pub fn is_up_to_date(&self, call_site: Option<&ProcMacroCallSite>) -> bool {
        let same_site = match &self.call_site {
            Some(key) => call_site.is_some_and(|site| site.key() == *key),
            None => true,
        };
        same_site && self.files.iter().all(TrackedFile::is_up_to_date)
    }

    fn track_file(&mut self, path: &Utf8Path) {
        if !self.files.iter().any(|it| it.path == path) {
            self.files.push(TrackedFile::current(path));
        }
    }
}

struct Frame {
    call_site: Option<Arc<ProcMacroCallSite>>,
    dependencies: ExpansionDependencies,
}

thread_local! {
    static FRAMES: RefCell<Vec<Frame>> = const { RefCell::new(Vec::new()) };
}

/// Runs `f` with `call_site` as the location of the macro call being expanded on this thread
/// (see [`current_call_site`]).
pub fn with_call_site<R>(call_site: Option<Arc<ProcMacroCallSite>>, f: impl FnOnce() -> R) -> R {
    record_dependencies(call_site, f).0
}

/// Runs `f`, which expands a macro, and collects the dependencies it reports with
/// [`track_file`] and [`track_call_site`]. The call site is inherited from the enclosing
/// [`with_call_site`] if `None`.
pub fn record_dependencies<R>(
    call_site: Option<Arc<ProcMacroCallSite>>,
    f: impl FnOnce() -> R,
) -> (R, ExpansionDependencies) {
    let call_site = call_site.or_else(current_call_site);
    FRAMES.with(|frames| {
        frames.borrow_mut().push(Frame {
            call_site,
            dependencies: ExpansionDependencies::default(),
        })
    });
    struct Pop;
    impl Drop for Pop {
        fn drop(&mut self) {
            FRAMES.with(|frames| frames.borrow_mut().pop());
        }
    }
    let pop = Pop;
    let result = f();
    let dependencies = FRAMES.with(|frames| {
        frames
            .borrow_mut()
            .last_mut()
            .map(|frame| std::mem::take(&mut frame.dependencies))
            .unwrap_or_default()
    });
    drop(pop);
    (result, dependencies)
}

/// The location of the macro call being expanded on this thread, if known.
pub fn current_call_site() -> Option<Arc<ProcMacroCallSite>> {
    FRAMES.with(|frames| frames.borrow().last().and_then(|it| it.call_site.clone()))
}

/// Records that the expansion being made on this thread depends on the external file `path`.
pub fn track_file(path: &Utf8Path) {
    FRAMES.with(|frames| {
        if let Some(frame) = frames.borrow_mut().last_mut() {
            frame.dependencies.track_file(path);
        }
    });
}

/// Records that the expansion being made on this thread was made by the proc macro server
/// process `id`.
pub fn track_server_process(id: u64) {
    FRAMES.with(|frames| {
        if let Some(frame) = frames.borrow_mut().last_mut() {
            frame.dependencies.server_process = Some(id);
        }
    });
}

/// Records that the expansion being made on this thread depends on the location of the macro
/// call.
pub fn track_call_site() {
    FRAMES.with(|frames| {
        if let Some(frame) = frames.borrow_mut().last_mut() {
            frame.dependencies.call_site = frame.call_site.as_ref().map(|it| it.key());
        }
    });
}

/// The files referenced by `include_str!`, `include_bytes!` and `include!` calls with a
/// string literal argument in the expansion of a procedural macro. Proc macros emit such calls
/// to make the compiler track the files they read (e.g. `pest_derive` for grammar files).
/// Relative paths are relative to the directory of the file of the macro call.
pub fn included_files(expansion: &str, call_site_dir: Option<&Utf8Path>) -> Vec<Utf8PathBuf> {
    let mut result = Vec::new();
    for macro_name in ["include_str", "include_bytes", "include"] {
        let mut rest = expansion;
        while let Some(index) = rest.find(macro_name) {
            let preceded_by_ident = rest[..index]
                .chars()
                .next_back()
                .is_some_and(|it| it.is_alphanumeric() || it == '_');
            rest = &rest[index + macro_name.len()..];
            if preceded_by_ident {
                continue;
            }
            let Some(argument) = include_argument(rest) else {
                continue;
            };
            let path = Utf8Path::new(&argument);
            let path = match call_site_dir {
                _ if path.is_absolute() => path.to_owned(),
                Some(dir) => dir.join(path),
                None => continue,
            };
            if !result.contains(&path) {
                result.push(path);
            }
        }
    }
    result
}

/// `! ( "path" )` → `path`
fn include_argument(text: &str) -> Option<String> {
    let text = text.trim_start().strip_prefix('!')?.trim_start();
    let text = text
        .strip_prefix('(')
        .or_else(|| text.strip_prefix('['))
        .or_else(|| text.strip_prefix('{'))?
        .trim_start();
    let text = text.strip_prefix('"')?;
    let mut value = String::new();
    let mut chars = text.chars();
    loop {
        match chars.next()? {
            '"' => break,
            '\\' => match chars.next()? {
                '\\' => value.push('\\'),
                '"' => value.push('"'),
                'n' => value.push('\n'),
                't' => value.push('\t'),
                '\'' => value.push('\''),
                _ => return None,
            },
            c => value.push(c),
        }
    }
    let rest = chars.as_str().trim_start();
    (rest.starts_with(')') || rest.starts_with(']') || rest.starts_with('}')).then_some(value)
}

/// The `cargo:rerun-if-changed` (and `cargo::rerun-if-changed`) inputs of the build script
/// whose `OUT_DIR` is `out_dir`, read from the `output` file Cargo stores next to it. Relative
/// paths are relative to `manifest_dir`.
pub fn build_script_rerun_if_changed(
    out_dir: &Utf8Path,
    manifest_dir: &Utf8Path,
) -> Vec<Utf8PathBuf> {
    let Some(output) = out_dir.parent().map(|it| it.join("output")) else {
        return Vec::new();
    };
    let Ok(text) = fs::read_to_string(&output) else {
        return Vec::new();
    };
    parse_rerun_if_changed(&text, manifest_dir)
}

fn parse_rerun_if_changed(output: &str, manifest_dir: &Utf8Path) -> Vec<Utf8PathBuf> {
    let mut result: Vec<Utf8PathBuf> = Vec::new();
    for line in output.lines() {
        let Some(path) = line
            .strip_prefix("cargo::rerun-if-changed=")
            .or_else(|| line.strip_prefix("cargo:rerun-if-changed="))
        else {
            continue;
        };
        let path = Utf8Path::new(path.trim());
        if path.as_str().is_empty() || path.extension() == Some("rs") {
            continue;
        }
        let path = manifest_dir.join(path);
        if !result.contains(&path) {
            result.push(path);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rerun_if_changed_inputs() {
        let output = "cargo:rerun-if-changed=proto/api.proto\n\
                      cargo:rustc-env=FOO=1\n\
                      cargo::rerun-if-changed=ui\n\
                      cargo:rerun-if-changed=build.rs\n\
                      cargo:rerun-if-changed=/abs/schema.json\n\
                      cargo:rerun-if-changed=proto/api.proto\n";
        assert_eq!(
            parse_rerun_if_changed(output, Utf8Path::new("/pkg")),
            ["/pkg/proto/api.proto", "/pkg/ui", "/abs/schema.json"].map(Utf8PathBuf::from)
        );
    }

    #[test]
    fn include_calls_in_expansions() {
        let expansion = r#"
            const _GRAMMAR: &str = include_str!("grammar.pest");
            const _ABS: &[u8] = include_bytes! ( "/data/blob.bin" );
            const _: () = my_include_str!("ignored.txt");
            const _: &str = include_str!(concat!("a", "b"));
            include!("generated.rs");
        "#;
        assert_eq!(
            included_files(expansion, Some(Utf8Path::new("/pkg/src"))),
            [
                "/pkg/src/grammar.pest",
                "/data/blob.bin",
                "/pkg/src/generated.rs"
            ]
            .map(Utf8PathBuf::from)
        );
        assert_eq!(
            included_files(expansion, None),
            [Utf8PathBuf::from("/data/blob.bin")]
        );
    }

    #[test]
    fn tracked_files_are_invalidated_by_modification() {
        let dir = tempfile::tempdir().unwrap();
        let dir = Utf8Path::from_path(dir.path()).unwrap().to_owned();
        let file = dir.join("schema.proto");
        fs::write(&file, "message A {}").unwrap();
        let tracked_file = TrackedFile::current(&file);
        let tracked_dir = TrackedFile::current(&dir);
        assert!(tracked_file.is_up_to_date() && tracked_dir.is_up_to_date());

        fs::write(&file, "message A { int32 b = 1; }").unwrap();
        assert!(!tracked_file.is_up_to_date());
        assert!(!tracked_dir.is_up_to_date());

        let missing = TrackedFile::current(&dir.join("missing.slint"));
        assert!(missing.is_up_to_date());
        fs::write(dir.join("missing.slint"), "").unwrap();
        assert!(!missing.is_up_to_date());
    }

    #[test]
    fn recorded_dependencies() {
        let site = Arc::new(ProcMacroCallSite {
            path: Utf8PathBuf::from("/pkg/src/lib.rs"),
            text: Arc::from("fn a() {}\nfoo!(x);\n"),
            body_offset: 15,
        });
        let ((), dependencies) = record_dependencies(Some(site.clone()), || {
            let ((), nested) = record_dependencies(None, || {
                assert_eq!(current_call_site(), Some(site.clone()));
                track_file(Utf8Path::new("/nested"));
            });
            assert_eq!(
                nested.files().collect::<Vec<_>>(),
                [Utf8Path::new("/nested")]
            );
            track_call_site();
        });
        assert!(dependencies.files().next().is_none());
        assert!(dependencies.is_up_to_date(Some(&site)));
        let moved = ProcMacroCallSite {
            body_offset: 16,
            ..(*site).clone()
        };
        assert!(!dependencies.is_up_to_date(Some(&moved)));
        assert!(!dependencies.is_up_to_date(None));
        assert_eq!(current_call_site(), None);
        assert_eq!(site.line_column(15), (2, 6));
        assert_eq!(site.line_column(0), (1, 1));
    }
}
