//! Web references of string literals: the platform's `HyperlinkAnnotator`, which highlights
//! them, the web references of TOML string literals, and `PsiFile.findReferenceAt` for them.

use std::collections::HashSet;

use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::ext::RsReferenceElement;
use rover_core::resolve::ref_::{RsLitExprReference, RsLitExprReferenceContributor};
use rover_db::RoverDb;
use rover_ide::framework::{Annotation, HighlightSeverity, find_element_at};
use rover_syntax::ast_traits::{AstNode, AstToken};
use rover_syntax::generated::nodes::RsLitExpr;
use rover_syntax::red::SyntaxNode;
use rover_syntax::toml_syntax::{TomlLiteral, TomlLiteralKind};
use rover_test_harness::hooks::HookResult;
use rover_toml::resolve::RsCargoTomlIntegrationReferenceContributor;
use rover_toml::resolve::cargo_toml_reference_contributor::CargoTomlReferenceContributor;

use super::resolve::rust_root;

/// The message of hyperlink highlights, `HyperlinkAnnotator.getMessage()` with the default
/// keymap.
const OPEN_URL_IN_BROWSER: &str = "Open in browser (Ctrl+Click, Ctrl+B)";

fn range_in_element(reference: &RsLitExprReference) -> TextRange {
    match reference {
        RsLitExprReference::File(reference) => reference.range_in_element,
        RsLitExprReference::Web(reference) => reference.range_in_element,
    }
}

/// `HyperlinkAnnotator` in on-the-fly highlighting: an information highlight with the
/// "open in browser" message for every web reference of a string literal, once per range.
pub fn hyperlink_annotations(db: &RoverDb, root: &SyntaxNode) -> Vec<Annotation> {
    let mut annotations = Vec::new();
    for literal in root
        .descendants()
        .filter_map(|node| PsiNode::new(RsNode::from(node)).cast::<RsLitExpr>())
    {
        let start = literal.syntax(db).text_range().start();
        let mut highlighted = HashSet::new();
        for reference in RsLitExprReferenceContributor::get_references(db, &literal) {
            let RsLitExprReference::Web(reference) = reference else {
                continue;
            };
            let range = reference.range_in_element + start;
            if highlighted.insert(range) {
                annotations.push(Annotation::new(
                    range,
                    HighlightSeverity::Information,
                    Some(OPEN_URL_IN_BROWSER.to_owned()),
                ));
            }
        }
    }
    annotations
}

/// A reference found by `findReferenceAt`.
enum FoundReference {
    Web(String),
    Other,
}

/// The references of `node` whose ranges contain `offset` (inclusively), like
/// `SharedPsiElementImplUtil.addReferences`.
fn references_at(db: &RoverDb, node: &SyntaxNode, offset: TextSize) -> Vec<FoundReference> {
    let start = node.text_range().start();
    let contains = |range: TextRange| (range + start).contains_inclusive(offset);
    let element = PsiNode::new(RsNode::from(node.clone()));
    let mut found = Vec::new();
    if let Some(literal) = element.cast::<RsLitExpr>() {
        found.extend(
            RsLitExprReferenceContributor::get_references(db, &literal)
                .into_iter()
                .filter(|it| contains(range_in_element(it)))
                .map(|it| match it {
                    RsLitExprReference::Web(reference) => FoundReference::Web(reference.url),
                    RsLitExprReference::File(_) => FoundReference::Other,
                }),
        );
        found.extend(
            RsCargoTomlIntegrationReferenceContributor::get_references(db, node)
                .into_iter()
                .filter(|it| contains(it.range_in_element(db)))
                .map(|_| FoundReference::Other),
        );
    } else if element.is_reference_element()
        && let Some(reference) = element.reference(db)
        && contains(reference.range_in_element(db))
    {
        found.push(FoundReference::Other);
    }
    found
}

/// The web reference of a TOML string literal whose value is a web URL
/// (`GlobalPathReferenceProvider.isWebReferenceUrl`), covering the value between the quotes.
fn toml_web_reference(literal: &TomlLiteral) -> Option<(TextRange, String)> {
    let TomlLiteralKind::String(string) = literal.kind()? else {
        return None;
    };
    let url = string.value()?;
    if !is_web_reference_url(&url) {
        return None;
    }
    let start = string.syntax().text_range().start() - literal.syntax().text_range().start();
    Some((string.value_range() + start, url))
}

/// The references of a TOML `node` whose ranges contain `offset` (inclusively): its web
/// reference and the references of `CargoTomlReferenceContributor`.
fn toml_references_at(db: &RoverDb, node: &SyntaxNode, offset: TextSize) -> Vec<FoundReference> {
    let start = node.text_range().start();
    let contains = |range: TextRange| (range + start).contains_inclusive(offset);
    let mut found: Vec<FoundReference> = TomlLiteral::cast(node.clone())
        .and_then(|literal| toml_web_reference(&literal))
        .filter(|(range, _)| contains(*range))
        .map(|(_, url)| FoundReference::Web(url))
        .into_iter()
        .collect();
    found.extend(
        CargoTomlReferenceContributor::get_references(db, node)
            .into_iter()
            .filter(|it| contains(it.range_in_element()))
            .map(|_| FoundReference::Other),
    );
    found
}

/// IntelliJ's `GlobalPathReferenceProvider.isWebReferenceUrl`.
fn is_web_reference_url(url: &str) -> bool {
    ["http://", "https://", "about:", "jetbrains://", "mailto:"]
        .iter()
        .any(|prefix| url.starts_with(prefix))
}

/// `(file.findReferenceAt(offset) as? WebReference)?.url`: several references at `offset` make
/// a `PsiMultiReference`, which is not a web reference.
pub fn web_reference_url_at(
    db: &RoverDb,
    file: FileId,
    offset: TextSize,
) -> HookResult<Option<String>> {
    let toml = db.parse_toml_file(file);
    let root = match &toml {
        Some(toml) => toml.syntax().clone(),
        None => rust_root(db, file)?,
    };
    let Some(token) = find_element_at(&root, offset) else {
        return Ok(None);
    };
    let mut found: Vec<FoundReference> = token
        .parent_ancestors()
        .flat_map(|node| {
            if toml.is_some() {
                toml_references_at(db, &node, offset)
            } else {
                references_at(db, &node, offset)
            }
        })
        .collect();
    Ok(match (found.pop(), found.is_empty()) {
        (Some(FoundReference::Web(url)), true) => Some(url),
        _ => None,
    })
}
