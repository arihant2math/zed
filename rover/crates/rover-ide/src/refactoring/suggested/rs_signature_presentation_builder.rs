//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/suggested/RsSignaturePresentationBuilder.kt

use crate::framework::suggested_refactoring::{
    Signature, SignaturePresentationBuilder, TextFragment,
};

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
        todo!()
    }
}
