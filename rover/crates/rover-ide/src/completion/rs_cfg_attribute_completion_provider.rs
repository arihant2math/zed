//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsCfgAttributeCompletionProvider.kt

use rover_base::text::TextSize;
use rover_core::lang_core::{DbPsiPattern, RsPsiPattern};
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsPath;
use rover_syntax::pattern::{ProcessingContext, psi_element_of, psi_element_of_kind};

use crate::completion::lookup_elements::LookupElementsInsertionContextExt;
use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, InsertionContext, LookupElement,
};

/// Completes the options and operators of `cfg` conditions, see also
/// `RsCfgFeatureCompletionProvider`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsCfgAttributeCompletionProvider;

impl CompletionProvider for RsCfgAttributeCompletionProvider {
    fn add_completion_variants(
        &self,
        _db: &RoverDb,
        _parameters: &CompletionParameters,
        _context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        for option in NAME_OPTIONS {
            result.add_element(LookupElement::create(*option));
        }

        for option in NAME_VALUE_OPTIONS {
            result.add_element(LookupElement::create(*option).with_insert_handler(
                |context: &mut InsertionContext<'_>, _: &LookupElement| {
                    let already_has_value = already_has_value(context);
                    if !already_has_value {
                        let offset = context.selection_end_offset();
                        insert_string(context, offset, " = \"\"");
                    }
                    context.editor.move_caret_relatively(4);
                },
            ));
        }

        for operator in OPERATORS {
            result.add_element(LookupElement::create(*operator).with_insert_handler(
                |context: &mut InsertionContext<'_>, _: &LookupElement| {
                    if !context.already_has_call_parens() {
                        let offset = context.selection_end_offset();
                        insert_string(context, offset, "()");
                    }
                    context.editor.move_caret_relatively(1);
                },
            ));
        }
    }
}

impl RsCompletionProvider for RsCfgAttributeCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        psi_element_of_kind(SyntaxKind::IDENTIFIER.raw())
            .with_parent(psi_element_of::<RsPath>().inside(RsPsiPattern::any_cfg_condition()))
            .into()
    }
}

fn insert_string(context: &mut InsertionContext<'_>, offset: TextSize, text: &str) {
    if let Err(error) = context.editor.insert_string(offset, text) {
        tracing::error!("failed to insert `{text}` after a completion item: {error:?}");
    }
}

const NAME_OPTIONS: &[&str] = &["unix", "windows", "test", "debug_assertions"];

const NAME_VALUE_OPTIONS: &[&str] = &[
    "target_arch",
    "target_endian",
    "target_env",
    "target_family",
    "target_feature",
    "target_os",
    "target_pointer_width",
    "target_vendor",
    "feature",
    "panic",
];

const OPERATORS: &[&str] = &["all", "any", "not"];

fn already_has_value(context: &InsertionContext<'_>) -> bool {
    context.next_char_is('=')
}
