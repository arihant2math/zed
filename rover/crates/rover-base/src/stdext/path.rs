//! Ported from intellij-rust: src/main/kotlin/org/rust/stdext/path.kt

use std::fs;
use std::io;
use std::path::Path;

pub trait PathExt {
    /// Deletes everything inside the directory, keeping the directory itself. Entries that
    /// cannot be deleted are skipped; failing to list a directory is an error.
    fn clean_directory(&self) -> io::Result<()>;
}

impl PathExt for Path {
    fn clean_directory(&self) -> io::Result<()> {
        for entry in fs::read_dir(self)? {
            let entry = entry?;
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                path.clean_directory()?;
                if let Err(error) = fs::remove_dir(&path) {
                    tracing::debug!("failed to delete {}: {error}", path.display());
                }
            } else if let Err(error) = fs::remove_file(&path) {
                tracing::debug!("failed to delete {}: {error}", path.display());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_directory_keeps_root() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("a/b")).unwrap();
        fs::write(dir.path().join("a/b/file.rs"), "").unwrap();
        fs::write(dir.path().join("top.rs"), "").unwrap();
        dir.path().clean_directory().unwrap();
        assert!(dir.path().is_dir());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
        assert!(dir.path().join("missing").clean_directory().is_err());
    }
}
