//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/hints/codeVision/RsImplementationsCodeVisionProvider.kt

use rover_core::psi::element::AnyRsElement;
use rover_db::RoverDb;

use crate::framework::NavigationTarget;
use crate::hints::code_vision::RsReferenceCodeVisionProvider;

/// Shows the number of implementations of traits and of overrides of trait items above them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct RsImplementationsCodeVisionProvider {
    /// The `org.rust.code.vision.implementation` registry key.
    pub implementation_enabled: bool,
}

impl RsImplementationsCodeVisionProvider {
    pub const ID: &'static str = "rust.inheritors";

    pub fn id(&self) -> &'static str {
        Self::ID
    }

    /// The ids of the providers this one is ordered after.
    pub fn relative_orderings(&self) -> Vec<&'static str> {
        vec![RsReferenceCodeVisionProvider::ID]
    }

    pub fn accepts_file(&self, file: &AnyRsElement) -> bool {
        matches!(file, AnyRsElement::File(_))
    }

    pub fn accepts_element(&self, db: &RoverDb, element: &AnyRsElement) -> bool {
        todo!()
    }

    pub fn get_hint(&self, db: &RoverDb, element: &AnyRsElement) -> Option<String> {
        todo!()
    }

    /// The targets to choose from when the hint is clicked.
    pub fn handle_click(&self, db: &RoverDb, element: &AnyRsElement) -> Vec<NavigationTarget> {
        todo!()
    }
}

fn get_implementations(db: &RoverDb, element: &AnyRsElement) -> Vec<AnyRsElement> {
    todo!()
}

fn count_implementations(db: &RoverDb, element: &AnyRsElement) -> usize {
    get_implementations(db, element).len()
}

/// The number of implementations of `element`, cached until the next structure modification.
fn implementation_count(db: &RoverDb, element: &AnyRsElement) -> usize {
    todo!()
}
