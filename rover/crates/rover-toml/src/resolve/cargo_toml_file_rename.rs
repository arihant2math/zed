use rover_base::ids::FileId;
use rover_base::vfs::VfsPath;
use rover_db::RoverDb;
use rover_ide::refactoring::{FileRenameReferenceUpdater, FileRenameReferenceUpdaterRegistration};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::text_edit::TextEdit;
use rover_syntax::toml_syntax::TomlLiteral;

use crate::resolve::cargo_toml_reference_contributor::{
    CargoTomlReference, CargoTomlReferenceContributor,
};
use crate::toml::util::UtilFileIdExt;

/// Keeps the paths of `Cargo.toml` files pointing to a file or a directory when it is renamed.
#[derive(Debug, Clone, Copy, Default)]
pub struct CargoTomlFileRenameUpdater;

inventory::submit!(FileRenameReferenceUpdaterRegistration(
    &CargoTomlFileRenameUpdater
));

impl FileRenameReferenceUpdater for CargoTomlFileRenameUpdater {
    fn edits_for_rename(
        &self,
        db: &RoverDb,
        from: &VfsPath,
        to: &VfsPath,
    ) -> Vec<(FileId, TextEdit)> {
        let new_name = to.name();
        db.files()
            .file_ids()
            .into_iter()
            .filter(|file_id| file_id.is_cargo_toml(db))
            .filter_map(|file_id| {
                let edit = rename_edit(db, file_id, from, new_name)?;
                Some((file_id, edit))
            })
            .collect()
    }
}

fn rename_edit(db: &RoverDb, file_id: FileId, from: &VfsPath, new_name: &str) -> Option<TextEdit> {
    let file = db.parse_toml_file(file_id)?;
    let mut builder = TextEdit::builder();
    let mut renamed = Vec::new();
    for literal in file.syntax().descendants().filter_map(TomlLiteral::cast) {
        let literal_start = literal.syntax().text_range().start();
        let is_basic_string = literal.syntax().text().starts_with('"');
        let replacement = if is_basic_string {
            new_name.replace('\\', "\\\\").replace('"', "\\\"")
        } else {
            new_name.to_owned()
        };
        for reference in CargoTomlReferenceContributor::get_references(db, literal.syntax()) {
            let CargoTomlReference::File(reference) = reference else {
                continue;
            };
            if matches!(reference.text.as_str(), "." | ".." | "/")
                || reference.resolve(db).as_ref() != Some(from)
            {
                continue;
            }
            let range = reference.range_in_element + literal_start;
            if !renamed.contains(&range) {
                renamed.push(range);
                builder.replace(range, replacement.clone());
            }
        }
    }
    builder.finish().ok().filter(|edit| !edit.is_empty())
}
