use std::fs;
use std::io;

use camino::{Utf8Path, Utf8PathBuf};

use crate::cargo::CargoConstants;

const LOCK_FILE: &str = "Cargo.lock";

/// The place Cargo runs in to fetch the metadata of the stdlib sources at `src_dir`.
///
/// `cargo metadata` and `cargo vendor` write `Cargo.lock` into the workspace root. That fails
/// for stdlib sources in a read-only location (the Nix store, `/usr/lib/rustlib/src/rust`
/// of a distribution package), so Cargo runs in a writable mirror of the sources there: a
/// directory tree with copies of the manifests and lockfiles and symlinks to everything else.
/// The paths Cargo reports inside the mirror are mapped back to the real sources.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StdlibSources {
    pub(crate) src_dir: Utf8PathBuf,
    cargo_dir: Utf8PathBuf,
    /// Whether the sources ship their dependencies in `vendor` together with a lockfile and a
    /// source replacement config, as `rust-src` does since the stdlib has its own workspace.
    /// Such sources are loaded offline and need no `cargo vendor`.
    pub(crate) has_vendored_dependencies: bool,
}

impl StdlibSources {
    /// `mirror_dir` is where a mirror of a read-only `src_dir` is kept. A stale mirror is
    /// rebuilt if `refresh_mirror`.
    pub(crate) fn prepare(
        src_dir: &Utf8Path,
        test_package_src_dir: &Utf8Path,
        mirror_dir: Option<&Utf8Path>,
        refresh_mirror: bool,
    ) -> io::Result<StdlibSources> {
        let src_dir = src_dir.canonicalize_utf8()?;
        let has_vendored_dependencies = has_vendored_dependencies(&src_dir);
        let in_place = StdlibSources {
            src_dir: src_dir.clone(),
            cargo_dir: src_dir.clone(),
            has_vendored_dependencies,
        };
        // Sources with vendored dependencies come with an up-to-date lockfile, so loading them
        // offline doesn't write anything
        if has_vendored_dependencies || (is_writable(&src_dir) && is_writable(test_package_src_dir))
        {
            return Ok(in_place);
        }
        let Some(mirror_dir) = mirror_dir else {
            return Ok(in_place);
        };
        if refresh_mirror && mirror_dir.exists() {
            fs::remove_dir_all(mirror_dir)?;
        }
        if !mirror_dir.exists() {
            create_mirror(&src_dir, mirror_dir)?;
        }
        Ok(StdlibSources {
            src_dir,
            cargo_dir: mirror_dir.canonicalize_utf8()?,
            has_vendored_dependencies,
        })
    }

    pub(crate) fn is_mirrored(&self) -> bool {
        self.cargo_dir != self.src_dir
    }

    /// The directory to run Cargo in instead of `dir` from the stdlib sources.
    pub(crate) fn cargo_path(&self, dir: &Utf8Path) -> Utf8PathBuf {
        match dir.strip_prefix(&self.src_dir) {
            Ok(relative) if self.is_mirrored() => self.cargo_dir.join(relative),
            _ => dir.to_owned(),
        }
    }

    /// The path in the stdlib sources for a path reported by Cargo.
    pub(crate) fn real_path(&self, path: &str) -> String {
        if !self.is_mirrored() {
            return path.to_owned();
        }
        match Utf8Path::new(path).strip_prefix(&self.cargo_dir) {
            Ok(relative) => self.src_dir.join(relative).into_string(),
            Err(_) => path.to_owned(),
        }
    }
}

fn has_vendored_dependencies(src_dir: &Utf8Path) -> bool {
    let has_config = ["config.toml", "config"]
        .iter()
        .any(|name| src_dir.join(".cargo").join(name).is_file());
    has_config && src_dir.join("vendor").is_dir() && src_dir.join(LOCK_FILE).is_file()
}

/// Whether files can be created in `dir`. Permission bits are not enough to tell, e.g. for
/// root or read-only mounts.
fn is_writable(dir: &Utf8Path) -> bool {
    tempfile::Builder::new()
        .prefix(".rover-write-check")
        .tempfile_in(dir)
        .is_ok()
}

/// Builds the mirror of `src_dir` in a temporary sibling of `mirror_dir` and moves it into
/// place, so that an interrupted build never leaves a partial mirror behind.
fn create_mirror(src_dir: &Utf8Path, mirror_dir: &Utf8Path) -> io::Result<()> {
    let parent = mirror_dir
        .parent()
        .ok_or_else(|| io::Error::other(format!("`{mirror_dir}` has no parent")))?;
    fs::create_dir_all(parent)?;
    let staging = tempfile::Builder::new()
        .prefix(".stdlib-mirror")
        .tempdir_in(parent)?;
    let staging_dir = Utf8Path::from_path(staging.path())
        .ok_or_else(|| io::Error::other("non UTF-8 temporary directory"))?;

    mirror_dir_entries(src_dir, staging_dir)?;
    for entry in src_dir.read_dir_utf8()? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() && path.join(CargoConstants::MANIFEST_FILE).is_file() {
            let package_mirror = staging_dir.join(entry.file_name());
            fs::remove_file(&package_mirror)?;
            fs::create_dir(&package_mirror)?;
            mirror_dir_entries(path, &package_mirror)?;
        }
    }

    let staging_dir = staging.keep();
    match fs::rename(&staging_dir, mirror_dir) {
        Ok(()) => Ok(()),
        // Another sync created the mirror concurrently
        Err(_) if mirror_dir.is_dir() => fs::remove_dir_all(staging_dir),
        Err(error) => Err(error),
    }
}

/// Fills `mirror` with writable copies of the manifest and the lockfile of `dir` and with
/// symlinks to all other entries.
fn mirror_dir_entries(dir: &Utf8Path, mirror: &Utf8Path) -> io::Result<()> {
    for entry in dir.read_dir_utf8()? {
        let entry = entry?;
        let target = mirror.join(entry.file_name());
        if matches!(entry.file_name(), CargoConstants::MANIFEST_FILE | LOCK_FILE) {
            fs::copy(entry.path(), &target)?;
            let mut permissions = fs::metadata(&target)?.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            permissions.set_readonly(false);
            fs::set_permissions(&target, permissions)?;
        } else {
            symlink(entry.path(), &target)?;
        }
    }
    Ok(())
}

#[cfg(unix)]
fn symlink(original: &Utf8Path, link: &Utf8Path) -> io::Result<()> {
    std::os::unix::fs::symlink(original, link)
}

#[cfg(windows)]
fn symlink(original: &Utf8Path, link: &Utf8Path) -> io::Result<()> {
    if original.is_dir() {
        std::os::windows::fs::symlink_dir(original, link)
    } else {
        std::os::windows::fs::symlink_file(original, link)
    }
}

#[cfg(not(any(unix, windows)))]
fn symlink(_original: &Utf8Path, _link: &Utf8Path) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "symlinks are not supported",
    ))
}

#[cfg(all(test, unix))]
pub(crate) mod tests {
    use std::os::unix::fs::PermissionsExt;

    use walkdir::WalkDir;

    use super::*;

    /// Makes `dir` read-only recursively like `chmod -R a-w`, restoring the permissions on
    /// drop so that the temporary directory can be removed.
    pub(crate) struct ReadOnly(pub(crate) Utf8PathBuf);

    impl ReadOnly {
        pub(crate) fn new(dir: &Utf8Path) -> ReadOnly {
            set_mode(dir, |mode| mode & !0o222);
            ReadOnly(dir.to_owned())
        }
    }

    impl Drop for ReadOnly {
        fn drop(&mut self) {
            set_mode(&self.0, |mode| mode | 0o200);
        }
    }

    fn set_mode(dir: &Utf8Path, mode: impl Fn(u32) -> u32) {
        for entry in WalkDir::new(dir).follow_links(false) {
            let entry = entry.unwrap();
            if entry.path_is_symlink() {
                continue;
            }
            let permissions = entry.metadata().unwrap().permissions();
            fs::set_permissions(
                entry.path(),
                fs::Permissions::from_mode(mode(permissions.mode())),
            )
            .unwrap();
        }
    }

    fn write(path: &Utf8Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    #[test]
    fn writable_sources_are_used_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let root = Utf8Path::from_path(dir.path())
            .unwrap()
            .canonicalize_utf8()
            .unwrap();
        let src_dir = root.join("library");
        write(&src_dir.join("test/Cargo.toml"), "");
        let sources = StdlibSources::prepare(
            &src_dir,
            &src_dir.join("test"),
            Some(&root.join("m")),
            false,
        )
        .unwrap();
        assert!(!sources.is_mirrored());
        assert!(!sources.has_vendored_dependencies);
        assert_eq!(
            sources.cargo_path(&src_dir.join("test")),
            src_dir.join("test")
        );
        assert!(!root.join("m").exists());
    }

    #[test]
    fn read_only_sources_are_mirrored() {
        let dir = tempfile::tempdir().unwrap();
        let root = Utf8Path::from_path(dir.path())
            .unwrap()
            .canonicalize_utf8()
            .unwrap();
        let src_dir = root.join("sysroot/library");
        write(&src_dir.join("Cargo.toml"), "[workspace]\n");
        write(
            &src_dir.join("test/Cargo.toml"),
            "[package]\nname = \"test\"\n",
        );
        write(&src_dir.join("test/src/lib.rs"), "");
        write(
            &src_dir.join("core/Cargo.toml"),
            "[package]\nname = \"core\"\n",
        );
        write(&src_dir.join("core/src/lib.rs"), "");
        write(&src_dir.join("stdarch/crates/core_arch/src/lib.rs"), "");
        let test_dir = src_dir.join("test");
        let _read_only = ReadOnly::new(&root.join("sysroot"));
        if is_writable(&src_dir) {
            // Permissions don't apply to root
            return;
        }

        let mirror = root.join("cache/src");
        let sources = StdlibSources::prepare(&src_dir, &test_dir, Some(&mirror), false).unwrap();
        assert!(sources.is_mirrored());
        let mirrored_test = sources.cargo_path(&test_dir);
        assert_eq!(mirrored_test, mirror.join("test"));
        assert!(!mirrored_test.is_symlink());
        assert!(is_writable(&mirrored_test));
        assert!(is_writable(&mirror));
        assert!(mirror.join("test/src").is_symlink());
        assert!(mirror.join("test/src/lib.rs").is_file());
        assert!(mirror.join("stdarch").is_symlink());
        assert_eq!(
            fs::read_to_string(mirror.join("Cargo.toml")).unwrap(),
            "[workspace]\n"
        );
        assert!(
            !fs::metadata(mirror.join("core/Cargo.toml"))
                .unwrap()
                .permissions()
                .readonly()
        );
        assert_eq!(
            sources.real_path(mirror.join("core/src/lib.rs").as_str()),
            src_dir.join("core/src/lib.rs")
        );
        assert_eq!(sources.real_path("/elsewhere/lib.rs"), "/elsewhere/lib.rs");

        fs::write(mirror.join("Cargo.lock"), "stale").unwrap();
        let reused = StdlibSources::prepare(&src_dir, &test_dir, Some(&mirror), false).unwrap();
        assert_eq!(reused, sources);
        assert!(mirror.join("Cargo.lock").exists());
        StdlibSources::prepare(&src_dir, &test_dir, Some(&mirror), true).unwrap();
        assert!(!mirror.join("Cargo.lock").exists());

        let in_place = StdlibSources::prepare(&src_dir, &test_dir, None, false).unwrap();
        assert!(!in_place.is_mirrored());
    }

    #[test]
    fn vendored_dependencies() {
        let dir = tempfile::tempdir().unwrap();
        let root = Utf8Path::from_path(dir.path())
            .unwrap()
            .canonicalize_utf8()
            .unwrap();
        write(&root.join("Cargo.lock"), "");
        write(&root.join("test/Cargo.toml"), "");
        write(&root.join("vendor/cfg-if-1.0.0/Cargo.toml"), "");
        assert!(!has_vendored_dependencies(&root));
        write(
            &root.join(".cargo/config.toml"),
            "[source.crates-io]\nreplace-with = \"vendored-sources\"\n",
        );
        assert!(has_vendored_dependencies(&root));

        let _read_only = ReadOnly::new(&root);
        let sources =
            StdlibSources::prepare(&root, &root.join("test"), Some(&root.join("m")), false)
                .unwrap();
        assert!(sources.has_vendored_dependencies);
        assert!(!sources.is_mirrored());
    }
}
