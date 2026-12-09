//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/presentation/Utils.kt

use rover_base::colors::RsColor;
use rover_base::icons::RsIcon;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsImplItem;

use crate::psi::element::{PsiNode, RsElement};
use crate::psi::ext::RsDocAndAttributeOwner;

/// How an element is shown in navigation popups and the structure view, IntelliJ's
/// `PresentationData`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PresentationData {
    pub presentable_text: Option<String>,
    pub location_string: Option<String>,
    pub icon: Option<RsIcon>,
    pub text_attributes: Option<RsColor>,
}

impl PresentationData {
    pub fn new(
        presentable_text: Option<String>,
        location_string: Option<String>,
        icon: Option<RsIcon>,
        text_attributes: Option<RsColor>,
    ) -> PresentationData {
        PresentationData {
            presentable_text,
            location_string,
            icon,
            text_attributes,
        }
    }
}

/// The presentation of an element in navigation lists: its name and the module it lives in.
pub fn get_presentation(db: &RoverDb, psi: &(impl RsElement + ?Sized)) -> PresentationData {
    todo!()
}

/// The presentation of an element in the structure view: its name followed by its signature.
pub fn get_presentation_for_structure(
    db: &RoverDb,
    psi: &(impl RsElement + ?Sized),
) -> PresentationData {
    todo!()
}

fn presentable_name(db: &RoverDb, psi: &(impl RsElement + ?Sized)) -> Option<String> {
    todo!()
}

fn type_parameter_bounds(db: &RoverDb, impl_: &PsiNode<RsImplItem>) -> String {
    todo!()
}

pub trait UtilsExt {
    /// The qualified name of the element if it has one, falling back to its module name or plain
    /// name.
    fn presentable_qualified_name(&self, db: &RoverDb) -> Option<String>;
}

impl<T: RsDocAndAttributeOwner + ?Sized> UtilsExt for T {
    fn presentable_qualified_name(&self, db: &RoverDb) -> Option<String> {
        todo!()
    }
}
