//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/hints/codeVision/RsReferenceCodeVisionProvider.kt

use rover_core::psi::element::{AnyRsElement, PsiNode, RsFileNode};
use rover_db::RoverDb;

/// Shows the number of usages of declarations above them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RsReferenceCodeVisionProvider {
    /// The `org.rust.code.vision.usage` registry key.
    pub usage_enabled: bool,
    /// The `org.rust.code.vision.usage.slow` registry key: whether to also show usages of
    /// elements whose search can be arbitrarily slow.
    pub usage_slow_enabled: bool,
}

impl Default for RsReferenceCodeVisionProvider {
    fn default() -> RsReferenceCodeVisionProvider {
        RsReferenceCodeVisionProvider {
            usage_enabled: true,
            usage_slow_enabled: false,
        }
    }
}

impl RsReferenceCodeVisionProvider {
    pub const ID: &'static str = "rust.references";

    pub fn id(&self) -> &'static str {
        Self::ID
    }

    /// The ids of the providers this one is ordered relative to.
    pub fn relative_orderings(&self) -> Vec<&'static str> {
        Vec::new()
    }

    pub fn accepts_file(&self, file: &AnyRsElement) -> bool {
        matches!(file, AnyRsElement::File(_))
    }

    pub fn accepts_element(&self, db: &RoverDb, element: &AnyRsElement) -> bool {
        todo!()
    }

    pub fn get_hint(
        &self,
        db: &RoverDb,
        element: &AnyRsElement,
        file: &PsiNode<RsFileNode>,
    ) -> Option<String> {
        todo!()
    }
}
