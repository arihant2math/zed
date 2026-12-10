//! The usages of a renamed element in comments and string literals, the ones `RenameUtil
//! .findUsages` adds with `searchInStringsAndComments` through `TextOccurrencesUtilBase
//! .processUsagesInStringsAndComments`.

use std::iter;

use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::{
    AnyRsElement, AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode, RsNode,
};
use rover_core::psi::ext::{AnyRsMacroDefinitionBase, RsNamedElement};
use rover_core::psi::rs_psi_impl_util::{RsPsiImplUtil, SearchScope};
use rover_db::files::FileKind;
use rover_db::{GlobalSearchScope, RoverDb};
use rover_ide::refactoring::{RenameTarget, UsageInfo};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::token_type::{RS_ALL_STRING_LITERALS, RS_COMMENTS};

/// The ranges of the whole-word occurrences of the name of `target` in the comments and string
/// literals of its use scope inside the project, without those `usages` already renames.
pub(crate) fn usages_in_strings_and_comments(
    db: &RoverDb,
    target: &RenameTarget,
    usages: &[UsageInfo],
) -> Vec<(FileId, TextRange)> {
    let element = match target {
        RenameTarget::Element(AnyRsElement::File(_)) | RenameTarget::Directory(_) => {
            return Vec::new();
        }
        RenameTarget::Element(element) => element.clone(),
        RenameTarget::FakeMacroExpansion(fake) => fake.expanded_element.clone().into(),
    };
    let Some(name) = AnyRsNamedElement::from_psi_node(element.psi()).and_then(|it| it.name(db))
    else {
        return Vec::new();
    };
    if name.is_empty() {
        return Vec::new();
    }
    let references: Vec<(FileId, TextRange)> = usages
        .iter()
        .filter_map(|usage| usage_range(db, usage))
        .collect();
    let mut result = Vec::new();
    for root in scope_roots(db, &use_scope(db, &element)) {
        let Some(file_id) = root.file_id() else {
            continue;
        };
        for comment_or_literal in root.descendants_with_tokens() {
            let kind = comment_or_literal.kind();
            let is_comment = RS_COMMENTS.contains(kind);
            let is_literal = matches!(&comment_or_literal, SyntaxElement::Token(_))
                && RS_ALL_STRING_LITERALS.contains(kind);
            if !is_comment && !is_literal {
                continue;
            }
            let text = comment_or_literal.to_string();
            if !words(&text).any(|word| word == name) {
                continue;
            }
            let start = comment_or_literal.text_range().start();
            result.extend(
                occurrences(&text, &name)
                    .map(|range| range + start)
                    .filter(|&range| match &comment_or_literal {
                        SyntaxElement::Node(comment) => !is_in_reference(comment, range),
                        SyntaxElement::Token(_) => true,
                    })
                    .filter(|range| {
                        !references.iter().any(|(file, reference)| {
                            *file == file_id
                                && reference.start() < range.end()
                                && range.start() < reference.end()
                        })
                    })
                    .map(|range| (file_id, range)),
            );
        }
    }
    result.sort_by_key(|(file, range)| (*file, range.start()));
    result.dedup();
    result
}

/// Whether `range` of a parsed doc comment is inside a reference element of it, like the path of
/// a doc link, `findReferenceAt`.
fn is_in_reference(comment: &SyntaxNode, range: TextRange) -> bool {
    let covering = comment.covering_element(range);
    let node = match covering {
        SyntaxElement::Node(node) => Some(node),
        SyntaxElement::Token(token) => token.parent(),
    };
    iter::successors(node, |node| node.parent())
        .take_while(|node| node != comment)
        .any(|node| PsiNode::new(RsNode::from(node)).is_reference_element())
}

fn usage_range(db: &RoverDb, usage: &UsageInfo) -> Option<(FileId, TextRange)> {
    let syntax = usage.element.as_ref()?.psi().try_syntax(db)?;
    let range = usage.range_in_element? + syntax.text_range().start();
    Some((syntax.file_id()?, range))
}

fn is_identifier_start(c: char) -> bool {
    c.is_alphabetic() || c == '_' || c == '$'
}

fn is_identifier_part(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// The words the word index records for a comment or a literal, `DefaultWordsScanner
/// .stripWords`: the runs of identifier characters starting with an identifier start.
fn words(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    iter::from_fn(move || {
        let start = rest.find(is_identifier_start)?;
        let word = &rest[start..];
        let end = word.find(|c| !is_identifier_part(c)).unwrap_or(word.len());
        rest = &word[end..];
        Some(&word[..end])
    })
}

/// `TextOccurrencesUtilBase.processTextIn`: the occurrences of `name` in `text` not adjacent to
/// identifier characters other than `$`, except an escape sequence before it.
fn occurrences<'a>(text: &'a str, name: &'a str) -> impl Iterator<Item = TextRange> + 'a {
    text.match_indices(name).filter_map(move |(offset, _)| {
        let before: Vec<char> = text[..offset].chars().rev().take(2).collect();
        if let Some(&c) = before.first()
            && is_identifier_part(c)
            && c != '$'
            && before.get(1) != Some(&'\\')
        {
            return None;
        }
        let end = offset + name.len();
        if let Some(c) = text[end..].chars().next()
            && is_identifier_part(c)
            && c != '$'
        {
            return None;
        }
        Some(TextRange::new(
            TextSize::from(offset as u32),
            TextSize::from(end as u32),
        ))
    })
}

/// `getUseScope()` of a Rust element.
fn use_scope(db: &RoverDb, element: &AnyRsElement) -> SearchScope {
    let scope = match element.kind() {
        SyntaxKind::TYPE_PARAMETER
        | SyntaxKind::LIFETIME_PARAMETER
        | SyntaxKind::CONST_PARAMETER
        | SyntaxKind::LIFETIME => RsPsiImplUtil::get_parameter_use_scope(db, element),
        SyntaxKind::TRAIT_ITEM
        | SyntaxKind::CONSTANT
        | SyntaxKind::EXTERN_CRATE_ITEM
        | SyntaxKind::NAMED_FIELD_DECL
        | SyntaxKind::FUNCTION
        | SyntaxKind::TUPLE_FIELD_DECL
        | SyntaxKind::MOD_DECL_ITEM
        | SyntaxKind::TYPE_ALIAS
        | SyntaxKind::STRUCT_ITEM
        | SyntaxKind::ENUM_ITEM
        | SyntaxKind::ENUM_VARIANT
        | SyntaxKind::MOD_ITEM => RsPsiImplUtil::get_declaration_use_scope(db, element),
        SyntaxKind::MACRO_BINDING => {
            element
                .context_strict::<AnyRsMacroDefinitionBase>(db)
                .map(|owner| {
                    SearchScope::Local(RsPsiImplUtil::local_or_macro_search_scope(db, &owner))
                })
        }
        SyntaxKind::PAT_BINDING => iter::successors(element.context(db), |node| node.context(db))
            .find(|node| {
                matches!(
                    node.kind(),
                    SyntaxKind::BLOCK | SyntaxKind::FUNCTION | SyntaxKind::LAMBDA_EXPR
                )
            })
            .map(|owner| {
                SearchScope::Local(RsPsiImplUtil::local_or_macro_search_scope(db, &owner))
            }),
        _ => None,
    };
    scope.unwrap_or(SearchScope::Global(GlobalSearchScope::All))
}

/// The trees searched in `scope` intersected with the project scope.
fn scope_roots(db: &RoverDb, scope: &SearchScope) -> Vec<SyntaxNode> {
    match scope {
        SearchScope::Local(local) => local
            .scope
            .iter()
            .filter_map(|element| element.try_syntax(db))
            .filter(|node| node.file_id().is_some_and(|file| in_project(db, file)))
            .collect(),
        SearchScope::Union(scopes) => scopes.iter().flat_map(|it| scope_roots(db, it)).collect(),
        SearchScope::Global(_) | SearchScope::Directory { .. } => db
            .files()
            .file_ids()
            .into_iter()
            .filter(|&file| in_project(db, file) && file_in_scope(db, scope, file))
            .filter_map(|file| db.rust_syntax(file))
            .collect(),
    }
}

fn in_project(db: &RoverDb, file: FileId) -> bool {
    db.file_data(file).is_some_and(|data| {
        data.kind() == FileKind::Rust
            && GlobalSearchScope::Project.contains(file, data.source_root())
    })
}

fn file_in_scope(db: &RoverDb, scope: &SearchScope, file: FileId) -> bool {
    let Some(data) = db.file_data(file) else {
        return false;
    };
    match scope {
        SearchScope::Global(global) => global.contains(file, data.source_root()),
        SearchScope::Directory {
            path,
            with_subdirectories,
        } => {
            let file_path = data.path();
            if *with_subdirectories {
                file_path.starts_with(path)
            } else {
                file_path.parent().as_ref() == Some(path)
            }
        }
        SearchScope::Local(_) => false,
        SearchScope::Union(scopes) => scopes.iter().any(|it| file_in_scope(db, it, file)),
    }
}
