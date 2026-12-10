use rover_base::ids::FileId;
use rover_base::text::TextSize;
use rover_base::vfs::VfsPath;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::resolve::ref_::{RsLitExprReference, RsLitExprReferenceContributor};
use rover_db::files::FileKind;
use rover_db::{GlobalSearchScope, RoverDb};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsLitExpr;
use rover_syntax::red::SyntaxNode;
use rover_syntax::text_edit::TextEdit;
use rover_syntax::token_type::RS_RAW_LITERALS;

/// Updates the references to a file or a directory in files the Rust rename refactoring knows
/// nothing about, like the paths in `Cargo.toml`.
pub trait FileRenameReferenceUpdater: Sync {
    /// The edits of the current texts of files that keep their references to `from` valid when
    /// it is renamed to `to`.
    fn edits_for_rename(
        &self,
        db: &RoverDb,
        from: &VfsPath,
        to: &VfsPath,
    ) -> Vec<(FileId, TextEdit)>;
}

/// The registration of a [`FileRenameReferenceUpdater`], made with `inventory::submit!`.
pub struct FileRenameReferenceUpdaterRegistration(pub &'static dyn FileRenameReferenceUpdater);

inventory::collect!(FileRenameReferenceUpdaterRegistration);

/// The edits of all registered updaters for the renaming of `from` to `to`.
pub fn file_rename_reference_edits(
    db: &RoverDb,
    from: &VfsPath,
    to: &VfsPath,
) -> Vec<(FileId, TextEdit)> {
    inventory::iter::<FileRenameReferenceUpdaterRegistration>()
        .flat_map(|registration| registration.0.edits_for_rename(db, from, to))
        .collect()
}

/// Keeps the file paths in Rust string literals (`include!` arguments, `#[path]` attributes and
/// `AsRef<Path>` arguments) pointing to a file or a directory when it is renamed.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsLiteralFileRenameUpdater;

inventory::submit!(FileRenameReferenceUpdaterRegistration(
    &RsLiteralFileRenameUpdater
));

impl FileRenameReferenceUpdater for RsLiteralFileRenameUpdater {
    fn edits_for_rename(
        &self,
        db: &RoverDb,
        from: &VfsPath,
        to: &VfsPath,
    ) -> Vec<(FileId, TextEdit)> {
        let old_name = from.name();
        if old_name.is_empty() {
            return Vec::new();
        }
        db.files()
            .file_ids()
            .into_iter()
            .filter(|&file_id| {
                db.file_data(file_id).is_some_and(|data| {
                    data.kind() == FileKind::Rust
                        && GlobalSearchScope::Project.contains(file_id, data.source_root())
                })
            })
            .filter_map(|file_id| {
                let edit = literal_rename_edit(db, file_id, from, old_name, to.name())?;
                Some((file_id, edit))
            })
            .collect()
    }
}

fn literal_rename_edit(
    db: &RoverDb,
    file_id: FileId,
    from: &VfsPath,
    old_name: &str,
    new_name: &str,
) -> Option<TextEdit> {
    let root = db.rust_syntax(file_id)?;
    let text = root.text();
    let mut literals: Vec<SyntaxNode> = Vec::new();
    for (index, _) in text.match_indices(old_name) {
        let offset = root.text_range().start() + TextSize::new(index as u32);
        let Some(literal) = root
            .token_at_offset(offset)
            .right_biased()
            .and_then(|token| token.parent())
            .filter(|parent| RsLitExpr::can_cast(parent.kind()))
        else {
            continue;
        };
        if !literals.contains(&literal) {
            literals.push(literal);
        }
    }

    let mut builder = TextEdit::builder();
    let mut renamed = Vec::new();
    for literal in literals {
        let is_raw = literal
            .first_token()
            .is_some_and(|token| RS_RAW_LITERALS.contains(token.kind()));
        let replacement = if is_raw {
            new_name.to_owned()
        } else {
            new_name.replace('\\', "\\\\").replace('"', "\\\"")
        };
        let literal_start = literal.text_range().start();
        let Some(literal) = PsiNode::new(RsNode::from(literal)).cast::<RsLitExpr>() else {
            continue;
        };
        for reference in RsLitExprReferenceContributor::get_references(db, &literal) {
            let RsLitExprReference::File(reference) = reference else {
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
