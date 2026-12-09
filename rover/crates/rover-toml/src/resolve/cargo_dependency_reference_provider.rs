//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/resolve/CargoDependencyReferenceProvider.kt

use rover_base::text::TextRange;
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_ide::framework::completion::LookupElement;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::SyntaxNode;
use rover_syntax::toml_syntax::TomlKeySegment;

/// Provides a reference to the library crate root of a dependency named by a key segment.
#[derive(Debug, Clone, Copy, Default)]
pub struct CargoDependencyReferenceProvider;

impl CargoDependencyReferenceProvider {
    pub fn get_references_by_element(
        &self,
        element: &SyntaxNode,
    ) -> Vec<CargoDependencyReferenceImpl> {
        match TomlKeySegment::cast(element.clone()) {
            Some(key) => vec![CargoDependencyReferenceImpl::new(key)],
            None => Vec::new(),
        }
    }
}

/// A reference from the name of a dependency to the root file of its library target.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CargoDependencyReferenceImpl {
    element: TomlKeySegment,
}

impl CargoDependencyReferenceImpl {
    pub fn new(key: TomlKeySegment) -> CargoDependencyReferenceImpl {
        CargoDependencyReferenceImpl { element: key }
    }

    pub fn element(&self) -> &TomlKeySegment {
        &self.element
    }

    pub fn resolve(&self, db: &RoverDb) -> Option<RsFile> {
        let file = db.file_path(self.element.syntax().file_id()?)?;
        let cargo_project = db.cargo_projects()?.find_project_for_file(&file)?;
        let crate_root = cargo_project
            .workspace()?
            .find_package_by_name(&self.element.syntax().text(), None)?
            .lib_target()?
            .crate_root();
        let crate_root = db.vfs().find_file(&crate_root)?;
        RsFile::from_file_id(db, crate_root.file_id())
    }

    pub fn variants(&self) -> Vec<LookupElement> {
        Vec::new()
    }

    pub fn calculate_default_range_in_element(&self) -> TextRange {
        TextRange::up_to(self.element.syntax().text_range().len())
    }

    pub fn range_in_element(&self) -> TextRange {
        self.calculate_default_range_in_element()
    }
}
