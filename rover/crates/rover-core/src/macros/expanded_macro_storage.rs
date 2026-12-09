//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/ExpandedMacroStorage.kt

use std::sync::Arc;

use rover_base::ids::FileId;
use rover_base::stdext::HashCode;
use rover_db::RoverDb;

use crate::macros::decl::DeclMacroExpander;
use crate::macros::macro_expansion_file_system::{FsException, MacroExpansionFileSystem};
use crate::macros::proc::ProcMacroExpander;
use crate::macros::range_map::RangeMap;

const RANGE_MAP_ATTRIBUTE_VERSION: i32 = 2;

/// The version of the macro expansion storage, a part of the names of expansion files
/// (`<mix_hash>_<order>_<version>.rs`). Expansion files of other versions are ignored.
pub const MACRO_STORAGE_VERSION: i32 = 1 // self version
    + DeclMacroExpander::EXPANDER_VERSION
    + ProcMacroExpander::EXPANDER_VERSION
    + RANGE_MAP_ATTRIBUTE_VERSION;

/// Access to the [`RangeMap`] attribute and to the name of macro expansion files.
pub trait ExpandedMacroStorageExt {
    /// Stores `ranges` as the range map of the expansion file.
    fn write_range_map(&self, db: &RoverDb, ranges: RangeMap) -> Result<(), FsException>;

    /// The range map of the expansion file, `None` if the file is not an expansion file or has
    /// no range map.
    fn load_range_map(&self, db: &RoverDb) -> Option<Arc<RangeMap>>;

    /// The mixed hash and the macro storage version from the name of the expansion file
    /// `<mix_hash>_<order>_<version>.rs`. The version is `-1` if it can't be parsed.
    fn extract_mix_hash_and_macro_storage_version(&self, db: &RoverDb) -> Option<(HashCode, i32)>;
}

impl ExpandedMacroStorageExt for FileId {
    fn write_range_map(&self, db: &RoverDb, ranges: RangeMap) -> Result<(), FsException> {
        let path = expansion_path(db, *self)
            .ok_or_else(|| FsException::ItemNotFound(format!("{self:?}")))?;
        MacroExpansionFileSystem::get_instance(db).write_range_map(&path, Some(Arc::new(ranges)))
    }

    fn load_range_map(&self, db: &RoverDb) -> Option<Arc<RangeMap>> {
        let path = expansion_path(db, *self)?;
        MacroExpansionFileSystem::get_instance(db).range_map(&path)
    }

    fn extract_mix_hash_and_macro_storage_version(&self, db: &RoverDb) -> Option<(HashCode, i32)> {
        let path = db.file_path(*self)?;
        parse_expansion_file_name(path.name())
    }
}

pub(crate) fn parse_expansion_file_name(name: &str) -> Option<(HashCode, i32)> {
    let first_underscore = name.find('_')?;
    let last_underscore = first_underscore + 1 + name[first_underscore + 1..].find('_')?;
    let mix_hash = HashCode::from_hex_string(&name[..first_underscore])?;
    let version = name
        .len()
        .checked_sub(".rs".len())
        .and_then(|end| name.get(last_underscore + 1..end))
        .and_then(|version| version.parse().ok())
        .unwrap_or(-1);
    Some((mix_hash, version))
}

fn expansion_path(db: &RoverDb, file: FileId) -> Option<String> {
    let path = db.file_path(file)?;
    path.is_macro().then(|| path.as_str().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_expansion_file_name() {
        let hash = HashCode::compute("a");
        let name = format!("{}_3_{MACRO_STORAGE_VERSION}.rs", hash);
        assert_eq!(
            parse_expansion_file_name(&name),
            Some((hash, MACRO_STORAGE_VERSION))
        );
        let name = format!("{}_3_x.rs", hash);
        assert_eq!(parse_expansion_file_name(&name), Some((hash, -1)));
        assert_eq!(parse_expansion_file_name("foo.rs"), None);
    }
}
