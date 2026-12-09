//! `HighlightUsagesHandler.invoke`: the highlighting of the usages of the element at the caret
//! by the first `highlightUsagesHandlerFactory` with a handler, of the usages of the symbol at
//! the caret, or of the word at the caret.

use rover_base::text::{TextRange, TextSize};
use rover_core::macros::name_identifier;
use rover_core::psi::element::{AnyRsElement, PsiElement};
use rover_core::psi::ext::RsElementExt;
use rover_core::psi::rs_file::RsFileBase;
use rover_db::{GlobalSearchScope, RoverDb};
use rover_ide::framework::{Editor, find_element_at};
use rover_ide::highlight::{
    HighlightUsagesHandler, HighlightUsagesHandlerFactory, RsHighlightAwaitHandlerFactory,
    RsHighlightExitPointsHandlerFactory,
};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::red::SyntaxNode;
use rover_test_harness::hooks::HookResult;

use super::resolve::{adjust_offset, find_target_element, rust_root};

const FACTORIES: [&dyn HighlightUsagesHandlerFactory; 2] = [
    &RsHighlightExitPointsHandlerFactory,
    &RsHighlightAwaitHandlerFactory,
];

pub fn highlight_usages(db: &RoverDb, editor: &Editor) -> HookResult<Vec<TextRange>> {
    if let Some(selection) = editor.selection_range() {
        return Ok(vec![selection]);
    }
    let root = rust_root(db, editor.file_id())?;
    if let Some(handler) = custom_handler(db, editor, &root) {
        let targets = handler.select_targets(handler.targets());
        return Ok(handler.compute_usages(db, &targets));
    }
    if let Some(target) = find_target_element(db, editor) {
        return Ok(symbol_usage_ranges(db, editor, &target));
    }
    Ok(word_at_caret(editor, &root).into_iter().collect())
}

/// `HighlightUsagesHandlerFactoryBase.createHighlightUsagesHandler` of each factory for the
/// leaf at the adjusted caret offset.
fn custom_handler(
    db: &RoverDb,
    editor: &Editor,
    root: &SyntaxNode,
) -> Option<Box<dyn HighlightUsagesHandler>> {
    let file = RsFileBase::from_root(root)?;
    let offset = adjust_offset(editor.text(), editor.caret_offset());
    let target = find_element_at(root, offset)?;
    FACTORIES
        .iter()
        .find_map(|factory| factory.create_highlight_usages_handler(db, editor, &file, &target))
}

/// The references to `target` in the file of `editor` and the name identifier of `target`
/// if it is declared there.
fn symbol_usage_ranges(db: &RoverDb, editor: &Editor, target: &AnyRsElement) -> Vec<TextRange> {
    let file = editor.file_id();
    let scope = GlobalSearchScope::files([file]);
    let mut ranges: Vec<TextRange> = target
        .search_references(db, Some(scope))
        .into_iter()
        .filter_map(|reference| {
            let element = reference.element().psi();
            if element.file_id() != Some(file) {
                return None;
            }
            reference
                .range_in_element(db)
                .checked_add(element.text_range().start())
        })
        .collect();
    let psi = target.psi();
    if psi.file_id() == Some(file)
        && let Some(identifier) = name_identifier(db, &psi)
    {
        ranges.push(identifier.text_range());
    }
    ranges
}

/// `handleNoUsageTargets`: the word at the caret (`selectWordAtCaret`) unless the caret is at
/// whitespace or the word is not an identifier.
fn word_at_caret(editor: &Editor, root: &SyntaxNode) -> Option<TextRange> {
    let offset = editor.caret_offset();
    if find_element_at(root, offset).is_some_and(|it| it.kind() == SyntaxKind::WHITE_SPACE.raw()) {
        return None;
    }
    word_selection_range(editor.text(), usize::from(offset))
}

fn is_java_identifier_part(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// `SelectWordUtil.getWordSelectionRange` with Java identifier parts as word characters.
fn word_selection_range(text: &str, offset: usize) -> Option<TextRange> {
    let char_at = |offset: usize| text.get(offset..).and_then(|it| it.chars().next());
    let char_before = |offset: usize| text.get(..offset).and_then(|it| it.chars().next_back());
    if text.is_empty() || !text.is_char_boundary(offset) {
        return None;
    }
    let at_word_part = char_at(offset).is_some_and(is_java_identifier_part);
    let after_word_part = char_before(offset).is_some_and(is_java_identifier_part);
    let offset = match (at_word_part, after_word_part) {
        (true, _) => offset,
        (false, true) => offset - char_before(offset)?.len_utf8(),
        (false, false) => return None,
    };
    let mut start = offset;
    while let Some(c) = char_before(start).filter(|it| is_java_identifier_part(*it)) {
        start -= c.len_utf8();
    }
    let mut end = offset;
    while let Some(c) = char_at(end).filter(|it| is_java_identifier_part(*it)) {
        end += c.len_utf8();
    }
    Some(TextRange::new(
        TextSize::new(start as u32),
        TextSize::new(end as u32),
    ))
}
