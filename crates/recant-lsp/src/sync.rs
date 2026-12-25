#![doc = "LSP 3.17 document synchronization (`didOpen`, incremental/full `didChange`, `didClose`, `didChangeWatchedFiles`, `didRenameFiles`)."]

use crate::analysis::Analysis;
use crate::features;
use crate::handlers::notification;
use crate::imports::{Buffer, Buffers, entry_key, path_key};
use crate::json::{Json, number, object, string};
use crate::utf16::{Lines, Position, file_path};
use std::collections::{BTreeMap, BTreeSet};

#[doc = "The `textDocumentSync` server capability value (`TextDocumentSyncKind::Incremental = 2`)."]
pub(crate) fn capability() -> Json {
    number(2)
}

#[doc = "Apply a document-sync notification and publish refreshed diagnostics for the document and its open dependents."]
pub(crate) fn handle(
    method: &str,
    params: &Json,
    buffers: &mut Buffers,
    analyses: &mut BTreeMap<String, Analysis>,
    notices: &mut Vec<Json>,
) {
    if method == "workspace/didChangeWatchedFiles" {
        watched_files(params, buffers, analyses, notices);
        return;
    }
    if method == "workspace/didRenameFiles" {
        did_rename_files(params, buffers, analyses, notices);
        return;
    }
    let Some(document) = params.get("textDocument") else {
        return;
    };
    let Some(uri) = document.get("uri").and_then(Json::str) else {
        return;
    };
    match method {
        "textDocument/didOpen" => {
            let Some(text) = document.get("text").and_then(Json::str) else {
                return;
            };
            let Some(version) = version(document) else {
                return;
            };
            buffers.insert(
                uri.into(),
                Buffer {
                    text: text.into(),
                    version,
                },
            );
        }
        "textDocument/didChange" => {
            let Some(buffer) = buffers.get_mut(uri) else {
                return;
            };
            let Some(version) = version(document).filter(|version| *version > buffer.version)
            else {
                return;
            };
            let Some(changes) = params.get("contentChanges").and_then(Json::array) else {
                return;
            };
            let cached_lines = analyses
                .get(uri)
                .filter(|analysis| analysis.graph.files[0].text == buffer.text)
                .map(|analysis| &analysis.lines[0]);
            let Some(next) = apply_changes(&buffer.text, changes, cached_lines) else {
                return;
            };
            *buffer = Buffer {
                text: next,
                version,
            };
        }
        "textDocument/didClose" => {
            buffers.remove(uri);
            analyses.remove(uri);
            notices.push(publish(uri, None, Vec::new()));
        }
        _ => return,
    }
    refresh(uri, buffers, analyses, notices);
}

#[doc = "Apply `contentChanges` sequentially to `initial` atomically; return `None` if any entry is malformed or out of bounds."]
fn apply_changes(initial: &str, changes: &[Json], mut cached: Option<&Lines>) -> Option<String> {
    let mut text = initial.to_owned();
    for change in changes {
        let replacement = change.get("text").and_then(Json::str)?;
        match change.get("range") {
            None => {
                if change.get("rangeLength").is_some() {
                    return None;
                }
                text.clear();
                text.push_str(replacement);
                cached = None;
            }
            Some(range) => {
                if let Some(len) = change.get("rangeLength")
                    && read_uinteger(len).is_none()
                {
                    return None;
                }
                let start = range.get("start").and_then(read_position)?;
                let end = range.get("end").and_then(read_position)?;
                if start > end {
                    return None;
                }
                let owned;
                let lines = match cached.take() {
                    Some(lines) => lines,
                    None => {
                        owned = Lines::new(&text);
                        &owned
                    }
                };
                let start_byte = lines.offset(&text, start)?;
                let end_byte = lines.offset(&text, end)?;
                if start_byte > end_byte {
                    return None;
                }
                text.replace_range(start_byte..end_byte, replacement);
            }
        }
    }
    Some(text)
}

fn read_uinteger(value: &Json) -> Option<usize> {
    value
        .integer::<i32>()
        .filter(|&n| n >= 0)
        .map(|n| n as usize)
}

fn read_position(value: &Json) -> Option<Position> {
    Some(Position {
        line: read_uinteger(value.get("line")?)?,
        character: read_uinteger(value.get("character")?)?,
    })
}

fn did_rename_files(
    params: &Json,
    buffers: &Buffers,
    analyses: &mut BTreeMap<String, Analysis>,
    notices: &mut Vec<Json>,
) {
    let Ok(raw_moves) = crate::rename_files::parse_params(params) else {
        return;
    };
    let map = crate::rename_files_paths::RenameMap::from_raw(&raw_moves);
    if map.is_empty() {
        return;
    }
    let manifest_dirs = map.manifest_dirs();
    let mut targets = BTreeSet::new();
    for doc_uri in buffers.keys() {
        let doc_path = file_path(doc_uri);
        let analysis = analyses.get(doc_uri);
        let touched_doc = doc_path.as_deref().is_some_and(|p| map.touches_path(p));
        let in_manifest = doc_path
            .as_deref()
            .map(path_key)
            .is_some_and(|p| manifest_dirs.iter().any(|dir| p.starts_with(dir)));
        let dep_hit = analysis.is_some_and(|a| {
            manifest_dirs.iter().any(|dir| a.graph.depends_under(dir))
                || map.moves.iter().any(|m| {
                    if m.is_dir || m.is_dir_link {
                        a.graph.depends_under(&m.old_entry)
                            || a.graph.depends_under(&m.new_entry)
                            || a.graph.depends_under(&m.old_canon)
                            || a.graph.depends_under(&m.new_canon)
                    } else {
                        a.graph.depends_on(&m.old_entry)
                            || a.graph.depends_on(&m.new_entry)
                            || (m.old_entry == m.old_canon && a.graph.depends_on(&m.old_canon))
                            || (m.new_entry == m.new_canon && a.graph.depends_on(&m.new_canon))
                    }
                })
        });
        let std_hit = doc_path.as_deref().is_some_and(|p| {
            recant_syntax::stdlib_roots(p)
                .iter()
                .any(|root| map.touches_path(root))
        });
        if touched_doc || in_manifest || dep_hit || std_hit {
            targets.insert(doc_uri.clone());
        }
    }
    refresh_targets(targets, buffers, analyses, notices);
}

fn watched_files(
    params: &Json,
    buffers: &Buffers,
    analyses: &mut BTreeMap<String, Analysis>,
    notices: &mut Vec<Json>,
) {
    let Some(changes) = params.get("changes").and_then(Json::array) else {
        return;
    };
    let mut events = Vec::with_capacity(changes.len());
    for entry in changes {
        let Some(uri) = entry.get("uri").and_then(Json::str) else {
            return;
        };
        let Some(kind) = entry
            .get("type")
            .and_then(Json::integer::<i32>)
            .filter(|kind| matches!(kind, 1..=3))
        else {
            return;
        };
        events.push((uri, kind));
    }
    let open_entries: BTreeSet<_> = buffers
        .keys()
        .filter_map(|uri| file_path(uri))
        .map(|path| entry_key(&path))
        .collect();
    let open_targets: BTreeSet<_> = buffers
        .keys()
        .filter_map(|uri| file_path(uri))
        .map(|path| path_key(&path))
        .collect();
    let mut targets = BTreeSet::new();
    for (uri, kind) in events {
        let Some(path) = file_path(uri) else {
            continue;
        };
        if path.file_name().and_then(|name| name.to_str()) == Some("recant.toml") {
            let Some(parent) = path.parent() else {
                continue;
            };
            let dir = path_key(parent);
            for doc_uri in buffers.keys() {
                let inside = file_path(doc_uri)
                    .map(|p| path_key(&p))
                    .is_some_and(|p| p.starts_with(&dir));
                let uses_dir = analyses
                    .get(doc_uri)
                    .is_some_and(|analysis| analysis.graph.depends_under(&dir));
                if inside || uses_dir {
                    targets.insert(doc_uri.clone());
                }
            }
            continue;
        }
        let entry = entry_key(&path);
        let canon = path_key(&path);
        let entry_open = open_entries.contains(&entry);
        let target_open = open_targets.contains(&canon);
        if entry_open && kind == 2 {
            continue;
        }
        for (doc_uri, analysis) in analyses.iter() {
            if !buffers.contains_key(doc_uri) {
                continue;
            }
            let by_canon = !target_open && analysis.graph.depends_on(&canon);
            let by_entry = analysis.graph.depends_on(&entry)
                && if entry_open || (target_open && kind == 2) {
                    !analysis.graph.has_loaded(&canon)
                } else {
                    true
                };
            if by_entry || by_canon {
                targets.insert(doc_uri.clone());
            }
        }
    }
    refresh_targets(targets, buffers, analyses, notices);
}

fn refresh(
    uri: &str,
    buffers: &Buffers,
    analyses: &mut BTreeMap<String, Analysis>,
    notices: &mut Vec<Json>,
) {
    let mut targets = Vec::new();
    if buffers.contains_key(uri) {
        targets.push(uri.to_owned());
    }
    if let Some(path) = file_path(uri) {
        let key = path_key(&path);
        targets.extend(
            analyses
                .iter()
                .filter(|(other, analysis)| {
                    other.as_str() != uri && analysis.graph.depends_on(&key)
                })
                .map(|(uri, _)| uri.clone()),
        );
    }
    refresh_targets(targets, buffers, analyses, notices);
}

fn refresh_targets(
    targets: impl IntoIterator<Item = String>,
    buffers: &Buffers,
    analyses: &mut BTreeMap<String, Analysis>,
    notices: &mut Vec<Json>,
) {
    for target in targets {
        let analysis = Analysis::new(&target, buffers);
        let diagnostics = analysis
            .diagnostics
            .iter()
            .map(|d| features::diagnostic(&analysis, d))
            .collect();
        notices.push(publish(
            &target,
            Some(buffers[&target].version),
            diagnostics,
        ));
        analyses.insert(target, analysis);
    }
}

fn version(document: &Json) -> Option<i32> {
    document.get("version")?.integer()
}

fn publish(uri: &str, version: Option<i32>, diagnostics: Vec<Json>) -> Json {
    let uri = string(uri);
    let diagnostics = Json::Array(diagnostics);
    let params = match version {
        Some(version) => object([
            ("uri", uri),
            ("version", number(version)),
            ("diagnostics", diagnostics),
        ]),
        None => object([("uri", uri), ("diagnostics", diagnostics)]),
    };
    notification("textDocument/publishDiagnostics", params)
}
