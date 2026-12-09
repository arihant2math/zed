//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/ExpandedMacroStorage.kt

use std::sync::Arc;

use rover_base::ids::FileId;
use rover_base::stdext::HashCode;
use rover_db::RoverDb;

use crate::macros::decl::DeclMacroExpander;
use crate::macros::macro_expansion_file_system::FsException;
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
        todo!()
    }

    fn load_range_map(&self, db: &RoverDb) -> Option<Arc<RangeMap>> {
        todo!()
    }

    fn extract_mix_hash_and_macro_storage_version(&self, db: &RoverDb) -> Option<(HashCode, i32)> {
        todo!()
    }
}
