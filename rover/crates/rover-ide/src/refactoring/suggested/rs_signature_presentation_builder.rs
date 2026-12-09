//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/suggested/RsSignaturePresentationBuilder.kt

use crate::framework::suggested_refactoring::{
    Signature, SignaturePresentationBuilder, TextFragment,
};
use crate::refactoring::suggested::RsSignatureAdditionalData;

#[derive(Debug, Clone)]
pub struct RsSignaturePresentationBuilder {
    signature: Signature,
    other_signature: Signature,
    is_old_signature: bool,
    fragments: Vec<TextFragment>,
}

impl RsSignaturePresentationBuilder {
    pub fn new(
        signature: Signature,
        other_signature: Signature,
        is_old_signature: bool,
    ) -> RsSignaturePresentationBuilder {
        RsSignaturePresentationBuilder {
            signature,
            other_signature,
            is_old_signature,
            fragments: Vec::new(),
        }
    }
}

impl SignaturePresentationBuilder for RsSignaturePresentationBuilder {
    fn signature(&self) -> &Signature {
        &self.signature
    }

    fn other_signature(&self) -> &Signature {
        &self.other_signature
    }

    fn is_old_signature(&self) -> bool {
        self.is_old_signature
    }

    fn fragments(&self) -> &[TextFragment] {
        &self.fragments
    }

    fn fragments_mut(&mut self) -> &mut Vec<TextFragment> {
        &mut self.fragments
    }

    fn build_presentation(&mut self) {
        let Some(additional_data) = self
            .signature
            .additional_data
            .as_deref()
            .and_then(|data| data.as_any().downcast_ref::<RsSignatureAdditionalData>())
        else {
            return;
        };
        let is_function = additional_data.is_function;

        let name_fragment = self.leaf(&self.signature.name, Some(&self.other_signature.name));
        self.fragments.push(name_fragment);

        if is_function {
            let parameters = self.signature.parameters.clone();
            let presentation = self.clone();
            self.build_parameter_list(
                "(",
                ")",
                &parameters,
                &mut |fragments, parameter, corresponding_parameter| {
                    fragments.push(presentation.leaf(
                        &parameter.name,
                        Some(corresponding_parameter.map_or(&parameter.name, |it| &it.name)),
                    ));
                    fragments.push(TextFragment::leaf(": "));
                    fragments.push(presentation.leaf(
                        &parameter.type_,
                        Some(corresponding_parameter.map_or(&parameter.type_, |it| &it.type_)),
                    ));
                },
            );
        }
    }
}
