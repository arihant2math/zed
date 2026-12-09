//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsBuildScriptCargoInstructionCompletionProvider.kt

use rover_base::user_data::Key;
use rover_core::lang_core::DbPsiPattern;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::ext::{RsElementExt, RsMacroCallExt};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsFormatMacroArg, RsFormatMacroArgument, RsLitExpr, RsMacroCall,
};
use rover_syntax::literal::{RsLitExprExt, RsLiteralKind, RsLiteralKindKind};
use rover_syntax::pattern::{ProcessingContext, psi_element_of_kind};

use crate::completion::lookup_elements::LookupElementsInsertionContextExt;
use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::completion::rs_keyword_completion_provider::RsKeywordCompletionProviderExt;
use crate::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, InsertionContext, LookupElement,
};

/// Completes the `cargo:` instructions printed by build scripts:
/// `println!("cargo:rerun-if-changed=...")`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsBuildScriptCargoInstructionCompletionProvider;

impl CompletionProvider for RsBuildScriptCargoInstructionCompletionProvider {
    fn add_completion_variants(
        &self,
        _db: &RoverDb,
        parameters: &CompletionParameters,
        context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        let Some(value_offsets) = context
            .get(&CARGO_INSTRUCTION_KEY)
            .and_then(|kind| kind.offsets())
            .and_then(|offsets| offsets.value)
        else {
            return;
        };
        let position = &parameters.position;
        let Some(caret_in_position) = parameters.offset.checked_sub(position.text_range().start())
        else {
            return;
        };
        let Some(current_text) = position
            .text()
            .get(usize::from(value_offsets.start())..usize::from(caret_in_position))
        else {
            return;
        };

        if let Some(instruction_prefix) = current_text.strip_prefix(CARGO_INSTRUCTION_PREFIX) {
            let lookup_elements = CARGO_INSTRUCTIONS.iter().map(|instruction| {
                LookupElement::create(*instruction).with_insert_handler(
                    |context: &mut InsertionContext<'_>, _: &LookupElement| {
                        if !context.next_char_is('=') {
                            context.add_suffix("=");
                        }
                    },
                )
            });
            result
                .with_prefix_matcher(instruction_prefix)
                .add_all_elements(lookup_elements);
        } else {
            result.add_element(LookupElement::create(CARGO_INSTRUCTION_PREFIX));
        }
    }
}

impl RsCompletionProvider for RsBuildScriptCargoInstructionCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        DbPsiPattern::new(
            psi_element_of_kind(SyntaxKind::STRING_LITERAL.raw())
                .or(psi_element_of_kind(SyntaxKind::RAW_STRING_LITERAL.raw())),
            "buildScriptCargoInstruction",
            |db, element, context| {
                let Some(literal_expr) = element.parent().and_then(RsLitExpr::cast) else {
                    return false;
                };
                let Some(kind) = literal_expr
                    .kind()
                    .filter(|kind| matches!(kind.kind, RsLiteralKindKind::String { .. }))
                else {
                    return false;
                };
                let Some(arg) = literal_expr
                    .syntax()
                    .parent()
                    .and_then(RsFormatMacroArg::cast)
                else {
                    return false;
                };
                let Some(arguments) = arg.syntax().parent().and_then(RsFormatMacroArgument::cast)
                else {
                    return false;
                };
                if arguments
                    .format_macro_arg_list()
                    .next()
                    .is_none_or(|first| first.syntax() != arg.syntax())
                {
                    return false;
                }
                let Some(macro_call) = arguments
                    .syntax()
                    .parent()
                    .and_then(|node| PsiNode::new(RsNode::from(node)).cast::<RsMacroCall>())
                else {
                    return false;
                };
                let macro_name = macro_call.macro_name(db);
                if macro_name != "print" && macro_name != "println" {
                    return false;
                }
                if !macro_call.containing_crate(db).kind().is_custom_build() {
                    return false;
                }
                context.put(&CARGO_INSTRUCTION_KEY, kind);
                true
            },
        )
    }
}

/// The string literal holding the instruction, saved by the pattern.
static CARGO_INSTRUCTION_KEY: Key<RsLiteralKind> = Key::new("CARGO_INSTRUCTION");

const CARGO_INSTRUCTION_PREFIX: &str = "cargo:";

const CARGO_INSTRUCTIONS: &[&str] = &[
    "rerun-if-changed",
    "rerun-if-env-changed",
    "rustc-link-arg",
    "rustc-link-arg-bin",
    "rustc-link-arg-bins",
    "rustc-link-arg-tests",
    "rustc-link-arg-examples",
    "rustc-link-arg-benches",
    "rustc-link-lib",
    "rustc-link-search",
    "rustc-flags",
    "rustc-cfg",
    "rustc-env",
    "rustc-cdylib-link-arg",
    "warning",
];
