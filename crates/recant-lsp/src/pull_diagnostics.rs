#![doc = "LSP 3.17 pull diagnostics (`textDocument/diagnostic` and `workspace/diagnostic`)."]

use crate::analysis::Analysis;
use crate::features;
use crate::handlers::{Fault, INVALID_PARAMS};
use crate::imports::Buffers;
use crate::json::{Json, number, object, string};
use std::collections::BTreeMap;

#[doc = "The `diagnosticProvider` server capability object."]
pub(crate) fn capability() -> Json {
    object([
        ("interFileDependencies", Json::Bool(true)),
        ("workspaceDiagnostics", Json::Bool(true)),
    ])
}

#[doc = "Serve a `textDocument/diagnostic` request for an open or unopened document."]
pub(crate) fn document(doc: Option<&Analysis>, params: &Json) -> Result<Json, Fault> {
    let previous = optional_string(params, "previousResultId")?;
    let _ = optional_string(params, "identifier")?;
    let Some(doc) = doc else {
        return Ok(object([
            ("kind", string("full")),
            ("items", Json::Array(Vec::new())),
        ]));
    };
    let items = encoded_items(doc);
    let result_id = fingerprint(&items);
    if previous == Some(result_id.as_str()) {
        Ok(object([
            ("kind", string("unchanged")),
            ("resultId", string(&result_id)),
        ]))
    } else {
        Ok(object([
            ("kind", string("full")),
            ("resultId", string(&result_id)),
            ("items", items),
        ]))
    }
}

#[doc = "Serve a `workspace/diagnostic` request across all open documents in URI order."]
pub(crate) fn workspace(
    analyses: &BTreeMap<String, Analysis>,
    buffers: &Buffers,
    params: &Json,
) -> Result<Json, Fault> {
    if !matches!(params, Json::Object(_)) {
        return Err(INVALID_PARAMS);
    }
    let _ = optional_string(params, "identifier")?;
    let mut previous = BTreeMap::new();
    match params.get("previousResultIds") {
        None | Some(Json::Null) => {}
        Some(Json::Array(entries)) => {
            for entry in entries {
                let uri = entry.get("uri").and_then(Json::str).ok_or(INVALID_PARAMS)?;
                let value = entry
                    .get("value")
                    .and_then(Json::str)
                    .ok_or(INVALID_PARAMS)?;
                previous.insert(uri, value);
            }
        }
        Some(_) => return Err(INVALID_PARAMS),
    }
    let mut reports = Vec::with_capacity(analyses.len());
    for (uri, doc) in analyses {
        let version = buffers.get(uri).map_or(Json::Null, |b| number(b.version));
        let items = encoded_items(doc);
        let result_id = fingerprint(&items);
        if previous.get(uri.as_str()) == Some(&result_id.as_str()) {
            reports.push(object([
                ("uri", string(uri)),
                ("version", version),
                ("kind", string("unchanged")),
                ("resultId", string(&result_id)),
            ]));
        } else {
            reports.push(object([
                ("uri", string(uri)),
                ("version", version),
                ("kind", string("full")),
                ("resultId", string(&result_id)),
                ("items", items),
            ]));
        }
    }
    Ok(object([("items", Json::Array(reports))]))
}

fn optional_string<'a>(params: &'a Json, key: &str) -> Result<Option<&'a str>, Fault> {
    match params.get(key) {
        None | Some(Json::Null) => Ok(None),
        Some(Json::String(value)) => Ok(Some(value.as_str())),
        Some(_) => Err(INVALID_PARAMS),
    }
}

fn encoded_items(doc: &Analysis) -> Json {
    Json::Array(
        doc.diagnostics
            .iter()
            .map(|d| features::diagnostic(doc, d))
            .collect(),
    )
}

fn fingerprint(items: &Json) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &byte in items.encode().as_bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x00000100000001b3);
    }
    format!("{hash:016x}")
}
