//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsKeywordCompletionProvider.kt

use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsFunction, RsTypeReference};
use rover_syntax::pattern::ProcessingContext;
use smol_str::SmolStr;

use crate::completion::lookup_elements::LookupElementsLookupElementExt;
use crate::completion::rs_lookup_element::KeywordKind;
use crate::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, InsertionContext, LookupElement,
};

/// Completes the given keywords, followed by a space or a `;` where needed.
#[derive(Debug, Clone)]
pub struct RsKeywordCompletionProvider {
    keywords: Vec<SmolStr>,
}

impl RsKeywordCompletionProvider {
    pub fn new(keywords: &[&str]) -> RsKeywordCompletionProvider {
        RsKeywordCompletionProvider {
            keywords: keywords.iter().copied().map(SmolStr::new).collect(),
        }
    }
}

impl CompletionProvider for RsKeywordCompletionProvider {
    fn add_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        _context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        for keyword in &self.keywords {
            let builder = LookupElement::create(keyword.clone()).bold();
            let builder = add_insertion_handler(db, keyword, builder, parameters);
            result.add_element(builder.to_keyword_element(KeywordKind::Keyword));
        }
    }
}

pub trait RsKeywordCompletionProviderExt {
    /// Inserts `suffix` after the completed item and moves the caret after it.
    fn add_suffix(&mut self, suffix: &str);
}

impl RsKeywordCompletionProviderExt for InsertionContext<'_> {
    fn add_suffix(&mut self, suffix: &str) {
        let offset = self.selection_end_offset();
        if let Err(error) = self.editor.insert_string(offset, suffix) {
            tracing::error!("failed to insert `{suffix}` after a keyword: {error:?}");
            return;
        }
        let shift = i64::try_from(suffix.len()).expect("invariant: the suffix is short");
        self.editor.move_caret_relatively(shift);
    }
}

const ALWAYS_NEEDS_SPACE: &[&str] = &[
    "as", "crate", "const", "async", "enum", "extern", "fn", "for", "impl", "let", "mod", "mut",
    "static", "struct", "trait", "type", "union", "unsafe", "use", "where",
];

fn add_insertion_handler(
    _db: &RoverDb,
    keyword: &str,
    builder: LookupElement,
    parameters: &CompletionParameters,
) -> LookupElement {
    let suffix = if ALWAYS_NEEDS_SPACE.contains(&keyword) {
        " "
    } else if keyword == "return" {
        let Some(function) = parameters
            .position
            .parent_ancestors()
            .find_map(RsFunction::cast)
        else {
            return builder;
        };
        let returns_unit = function.ret_type().is_none_or(|ret_type| {
            matches!(
                ret_type.type_reference(),
                Some(RsTypeReference::UnitType(_))
            )
        });
        if returns_unit { ";" } else { " " }
    } else {
        return builder;
    };

    builder.with_insert_handler(
        move |context: &mut InsertionContext<'_>, _: &LookupElement| context.add_suffix(suffix),
    )
}
