//! The TOML plugin's `TomlUnresolvedReferenceInspection`: unresolved file references in string
//! literals, with the messages of the platform's `FileReference`.

use std::sync::Arc;

use rover_db::RoverDb;
use rover_ide::framework::annotator::{
    LocalInspection, ProblemDescriptor, ProblemHighlightType, RsProblemsHolder,
};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::SyntaxElement;
use rover_syntax::toml_syntax::TomlLiteral;
use rover_toml::resolve::cargo_toml_file_reference_provider::CargoTomlFileReference;
use rover_toml::resolve::cargo_toml_reference_contributor::{
    CargoTomlReference, CargoTomlReferenceContributor,
};

#[derive(Debug, Clone, Copy, Default)]
pub struct TomlUnresolvedReferenceInspection;

impl LocalInspection for TomlUnresolvedReferenceInspection {
    fn short_name(&self) -> &'static str {
        "TomlUnresolvedReference"
    }

    fn display_name(&self) -> String {
        "Unresolved reference".to_owned()
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        let Some(literal) = element.as_node().cloned().and_then(TomlLiteral::cast) else {
            return;
        };
        let references: Vec<CargoTomlFileReference> =
            CargoTomlReferenceContributor::get_references(db, literal.syntax())
                .into_iter()
                .filter_map(|reference| match reference {
                    CargoTomlReference::File(reference) => Some(reference),
                    _ => None,
                })
                .collect();
        let start = literal.syntax().text_range().start();
        for (position, reference) in references.iter().enumerate() {
            if !reference.multi_resolve(db).is_empty() {
                continue;
            }
            let is_last = !references[position + 1..]
                .iter()
                .any(|next| Arc::ptr_eq(next.file_reference_set(), reference.file_reference_set()));
            holder.holder.register_problem(ProblemDescriptor::new(
                reference.range_in_element + start,
                unresolved_message(reference, is_last),
                ProblemHighlightType::LikeUnknownSymbol,
                Vec::new(),
            ));
        }
    }
}

/// `ProblemsHolder.unresolvedReferenceMessage` of a `FileReference`.
fn unresolved_message(reference: &CargoTomlFileReference, is_last: bool) -> String {
    let kind = if is_last { "file" } else { "directory" };
    format!("Cannot resolve {kind} '{}'", reference.text)
}
