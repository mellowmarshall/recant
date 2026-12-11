#![doc = "LSP 3.17 `textDocument/semanticTokens/full/delta` result cache and diff encoder."]

use crate::analysis::Analysis;
use crate::handlers::{Fault, INVALID_PARAMS};
use crate::json::{Json, number, object, string};
use crate::semantic_tokens;
use std::collections::BTreeMap;

const MAX_HISTORY_PER_URI: usize = 4;

#[doc = "Per-document bounded history of encoded semantic token arrays keyed by `resultId`."]
#[derive(Default)]
pub(crate) struct Cache {
    next_id: u64,
    by_uri: BTreeMap<String, Vec<(String, Vec<usize>)>>,
}

impl Cache {
    #[doc = "Serve `textDocument/semanticTokens/full` for an open document and cache its result."]
    pub(crate) fn full(&mut self, uri: &str, doc: &Analysis) -> Json {
        let data = semantic_tokens::data(doc, None);
        let result_id = self.record(uri, data.clone());
        full_response(result_id, &data)
    }

    #[doc = "Serve `textDocument/semanticTokens/full/delta` for an open or unopened document."]
    pub(crate) fn delta(
        &mut self,
        uri: &str,
        doc: Option<&Analysis>,
        params: &Json,
    ) -> Result<Json, Fault> {
        let previous_id = params
            .get("previousResultId")
            .and_then(Json::str)
            .ok_or(INVALID_PARAMS)?;
        let Some(doc) = doc else {
            return Ok(object([("data", Json::Array(Vec::new()))]));
        };
        let new_data = semantic_tokens::data(doc, None);
        if let Some(old_data) = self.lookup(uri, previous_id) {
            if old_data == new_data {
                self.promote(uri, previous_id);
                return Ok(object([
                    ("resultId", string(previous_id)),
                    ("edits", Json::Array(Vec::new())),
                ]));
            }
            let edits = compute_edits(&old_data, &new_data);
            let result_id = self.record(uri, new_data);
            return Ok(object([
                ("resultId", string(result_id)),
                ("edits", Json::Array(edits)),
            ]));
        }
        let result_id = self.record(uri, new_data.clone());
        Ok(full_response(result_id, &new_data))
    }

    #[doc = "Drop cached semantic token results for `uri` when the document closes."]
    pub(crate) fn evict(&mut self, uri: &str) {
        self.by_uri.remove(uri);
    }

    fn lookup(&self, uri: &str, result_id: &str) -> Option<Vec<usize>> {
        self.by_uri
            .get(uri)?
            .iter()
            .rev()
            .find(|(id, _)| id == result_id)
            .map(|(_, data)| data.clone())
    }

    fn promote(&mut self, uri: &str, result_id: &str) {
        let Some(entries) = self.by_uri.get_mut(uri) else {
            return;
        };
        if let Some(pos) = entries.iter().position(|(id, _)| id == result_id) {
            let item = entries.remove(pos);
            entries.push(item);
        }
    }

    fn record(&mut self, uri: &str, data: Vec<usize>) -> String {
        self.next_id += 1;
        let id = self.next_id.to_string();
        let entries = self.by_uri.entry(uri.to_owned()).or_default();
        entries.push((id.clone(), data));
        if entries.len() > MAX_HISTORY_PER_URI {
            let extra = entries.len() - MAX_HISTORY_PER_URI;
            entries.drain(0..extra);
        }
        id
    }
}

fn full_response(result_id: String, data: &[usize]) -> Json {
    object([("resultId", string(result_id)), ("data", encode_data(data))])
}

fn encode_data(data: &[usize]) -> Json {
    Json::Array(data.iter().copied().map(number).collect())
}

#[doc = "Compute a minimal single-hunk `SemanticTokensEdit` list transforming `old` into `new`."]
fn compute_edits(old: &[usize], new: &[usize]) -> Vec<Json> {
    let prefix = old
        .iter()
        .zip(new.iter())
        .take_while(|(a, b)| a == b)
        .count();
    if prefix == old.len() && prefix == new.len() {
        return Vec::new();
    }
    let old_tail = &old[prefix..];
    let new_tail = &new[prefix..];
    let suffix = old_tail
        .iter()
        .rev()
        .zip(new_tail.iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let delete_count = old_tail.len() - suffix;
    let inserted = &new_tail[..new_tail.len() - suffix];
    let edit = if inserted.is_empty() {
        object([
            ("start", number(prefix)),
            ("deleteCount", number(delete_count)),
        ])
    } else {
        object([
            ("start", number(prefix)),
            ("deleteCount", number(delete_count)),
            ("data", encode_data(inserted)),
        ])
    };
    vec![edit]
}
