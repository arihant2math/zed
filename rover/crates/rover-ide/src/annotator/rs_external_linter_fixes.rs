//! The fixes of external linter messages: every suggestion of a compiler message becomes one
//! fix applying all its replacements at once, possibly in several files, and the
//! machine-applicable suggestions of a message can be applied all together. A suggested
//! `#[derive(...)]` attribute is merged into the existing `derive` attribute of the item.

use std::sync::{Arc, LazyLock};

use camino::{Utf8Path, Utf8PathBuf};
use regex::Regex;
use rover_base::bundle::RsBundle;
use rover_base::text::{TextRange, TextSize};
use rover_cargo::toolchain::impl_::rustc_message::{
    Applicability, RustcMessage, RustcReplacement, RustcSuggestion,
};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsOuterAttr;
use rover_syntax::parser::parse_file_with_origin;
use rover_syntax::red::TreeOrigin;

/// A fix of an external linter message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalLinterFix {
    pub title: String,
    pub applicability: Applicability,
    /// Non-overlapping edits, to be applied atomically.
    pub edits: Vec<ExternalLinterEdit>,
}

impl ExternalLinterFix {
    /// Whether the fix may be applied without review.
    pub fn is_preferred(&self) -> bool {
        self.applicability == Applicability::MachineApplicable
    }
}

/// The replacement of `range` of the file at `path`, which contained `original` when the
/// linter ran, with `text`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalLinterEdit {
    pub path: Utf8PathBuf,
    pub range: TextRange,
    pub original: String,
    pub text: String,
}

/// The fixes of `message`, a message of a linter run in `working_directory`: one per
/// suggestion, then one applying all the machine-applicable suggestions when there are
/// several. `file_text` gives the text of the files the linter checked.
pub fn external_linter_fixes(
    message: &RustcMessage,
    working_directory: &Utf8Path,
    file_text: &mut dyn FnMut(&Utf8Path) -> Option<Arc<str>>,
) -> Vec<ExternalLinterFix> {
    let mut fixes: Vec<ExternalLinterFix> = Vec::new();
    let mut add = |fix: Option<ExternalLinterFix>| {
        if let Some(fix) = fix
            && !fixes.iter().any(|it| it.edits == fix.edits)
        {
            fixes.push(fix);
        }
    };
    for suggestion in message.suggestions() {
        let title = RsBundle::message("intention.name.external.linter", &[&suggestion.message]);
        add(fix(title, &suggestion, working_directory, file_text));
    }
    if let Some(suggestion) = message.machine_applicable_suggestion() {
        let title = RsBundle::message("intention.name.external.linter.apply.all", &[]);
        add(fix(title, &suggestion, working_directory, file_text));
    }
    fixes
}

fn fix(
    title: String,
    suggestion: &RustcSuggestion,
    working_directory: &Utf8Path,
    file_text: &mut dyn FnMut(&Utf8Path) -> Option<Arc<str>>,
) -> Option<ExternalLinterFix> {
    let mut edits = Vec::with_capacity(suggestion.replacements.len());
    for replacement in &suggestion.replacements {
        let path = working_directory.join(&replacement.file_name);
        let text = file_text(&path)?;
        let edit = edit(path, &text, replacement)?;
        if edit.original != edit.text {
            edits.push(edit);
        }
    }
    edits.sort_by_key(|it| (it.path.clone(), it.range.start()));
    let overlap = edits
        .windows(2)
        .any(|pair| pair[0].path == pair[1].path && pair[0].range.end() > pair[1].range.start());
    if edits.is_empty() || overlap {
        return None;
    }
    Some(ExternalLinterFix {
        title,
        applicability: suggestion.applicability,
        edits,
    })
}

fn edit(
    path: Utf8PathBuf,
    text: &str,
    replacement: &RustcReplacement,
) -> Option<ExternalLinterEdit> {
    let start = usize::try_from(replacement.byte_start).ok()?;
    let end = usize::try_from(replacement.byte_end).ok()?;
    let original = text.get(start..end)?;
    let range = TextRange::new(
        TextSize::new(replacement.byte_start),
        TextSize::new(replacement.byte_end),
    );
    if range.is_empty()
        && let Some(traits) = derived_traits(&replacement.text)
        && let Some((offset, text)) = merge_derive(text, range.start(), &traits)
    {
        return Some(ExternalLinterEdit {
            path,
            range: TextRange::empty(offset),
            original: String::new(),
            text,
        });
    }
    Some(ExternalLinterEdit {
        path,
        range,
        original: original.to_owned(),
        text: replacement.text.clone(),
    })
}

/// The traits of `text` if it is a single `#[derive(...)]` attribute.
fn derived_traits(text: &str) -> Option<Vec<&str>> {
    static DERIVE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^\s*#\[derive\(([^()\[\]]*)\)\]\s*$").expect("valid regex"));
    let traits = DERIVE.captures(text)?.get(1)?.as_str();
    let traits: Vec<&str> = traits
        .split(',')
        .map(str::trim)
        .filter(|it| !it.is_empty())
        .collect();
    (!traits.is_empty()).then_some(traits)
}

/// The insertion adding `traits` to the `derive` attribute of the item `#[derive]` is
/// suggested to be inserted before, at `offset` of `text`; `None` if the item has no such
/// attribute. Traits it already derives are not added again.
fn merge_derive(text: &str, offset: TextSize, traits: &[&str]) -> Option<(TextSize, String)> {
    let root = parse_file_with_origin(text, TreeOrigin::synthetic()).syntax_node();
    if offset >= root.text_range().end() {
        return None;
    }
    let token = root.token_at_offset(offset).right_biased()?;
    // The item starts with its attributes, before the insertion point
    let item = token
        .parent_ancestors()
        .find(|node| node.text_range().start() < offset)?;
    let derive = item
        .children()
        .filter_map(RsOuterAttr::cast)
        .filter(|attr| attr.syntax().text_range().end() <= offset)
        .filter_map(|attr| attr.meta_item())
        .find(|meta| {
            meta.path()
                .is_some_and(|path| path.syntax().text().trim() == "derive")
        })?;
    let args = derive.meta_item_args()?;
    let derived: Vec<String> = args
        .meta_item_list()
        .map(|it| it.syntax().text().trim().to_owned())
        .collect();
    let is_derived = |name: &str| {
        derived
            .iter()
            .any(|it| it == name || it.rsplit("::").next() == name.rsplit("::").next())
    };
    let added: Vec<&str> = traits
        .iter()
        .copied()
        .filter(|it| !is_derived(it))
        .collect();
    match args.meta_item_list().last() {
        Some(last) => Some((
            last.syntax().text_range().end(),
            added.iter().map(|it| format!(", {it}")).collect(),
        )),
        None => Some((args.rparen()?.text_range().start(), added.join(", "))),
    }
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;
    use serde_json::json;

    use super::*;

    fn message(children: serde_json::Value) -> RustcMessage {
        RustcMessage::deserialize(json!({
            "message": "the trait bound `Pt: Clone` is not satisfied",
            "code": { "code": "E0277", "explanation": null },
            "level": "error",
            "spans": [],
            "children": children,
            "rendered": null,
        }))
        .unwrap()
    }

    fn child(message: &str, spans: &[(&str, u32, u32, &str, &str)]) -> serde_json::Value {
        let spans: Vec<serde_json::Value> = spans
            .iter()
            .map(|(file, start, end, text, applicability)| {
                json!({
                    "file_name": file,
                    "byte_start": start,
                    "byte_end": end,
                    "line_start": 1,
                    "line_end": 1,
                    "column_start": 1,
                    "column_end": 1,
                    "is_primary": true,
                    "text": [],
                    "label": null,
                    "suggested_replacement": text,
                    "suggestion_applicability": applicability,
                    "expansion": null,
                })
            })
            .collect();
        json!({
            "message": message,
            "code": null,
            "level": "help",
            "spans": spans,
            "children": [],
            "rendered": null,
        })
    }

    fn fixes(message: &RustcMessage, files: &[(&str, &str)]) -> Vec<ExternalLinterFix> {
        external_linter_fixes(message, Utf8Path::new("/ws"), &mut |path| {
            files
                .iter()
                .find(|(name, _)| Utf8Path::new("/ws").join(name) == path)
                .map(|(_, text)| Arc::from(*text))
        })
    }

    fn apply(text: &str, fix: &ExternalLinterFix, path: &str) -> String {
        let mut text = text.to_owned();
        for edit in fix.edits.iter().rev().filter(|it| it.path == path) {
            text.replace_range(std::ops::Range::<usize>::from(edit.range), &edit.text);
        }
        text
    }

    #[test]
    fn derive_is_merged_into_existing_attribute() {
        let text = "#[derive(Debug)]\nstruct Pt { x: i32 }\n";
        let offset = text.find("struct").unwrap() as u32;
        let message = message(json!([child(
            "consider annotating `Pt` with `#[derive(Clone)]`",
            &[(
                "src/lib.rs",
                offset,
                offset,
                "#[derive(Clone)]\n",
                "MaybeIncorrect"
            )],
        )]));
        let fixes = fixes(&message, &[("src/lib.rs", text)]);
        let [fix] = fixes.as_slice() else {
            panic!("expected one fix, got {fixes:?}");
        };
        assert_eq!(
            fix.title,
            "External Linter: consider annotating `Pt` with `#[derive(Clone)]`"
        );
        assert!(!fix.is_preferred());
        assert_eq!(
            apply(text, fix, "/ws/src/lib.rs"),
            "#[derive(Debug, Clone)]\nstruct Pt { x: i32 }\n"
        );
    }

    #[test]
    fn derive_without_existing_attribute_is_inserted() {
        let text = "/// A point.\n#[repr(C)]\npub struct Pt { x: i32 }\n";
        let offset = text.find("pub struct").unwrap() as u32;
        let message = message(json!([child(
            "consider annotating `Pt` with `#[derive(Clone, Copy)]`",
            &[(
                "src/lib.rs",
                offset,
                offset,
                "#[derive(Clone, Copy)]\n",
                "MaybeIncorrect"
            )],
        )]));
        let fixes = fixes(&message, &[("src/lib.rs", text)]);
        assert_eq!(
            apply(text, &fixes[0], "/ws/src/lib.rs"),
            "/// A point.\n#[repr(C)]\n#[derive(Clone, Copy)]\npub struct Pt { x: i32 }\n"
        );
    }

    #[test]
    fn derive_skips_already_derived_traits() {
        let text = "#[derive(Clone, std::fmt::Debug,)]\nenum E { A }\n";
        let offset = text.find("enum").unwrap() as u32;
        let message = message(json!([child(
            "consider annotating `E` with `#[derive(Debug, PartialEq)]`",
            &[(
                "src/lib.rs",
                offset,
                offset,
                "#[derive(Debug, PartialEq)]\n",
                "MaybeIncorrect"
            )],
        )]));
        let fixes = fixes(&message, &[("src/lib.rs", text)]);
        assert_eq!(
            apply(text, &fixes[0], "/ws/src/lib.rs"),
            "#[derive(Clone, std::fmt::Debug, PartialEq,)]\nenum E { A }\n"
        );
    }

    #[test]
    fn multipart_suggestion_edits_every_span() {
        let main = "fn foo(x: &str) -> &str { x }\nfn main() { foo(\"\"); }\n";
        let lib = "pub fn bar() {}\n";
        let lifetime = main.find('(').unwrap() as u32;
        let param = main.find("&str").unwrap() as u32;
        let ret = main.rfind("&str").unwrap() as u32;
        let message = message(json!([
            child(
                "consider introducing a named lifetime parameter",
                &[
                    (
                        "src/main.rs",
                        lifetime,
                        lifetime,
                        "<'a>",
                        "MachineApplicable"
                    ),
                    (
                        "src/main.rs",
                        param,
                        param + 4,
                        "&'a str",
                        "MachineApplicable"
                    ),
                    ("src/main.rs", ret, ret + 4, "&'a str", "MachineApplicable"),
                ],
            ),
            child(
                "make `bar` crate-visible",
                &[("src/lib.rs", 0, 3, "pub(crate)", "MachineApplicable")],
            ),
        ]));
        let fixes = fixes(&message, &[("src/main.rs", main), ("src/lib.rs", lib)]);
        assert_eq!(fixes.len(), 3, "{fixes:?}");
        assert_eq!(fixes[0].edits.len(), 3);
        assert!(fixes[0].is_preferred());
        assert_eq!(
            apply(main, &fixes[0], "/ws/src/main.rs"),
            "fn foo<'a>(x: &'a str) -> &'a str { x }\nfn main() { foo(\"\"); }\n"
        );
        assert_eq!(fixes[0].edits[1].original, "&str");

        let all = &fixes[2];
        assert_eq!(all.title, "External Linter: Apply all suggestions");
        assert_eq!(all.edits.len(), 4);
        assert_eq!(
            apply(main, all, "/ws/src/main.rs"),
            "fn foo<'a>(x: &'a str) -> &'a str { x }\nfn main() { foo(\"\"); }\n"
        );
        assert_eq!(
            apply(lib, all, "/ws/src/lib.rs"),
            "pub(crate) fn bar() {}\n"
        );
    }

    #[test]
    fn suggestions_out_of_the_file_are_dropped() {
        let message = message(json!([child(
            "remove this",
            &[("src/lib.rs", 3, 100, "", "MachineApplicable")],
        )]));
        assert!(fixes(&message, &[("src/lib.rs", "fn f() {}")]).is_empty());
        assert!(fixes(&message, &[]).is_empty());
    }
}
