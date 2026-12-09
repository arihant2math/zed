//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/test/CargoTestLocator.kt

use std::sync::LazyLock;

use regex::Regex;
use rover_cargo::project::model::impl_::CargoProjectImplExt as _;
use rover_cargo::project::workspace::PackageOrigin;
use rover_core::psi::element::{FromPsiNode, PsiElement as _, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsQualifiedNamedElement, RsQualifiedNamedElementExt as _, RsReferenceElement as _,
};
use rover_core::psi::rs_file::RsFile;
use rover_core::stubs::index::RsNamedElementIndex;
use rover_db::RoverDb;
use rover_db::index::GlobalSearchScope;

use super::cargo_test_run_configuration_producer::DocTestContext;

const NAME_SEPARATOR: &str = "::";
const TEST_PROTOCOL: &str = "cargo:test";

static LINE_NUM_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(.*?)(#\d+)?$").expect("invariant: valid regex"));

/// The location of a test, IntelliJ's `PsiLocation`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PsiLocation {
    pub element: PsiNode<RsNode>,
    /// The 0-based line to navigate to instead of the element, if the test URL has one.
    pub line: Option<u32>,
}

/// Resolves the `cargo:test://` URLs of test tree nodes to source elements.
pub struct CargoTestLocator;

impl CargoTestLocator {
    pub fn get_location(
        db: &RoverDb,
        protocol: &str,
        path: &str,
        scope: &GlobalSearchScope,
    ) -> Vec<PsiLocation> {
        if protocol != TEST_PROTOCOL {
            return Vec::new();
        }
        let (qualified_name, line_num) = Self::to_qualified_name(path);

        // `RsQualifiedNamedElement.qualifiedName` starts with Cargo target name, so if the
        // `qualifiedName` doesn't contain the name separator, we are looking for a target with
        // the corresponding name
        if !qualified_name.contains(NAME_SEPARATOR) {
            let Some(projects) = db.cargo_projects() else {
                return Vec::new();
            };
            return projects
                .all_targets()
                .into_iter()
                .filter(|target| target.pkg().origin() == PackageOrigin::Workspace)
                .filter(|target| target.norm_name() == qualified_name)
                .filter_map(|target| {
                    let file_id = db.vfs().find_file(&target.crate_root())?.file_id();
                    RsFile::from_file_id(db, file_id)
                })
                .map(|file| Self::get_location_psi_node(file.psi(), line_num))
                .collect();
        }

        let name = qualified_name
            .rsplit_once(NAME_SEPARATOR)
            .map_or(qualified_name.as_str(), |(_, name)| name);
        let mut locations = Vec::new();
        for element in RsNamedElementIndex::find_elements_by_name(db, name, scope) {
            let source_element = match AnyRsQualifiedNamedElement::from_psi_node(element.psi()) {
                Some(AnyRsQualifiedNamedElement::ModDeclItem(item)) => item
                    .reference(db)
                    .and_then(|reference| reference.resolve(db))
                    .and_then(|resolved| RsFile::from_psi_node(resolved.psi()))
                    .map(|file| file.psi()),
                Some(element) => Some(element.psi()),
                None => None,
            };
            let Some(source_element) = source_element else {
                continue;
            };
            let Some(source) = AnyRsQualifiedNamedElement::from_psi_node(source_element.clone())
            else {
                continue;
            };
            if source.qualified_name(db).as_deref() == Some(qualified_name.as_str()) {
                locations.push(Self::get_location_psi_node(source_element, line_num));
            }
        }
        locations
    }

    fn get_location_psi_node(element: PsiNode<RsNode>, line_num: Option<u32>) -> PsiLocation {
        PsiLocation {
            element,
            line: line_num.map(|line| line.saturating_sub(1)),
        }
    }

    pub fn get_test_url(name: &str) -> String {
        let (qualified_name, line_num) = Self::to_qualified_name(name);
        let line = line_num.map(|line| format!("#{line}")).unwrap_or_default();
        format!("{TEST_PROTOCOL}://{qualified_name}{line}")
    }

    pub fn get_test_url_rs_qualified_named_element(
        db: &RoverDb,
        function: &AnyRsQualifiedNamedElement,
    ) -> String {
        Self::get_test_url(&function.qualified_name(db).unwrap_or_default())
    }

    pub fn get_test_url_doc_test_context(db: &RoverDb, ctx: &DocTestContext) -> String {
        let owner = ctx.owner.qualified_name(db).unwrap_or_default();
        Self::get_test_url(&format!("{owner}#{}", ctx.line_number))
    }

    fn to_qualified_name(path: &str) -> (String, Option<u32>) {
        let before_separator = path
            .split_once(NAME_SEPARATOR)
            .map_or(path, |(head, _)| head);
        let target_name = before_separator
            .rsplit_once('-')
            .map_or(before_separator, |(head, _)| head)
            .to_owned();
        if !path.contains(NAME_SEPARATOR) {
            return (target_name, None);
        }
        let Some(captures) = LINE_NUM_REGEX.captures(path) else {
            return (target_name, None);
        };
        let name = captures.get(1).map_or("", |group| group.as_str());
        let qualified_name = name
            .split_once(NAME_SEPARATOR)
            .map_or(name, |(_, tail)| tail);
        let line_num = captures
            .get(2)
            .and_then(|group| group.as_str()[1..].parse().ok());

        (
            format!("{target_name}{NAME_SEPARATOR}{qualified_name}"),
            line_num,
        )
    }
}
