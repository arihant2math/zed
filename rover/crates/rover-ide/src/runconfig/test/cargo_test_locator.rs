//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/test/CargoTestLocator.kt

use std::sync::LazyLock;

use regex::Regex;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::ext::AnyRsQualifiedNamedElement;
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
        todo!()
    }

    fn get_location_psi_node(element: PsiNode<RsNode>, line_num: Option<u32>) -> PsiLocation {
        PsiLocation {
            element,
            line: line_num.map(|line| line.saturating_sub(1)),
        }
    }

    pub fn get_test_url(name: &str) -> String {
        todo!()
    }

    pub fn get_test_url_rs_qualified_named_element(
        db: &RoverDb,
        function: &AnyRsQualifiedNamedElement,
    ) -> String {
        todo!()
    }

    pub fn get_test_url_doc_test_context(db: &RoverDb, ctx: &DocTestContext) -> String {
        todo!()
    }

    fn to_qualified_name(path: &str) -> (String, Option<u32>) {
        todo!()
    }
}
