//! Inlay hints showing the values `key.workspace = true` inherits: the version requirements of
//! dependencies and the values of package keys defined by the manifest of the workspace root.

use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_ide::framework::{InlayHint, InlayHintKind, InlayHintPresentation, NavigationTarget};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::toml_syntax::TomlFile;

use crate::toml::workspace_inheritance::{WorkspaceInheritance, workspace_inheritances};

#[derive(Debug, Clone, Copy, Default)]
pub struct CargoTomlWorkspaceInlayHintsProvider;

impl CargoTomlWorkspaceInlayHintsProvider {
    /// The hints of the inherited values in `file`, of the key-values intersecting `range` if
    /// it is given.
    pub fn collect_hints(
        &self,
        db: &RoverDb,
        file: &TomlFile,
        range: Option<TextRange>,
    ) -> Vec<InlayHint> {
        workspace_inheritances(file)
            .into_iter()
            .filter(WorkspaceInheritance::is_enabled)
            .filter(|inheritance| {
                range.is_none_or(|range| {
                    inheritance
                        .key_value
                        .syntax()
                        .text_range()
                        .intersects(range)
                })
            })
            .filter_map(|inheritance| hint(db, &inheritance))
            .collect()
    }
}

fn hint(db: &RoverDb, inheritance: &WorkspaceInheritance) -> Option<InlayHint> {
    let text = inheritance.resolved_value_text(db)?;
    let mut presentation = InlayHintPresentation::text(text);
    if let Some(entry) = inheritance.resolve(db)
        && let Some(file_id) = entry.segment.syntax().file_id()
    {
        let mut target = NavigationTarget::new(
            file_id,
            entry.segment.syntax().text_range(),
            entry.segment.name().unwrap_or_default(),
        );
        target.focus_range = Some(entry.segment.syntax().text_range());
        presentation = InlayHintPresentation::Navigable {
            target: Box::new(target),
            inner: Box::new(presentation),
        };
    }
    Some(InlayHint {
        offset: inheritance.key_value.syntax().text_range().end(),
        kind: InlayHintKind::Other,
        presentation,
        padding_left: true,
        padding_right: false,
        relates_to_preceding_text: true,
    })
}
