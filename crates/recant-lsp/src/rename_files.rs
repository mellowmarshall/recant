//! LSP 3.17 `workspace/willRenameFiles` capability, parameter validation, and
//! `WorkspaceEdit` construction for import rewriting (#1847).

use crate::analysis::Analysis;
use crate::document_links::valid_uri;
use crate::handlers::{Fault, INVALID_PARAMS};
use crate::imports::Buffers;
use crate::json::{Json, object, string};
use crate::rename_files_paths::{RawMove, RenameMap, rewrite_import};
use crate::utf16::file_path;
use std::collections::BTreeMap;

#[doc = "The `workspace.fileOperations` server capability advertising `.rc`, `recant.toml`, and folder rename hooks."]
pub(crate) fn capability() -> Json {
    let file_filter = |glob: &str| {
        object([(
            "pattern",
            object([("glob", string(glob)), ("matches", string("file"))]),
        )])
    };
    let folder_filter = object([(
        "pattern",
        object([("glob", string("**")), ("matches", string("folder"))]),
    )]);
    let filter = object([(
        "filters",
        Json::Array(vec![
            file_filter("**/*.rc"),
            file_filter("**/recant.toml"),
            folder_filter,
        ]),
    )]);
    object([("willRename", filter.clone()), ("didRename", filter)])
}

#[doc = "Strictly validate `RenameFilesParams`, accepting any valid URI scheme and rejecting malformed entries."]
pub(crate) fn parse_params(params: &Json) -> Result<Vec<RawMove>, Fault> {
    let Some(Json::Object(_)) = Some(params) else {
        return Err(INVALID_PARAMS);
    };
    let Some(files) = params.get("files").and_then(Json::array) else {
        return Err(INVALID_PARAMS);
    };
    let mut moves = Vec::with_capacity(files.len());
    for entry in files {
        if !matches!(entry, Json::Object(_)) {
            return Err(INVALID_PARAMS);
        }
        let Some(old_uri) = entry.get("oldUri").and_then(Json::str) else {
            return Err(INVALID_PARAMS);
        };
        let Some(new_uri) = entry.get("newUri").and_then(Json::str) else {
            return Err(INVALID_PARAMS);
        };
        if !valid_uri(old_uri) || !valid_uri(new_uri) {
            return Err(INVALID_PARAMS);
        }
        moves.push(RawMove {
            old_uri: old_uri.to_owned(),
            new_uri: new_uri.to_owned(),
        });
    }
    Ok(moves)
}

#[doc = "Compute a deterministic `WorkspaceEdit` targeting pre-rename `oldUri` keys, or `null` when no edits are needed."]
pub(crate) fn will_rename(
    params: &Json,
    buffers: &Buffers,
    analyses: &BTreeMap<String, Analysis>,
) -> Result<Json, Fault> {
    let raw_moves = parse_params(params)?;
    let map = RenameMap::from_raw(&raw_moves);
    if map.is_empty() {
        return Ok(Json::Null);
    }
    let mut changes: BTreeMap<String, Vec<(usize, usize, Json)>> = BTreeMap::new();
    for doc_uri in buffers.keys() {
        let Some(from_file) = file_path(doc_uri) else {
            continue;
        };
        let Some(doc) = analyses.get(doc_uri) else {
            continue;
        };
        let to_file = map.map_entry(&from_file);
        let source = &doc.graph.files[0];
        let lines = &doc.lines[0];
        for import in &source.imports {
            let Some(new_raw) = rewrite_import(&import.path, &from_file, &to_file, &map) else {
                continue;
            };
            let edit = object([
                ("range", lines.range(&source.text, import.span)),
                ("newText", string(format!("\"{new_raw}\""))),
            ]);
            changes.entry(doc_uri.clone()).or_default().push((
                import.span.start,
                import.span.end,
                edit,
            ));
        }
    }
    if changes.is_empty() {
        return Ok(Json::Null);
    }
    let mut obj = BTreeMap::new();
    for (uri, mut edits) in changes {
        edits.sort_by_key(|(start, end, _)| (*start, *end));
        obj.insert(
            uri,
            Json::Array(edits.into_iter().map(|(_, _, e)| e).collect()),
        );
    }
    Ok(object([("changes", Json::Object(obj))]))
}
