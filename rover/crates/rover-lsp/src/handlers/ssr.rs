//! Structural search and replace: finding the matches of a pattern and replacing them.

use anyhow::anyhow;

use crate::convert;
use crate::handlers::{Edited, Handled, LspError, RequestContext, SsrFound};
use crate::protocol::{
    SsrMatch, SsrPredefined, SsrPredefinedParams, SsrPredefinedResult, SsrReplaceParams,
    SsrReplaceResult, SsrScope, SsrSearch, SsrSearchParams, SsrSearchResult,
};
use crate::transport::error_code;

pub(crate) fn predefined(
    cx: &RequestContext<'_, '_>,
    _params: SsrPredefinedParams,
) -> Handled<SsrPredefined> {
    Ok(SsrPredefinedResult {
        templates: cx.hooks.ssr_templates(cx.db),
    })
}

fn ssr_match(cx: &RequestContext<'_, '_>, found: SsrFound) -> anyhow::Result<SsrMatch> {
    let text = cx
        .db
        .file_text(found.range.file_id)
        .ok_or_else(|| anyhow!("file {:?} has no text", found.range.file_id))?;
    let line_index = cx.line_index(found.range.file_id)?;
    let range = convert::range(&line_index, found.range.range);
    let preview_line = line_index
        .line_range(range.start.line)
        .map(|line| text[line].trim_end_matches(['\r', '\n']).to_owned())
        .unwrap_or_default();
    Ok(SsrMatch {
        id: found.id,
        uri: convert::file_url(cx.db, found.range.file_id)?,
        range,
        preview_line,
        line_number: range.start.line + 1,
    })
}

pub(crate) fn search(cx: &RequestContext<'_, '_>, params: SsrSearchParams) -> Handled<SsrSearch> {
    let file_id = match (params.scope, &params.text_document) {
        (SsrScope::CurrentFile, Some(document)) => Some(cx.file_id(&document.uri)?),
        (SsrScope::CurrentFile, None) => {
            return Err(LspError {
                code: error_code::INVALID_PARAMS,
                message: "searching the current file requires `textDocument`".to_owned(),
            }
            .into());
        }
        (SsrScope::Workspace, _) => None,
    };
    match cx.hooks.ssr_search(cx.db, &params.search_pattern, file_id) {
        Ok(found) => Ok(SsrSearchResult {
            matches: found
                .into_iter()
                .map(|found| ssr_match(cx, found))
                .collect::<anyhow::Result<_>>()?,
            parse_error: None,
        }),
        Err(parse_error) => Ok(SsrSearchResult {
            matches: Vec::new(),
            parse_error: Some(parse_error),
        }),
    }
}

pub(crate) fn replace(
    cx: &RequestContext<'_, '_>,
    params: SsrReplaceParams,
) -> anyhow::Result<Edited<SsrReplaceResult>> {
    let replaced = cx.hooks.ssr_replace(
        cx.db,
        &params.search_pattern,
        &params.replace_pattern,
        &params.match_ids,
    );
    match replaced {
        Ok((edit, replaced_count)) if !edit.is_empty() => Ok(Edited::ApplyEdit {
            edit: convert::workspace_edit(cx.db, &edit)?,
            label: Some("Structural replace".to_owned()),
            applied: SsrReplaceResult {
                replaced_count,
                parse_error: None,
            },
            rejected: SsrReplaceResult::default(),
        }),
        Ok(_) => Ok(Edited::Immediate(SsrReplaceResult::default())),
        Err(parse_error) => Ok(Edited::Immediate(SsrReplaceResult {
            replaced_count: 0,
            parse_error: Some(parse_error),
        })),
    }
}
