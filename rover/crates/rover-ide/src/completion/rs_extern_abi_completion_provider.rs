//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsExternAbiCompletionProvider.kt

use rover_core::lang_core::{DbPsiPattern, FeatureAvailability};
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::utils::rs_diagnostic::SUPPORTED_CALLING_CONVENTIONS;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsExternAbi;
use rover_syntax::pattern::{ProcessingContext, psi_element_of, psi_element_of_kind};
use rover_syntax::red::SyntaxElement;

use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::fixes::add_feature_attribute_fix::AddFeatureAttributeFix;
use crate::framework::action::ActionContext;
use crate::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, InsertionContext, LookupElement,
};

/// Completes the calling conventions in `extern "..."`, adding the feature attribute a
/// convention requires on insertion.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsExternAbiCompletionProvider;

impl CompletionProvider for RsExternAbiCompletionProvider {
    fn add_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        _context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        let file = PsiNode::new(RsNode::from(parameters.original_file.clone()));
        let mut lookups = Vec::new();
        for (&convention_name, &compiler_feature) in SUPPORTED_CALLING_CONVENTIONS.iter() {
            let availability = compiler_feature.map_or(FeatureAvailability::Available, |it| {
                it.availability(db, &file)
            });
            if !matches!(
                availability,
                FeatureAvailability::Available | FeatureAvailability::CanBeAdded
            ) {
                continue;
            }
            let mut builder = LookupElement::create(convention_name);
            if let Some(compiler_feature) = compiler_feature {
                let file = file.clone();
                let original_file = SyntaxElement::Node(parameters.original_file.clone());
                builder = builder.with_insert_handler(
                    move |context: &mut InsertionContext<'_>, _: &LookupElement| {
                        let db = context.db;
                        if compiler_feature.availability(db, &file)
                            != FeatureAvailability::CanBeAdded
                        {
                            return;
                        }
                        let mut ctx = ActionContext::new(db).with_editor(&mut *context.editor);
                        AddFeatureAttributeFix::add_feature_attribute(
                            &mut ctx,
                            &original_file,
                            &compiler_feature.name,
                        );
                        if let Err(error) = ctx.commit() {
                            tracing::error!("failed to add the feature attribute: {error:?}");
                        }
                    },
                );
            }
            lookups.push(builder);
        }
        result.add_all_elements(lookups);
    }
}

impl RsCompletionProvider for RsExternAbiCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        psi_element_of_kind(SyntaxKind::STRING_LITERAL.raw())
            .or(psi_element_of_kind(SyntaxKind::RAW_STRING_LITERAL.raw()))
            .with_super_parent(2, psi_element_of::<RsExternAbi>())
            .into()
    }
}
