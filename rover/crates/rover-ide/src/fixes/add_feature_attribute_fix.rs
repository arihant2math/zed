//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddFeatureAttributeFix.kt

use rover_base::bundle::RsBundle;
use rover_syntax::red::SyntaxElement;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Adds `#![feature(<feature_name>)]` to the crate root.
#[derive(Debug, Clone)]
pub struct AddFeatureAttributeFix {
    feature_name: String,
    element: SyntaxElement,
}

impl AddFeatureAttributeFix {
    pub fn new(feature_name: String, element: SyntaxElement) -> AddFeatureAttributeFix {
        AddFeatureAttributeFix {
            feature_name,
            element,
        }
    }

    /// Adds `#![feature(<feature_name>)]` to the crate root of `context`, after its last
    /// `feature` attribute or at the start of the file.
    pub fn add_feature_attribute(
        ctx: &mut ActionContext<'_>,
        context: &SyntaxElement,
        feature_name: &str,
    ) {
        todo!()
    }
}

impl RsQuickFixBase for AddFeatureAttributeFix {
    type Element = SyntaxElement;

    fn element(&self) -> &SyntaxElement {
        &self.element
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.add.feature.attribute", &[])
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.add.feature", &[&self.feature_name])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &SyntaxElement) {
        AddFeatureAttributeFix::add_feature_attribute(ctx, element, &self.feature_name);
    }
}
