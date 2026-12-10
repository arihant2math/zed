//! References from inherited keys of a member `Cargo.toml` to their definitions in the
//! manifest of the workspace root.

use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::SyntaxNode;
use rover_syntax::toml_syntax::{TomlKeySegment, TomlKeyValue};

use crate::toml::workspace_inheritance::WorkspaceInheritance;

/// Provides references on the `workspace` key of `key.workspace = true` and on the name of an
/// inherited dependency or package key.
#[derive(Debug, Clone, Copy, Default)]
pub struct CargoTomlWorkspaceReferenceProvider;

impl CargoTomlWorkspaceReferenceProvider {
    /// The reference of the `workspace` key segment `element`.
    pub fn get_workspace_key_references(
        &self,
        element: &SyntaxNode,
    ) -> Vec<CargoTomlWorkspaceReference> {
        let Some(segment) = TomlKeySegment::cast(element.clone()) else {
            return Vec::new();
        };
        inheritances_around(&segment)
            .into_iter()
            .filter(|inheritance| inheritance.workspace_key == segment)
            .map(|inheritance| CargoTomlWorkspaceReference::new(segment.clone(), inheritance))
            .collect()
    }

    /// The reference of the key segment `element` naming an inherited item.
    pub fn get_inherited_name_references(
        &self,
        element: &SyntaxNode,
    ) -> Vec<CargoTomlWorkspaceReference> {
        let Some(segment) = TomlKeySegment::cast(element.clone()) else {
            return Vec::new();
        };
        inheritances_around(&segment)
            .into_iter()
            .filter(|inheritance| {
                inheritance.workspace_key != segment
                    && inheritance.name_segment().as_ref() == Some(&segment)
            })
            .map(|inheritance| CargoTomlWorkspaceReference::new(segment.clone(), inheritance))
            .collect()
    }
}

/// The `workspace = true` key-values a key segment can be part of or name: the key-value of the
/// segment, the entries of its inline table value, or the entries of the table it is the
/// header of.
fn inheritances_around(segment: &TomlKeySegment) -> Vec<WorkspaceInheritance> {
    let Some(owner) = segment.syntax().parent().and_then(|key| key.parent()) else {
        return Vec::new();
    };
    let candidates: Vec<TomlKeyValue> = if let Some(key_value) = TomlKeyValue::cast(owner.clone()) {
        let nested = key_value
            .value()
            .into_iter()
            .flat_map(|value| value.syntax().children().filter_map(TomlKeyValue::cast));
        std::iter::once(key_value.clone()).chain(nested).collect()
    } else {
        owner
            .parent()
            .into_iter()
            .flat_map(|table| table.children().filter_map(TomlKeyValue::cast))
            .collect()
    };
    candidates
        .iter()
        .filter_map(WorkspaceInheritance::of_key_value)
        .filter(WorkspaceInheritance::is_enabled)
        .collect()
}

/// A reference to the definition of an inherited item in the manifest of the workspace root.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CargoTomlWorkspaceReference {
    element: TomlKeySegment,
    inheritance: WorkspaceInheritance,
}

impl CargoTomlWorkspaceReference {
    pub fn new(
        element: TomlKeySegment,
        inheritance: WorkspaceInheritance,
    ) -> CargoTomlWorkspaceReference {
        CargoTomlWorkspaceReference {
            element,
            inheritance,
        }
    }

    pub fn element(&self) -> &TomlKeySegment {
        &self.element
    }

    pub fn inheritance(&self) -> &WorkspaceInheritance {
        &self.inheritance
    }

    /// The key segment defining the inherited item in the manifest of the workspace root.
    pub fn resolve(&self, db: &RoverDb) -> Option<TomlKeySegment> {
        self.inheritance
            .resolve(db)
            .map(|entry| entry.segment)
            .filter(|segment| *segment != self.element)
    }

    pub fn range_in_element(&self) -> TextRange {
        TextRange::up_to(self.element.syntax().text_range().len())
    }
}
