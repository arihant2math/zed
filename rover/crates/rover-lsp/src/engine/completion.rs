//! Code completion: the completion contributors of `rover-ide` (and of `rover-toml` in
//! `Cargo.toml`) run on a copy of the file with the dummy identifier at the caret; resolving
//! an item runs its insert handler to learn its full text and the imports it adds.

use std::sync::Arc;

use lsp_types as lsp;
use rover_base::icons::IconKind;
use rover_base::ids::{FileId, TreeId};
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_ide::completion::ALL_COMPLETION_PROVIDERS;
use rover_ide::docs::RsDocumentationProvider;
use rover_ide::framework::{
    CompletionContributor, CompletionInitializationContext, CompletionParameters, CompletionResult,
    CompletionType, Editor, FilePosition, LookupElement, NORMAL_SELECT_CHAR, collect_completions,
    find_element_at, find_prefix, insert_lookup_element,
};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::text_edit::TextEdit;
use rover_syntax::toml_syntax::parse_toml_file;
use rover_toml::completion::{
    CargoTomlCompletionContributor, RsCargoTomlIntegrationCompletionContributor,
};
use serde::{Deserialize, Serialize};

use crate::convert;
use crate::engine::analysis::{is_rust_file, rust_root};
use crate::engine::diff;
use crate::engine::hover::html_to_markdown;
use crate::sandbox::Sandbox;

/// The data of a completion item needed to resolve it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ItemData {
    uri: lsp::Url,
    offset: u32,
    lookup: String,
    presentable: String,
    tail: Option<String>,
}

/// The most items of a completion list. Lists are sorted by relevance and always incomplete
/// (the client asks again as more of the name is typed), so only the least relevant items of
/// long lists are left out until the typed prefix narrows them down.
pub(crate) const MAX_ITEMS: usize = 500;

/// The items of one completion invocation.
struct Completions {
    file_id: FileId,
    offset: TextSize,
    /// Where the typed prefix starts; items replace the text from there to the caret.
    prefix_start: TextSize,
    results: Vec<CompletionResult>,
}

/// Drops the values cached for the nodes of the file copy completion runs on: every
/// invocation makes a new copy, so nothing would use them again.
struct TreeCachesGuard<'db> {
    db: &'db RoverDb,
    tree_id: TreeId,
}

impl Drop for TreeCachesGuard<'_> {
    fn drop(&mut self) {
        self.db.drop_tree_caches(self.tree_id);
    }
}

fn contributors(db: &RoverDb, file_id: FileId) -> Vec<Arc<dyn CompletionContributor>> {
    if is_rust_file(db, file_id) {
        ALL_COMPLETION_PROVIDERS.iter().cloned().collect()
    } else {
        vec![
            Arc::new(CargoTomlCompletionContributor::new()),
            Arc::new(RsCargoTomlIntegrationCompletionContributor::new()),
        ]
    }
}

fn complete(db: &RoverDb, position: FilePosition, invocation_count: u32) -> Option<Completions> {
    let FilePosition { file_id, offset } = position;
    let text = db.file_text(file_id)?;
    let is_toml = db
        .file_path(file_id)
        .is_some_and(|path| path.name() == "Cargo.toml");
    let original = if is_toml {
        db.parse_toml_file(file_id)?.syntax().clone()
    } else {
        rust_root(db, file_id)?
    };
    let contributors = contributors(db, file_id);
    let mut init = CompletionInitializationContext::new(
        original.clone(),
        &text,
        offset,
        CompletionType::Basic,
        invocation_count,
    );
    for contributor in &contributors {
        contributor.before_completion(&mut init);
    }
    let insertion = TextEdit::replace(
        TextRange::new(init.start_offset, init.selection_end_offset),
        init.dummy_identifier.clone(),
    );
    let (copy, _copy_caches): (SyntaxNode, _) = if is_toml {
        let copy = parse_toml_file(&insertion.try_apply(&text).ok()?, file_id);
        (copy.syntax().clone(), None)
    } else {
        let file = RsFile::from_file_id(db, file_id)?;
        let copy = file.copy_with_edit(db, insertion)?.psi_node().syntax(db);
        let caches = TreeCachesGuard {
            db,
            tree_id: copy.tree_id(),
        };
        (copy, Some(caches))
    };
    let position = find_element_at(&copy, offset)?;
    let prefix = find_prefix(&position, offset);
    let parameters = CompletionParameters {
        position,
        original_file: original,
        offset,
        completion_type: CompletionType::Basic,
        invocation_count,
        out_of_scope_items_limit: Some(MAX_ITEMS),
    };
    let contributors: Vec<&dyn CompletionContributor> =
        contributors.iter().map(|it| &**it).collect();
    let results = collect_completions(db, &contributors, &parameters, &prefix);
    Some(Completions {
        file_id,
        offset,
        prefix_start: offset - TextSize::of(prefix.as_str()),
        results,
    })
}

pub fn completion(
    db: &RoverDb,
    position: FilePosition,
    context: Option<&lsp::CompletionContext>,
) -> Option<lsp::CompletionResponse> {
    let invocation_count = match context.map(|it| it.trigger_kind) {
        Some(lsp::CompletionTriggerKind::TRIGGER_CHARACTER) => 0,
        _ => 1,
    };
    let completions = complete(db, position, invocation_count)?;
    let line_index = db.line_index(completions.file_id)?;
    let uri = convert::file_url(db, completions.file_id).ok()?;
    let range = convert::range(
        &line_index,
        TextRange::new(completions.prefix_start, completions.offset),
    );
    let items = completions
        .results
        .iter()
        .take(MAX_ITEMS)
        .enumerate()
        .map(|(index, result)| {
            let element = &result.element;
            let data = ItemData {
                uri: uri.clone(),
                offset: completions.offset.into(),
                lookup: element.lookup_string().to_owned(),
                presentable: element.presentable_text().to_owned(),
                tail: element.tail_text().map(str::to_owned),
            };
            lsp::CompletionItem {
                label: element.presentable_text().to_owned(),
                label_details: (element.tail_text().is_some() || element.type_text().is_some())
                    .then(|| lsp::CompletionItemLabelDetails {
                        detail: element.tail_text().map(str::to_owned),
                        description: element.type_text().map(str::to_owned),
                    }),
                kind: element.icon().map(|icon| completion_item_kind(icon.kind)),
                detail: element.type_text().map(str::to_owned),
                deprecated: element.is_strikeout().then_some(true),
                sort_text: Some(format!("{index:05}")),
                filter_text: Some(element.lookup_string().to_owned()),
                text_edit: Some(lsp::CompletionTextEdit::Edit(lsp::TextEdit {
                    range,
                    new_text: element.lookup_string().to_owned(),
                })),
                data: serde_json::to_value(data).ok(),
                ..lsp::CompletionItem::default()
            }
        })
        .collect();
    Some(lsp::CompletionResponse::List(lsp::CompletionList {
        is_incomplete: true,
        items,
    }))
}

/// Adds the documentation of an item, and the text its insert handler produces: the full
/// text of the item (with the caret as a snippet stop if `snippets`) and the edits it makes
/// elsewhere, like imports.
pub fn resolve(
    sandbox: &Sandbox,
    mut item: lsp::CompletionItem,
    snippets: bool,
) -> lsp::CompletionItem {
    let Some(data) = item
        .data
        .clone()
        .and_then(|data| serde_json::from_value::<ItemData>(data).ok())
    else {
        return item;
    };
    let db = sandbox.db();
    let Ok(file_id) = convert::file_id(db, &data.uri) else {
        return item;
    };
    let position = FilePosition {
        file_id,
        offset: TextSize::new(data.offset),
    };
    let Some(text) = db.file_text(file_id) else {
        return item;
    };
    if position.offset > TextSize::of(&text) {
        return item;
    }
    let inserted = sandbox.run(|db| {
        let completions = complete(db, position, 1)?;
        let element = completions
            .results
            .into_iter()
            .map(|result| result.element)
            .find(|element| {
                element.lookup_string() == data.lookup
                    && element.presentable_text() == data.presentable
                    && element.tail_text() == data.tail.as_deref()
            })?;
        let documentation = documentation(db, &element);
        let mut editor = Editor::for_file(db, file_id)?;
        editor.move_caret_to_offset(position.offset);
        insert_lookup_element(
            db,
            &mut editor,
            &element,
            completions.prefix_start,
            NORMAL_SELECT_CHAR,
        )
        .ok()?;
        Some((
            completions.prefix_start,
            editor.text().to_owned(),
            editor.caret_offset(),
            documentation,
        ))
    });
    let Some((prefix_start, inserted_text, caret, documentation)) = inserted else {
        return item;
    };
    if let Some(documentation) = documentation {
        item.documentation = Some(lsp::Documentation::MarkupContent(lsp::MarkupContent {
            kind: lsp::MarkupKind::Markdown,
            value: documentation,
        }));
    }
    let Some(line_index) = db.line_index(file_id) else {
        return item;
    };
    let main = TextRange::new(prefix_start, position.offset);
    let mut new_text = None;
    let mut additional = Vec::new();
    for hunk in diff::hunks(&text, &inserted_text) {
        if new_text.is_none() && hunk.old.contains_range(main) {
            new_text = item_text(&text, &inserted_text, &hunk, main);
            if new_text.is_none() {
                return item;
            }
            continue;
        }
        additional.extend(
            diff::refine(&text, &inserted_text, &hunk)
                .into_iter()
                .map(|indel| lsp::TextEdit {
                    range: convert::range(&line_index, indel.delete),
                    new_text: indel.insert,
                }),
        );
    }
    let Some((start, end)) = new_text else {
        return item;
    };
    let new_text = &inserted_text[start..end];
    let caret = usize::from(caret);
    let new_text = if snippets && (start..end).contains(&caret) {
        item.insert_text_format = Some(lsp::InsertTextFormat::SNIPPET);
        format!(
            "{}$0{}",
            escape_snippet(&inserted_text[start..caret]),
            escape_snippet(&inserted_text[caret..end])
        )
    } else {
        new_text.to_owned()
    };
    item.text_edit = Some(lsp::CompletionTextEdit::Edit(lsp::TextEdit {
        range: convert::range(&line_index, main),
        new_text,
    }));
    if !additional.is_empty() {
        item.additional_text_edits = Some(additional);
    }
    item
}

/// The byte range of `inserted` replacing `main` of `original`, if the lines of `hunk`
/// only changed there.
fn item_text(
    original: &str,
    inserted: &str,
    hunk: &diff::TextHunk,
    main: TextRange,
) -> Option<(usize, usize)> {
    let before = &original[TextRange::new(hunk.old.start(), main.start())];
    let after = &original[TextRange::new(main.end(), hunk.old.end())];
    let replaced = &inserted[hunk.new.clone()];
    if !replaced.starts_with(before)
        || !replaced.ends_with(after)
        || replaced.len() < before.len() + after.len()
    {
        return None;
    }
    Some((hunk.new.start + before.len(), hunk.new.end - after.len()))
}

fn escape_snippet(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '$' | '}' | '\\') {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}

fn documentation(db: &RoverDb, element: &LookupElement) -> Option<String> {
    let key = element.psi_element()?;
    let file_id = key.tree_id.file_id()?;
    let root = if is_rust_file(db, file_id) {
        db.rust_syntax(file_id)?
    } else {
        return None;
    };
    let node = key.to_node(&root)?;
    let html = RsDocumentationProvider.generate_doc(db, &SyntaxElement::Node(node), None)?;
    Some(html_to_markdown(&html))
}

fn completion_item_kind(kind: IconKind) -> lsp::CompletionItemKind {
    match kind {
        IconKind::Crate
        | IconKind::Module
        | IconKind::Rust
        | IconKind::RustFile
        | IconKind::MainRs
        | IconKind::ModRs => lsp::CompletionItemKind::MODULE,
        IconKind::Trait => lsp::CompletionItemKind::INTERFACE,
        IconKind::Struct | IconKind::Union => lsp::CompletionItemKind::STRUCT,
        IconKind::Enum => lsp::CompletionItemKind::ENUM,
        IconKind::EnumVariant => lsp::CompletionItemKind::ENUM_MEMBER,
        IconKind::TypeAlias => lsp::CompletionItemKind::TYPE_PARAMETER,
        IconKind::Function | IconKind::RecursiveCall => lsp::CompletionItemKind::FUNCTION,
        IconKind::Method | IconKind::ImplementingMethod | IconKind::OverridingMethod => {
            lsp::CompletionItemKind::METHOD
        }
        IconKind::Macro | IconKind::Macro2 | IconKind::ProcMacro | IconKind::MacroExpansion => {
            lsp::CompletionItemKind::FUNCTION
        }
        IconKind::Constant => lsp::CompletionItemKind::CONSTANT,
        IconKind::MutStatic | IconKind::MutArgument | IconKind::MutBinding => {
            lsp::CompletionItemKind::VARIABLE
        }
        IconKind::Field => lsp::CompletionItemKind::FIELD,
        IconKind::Attribute => lsp::CompletionItemKind::PROPERTY,
        IconKind::FeatureCheckedMark | IconKind::FeatureUncheckedMark => {
            lsp::CompletionItemKind::VALUE
        }
        _ => lsp::CompletionItemKind::TEXT,
    }
}
