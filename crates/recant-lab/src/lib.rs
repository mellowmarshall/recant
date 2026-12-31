#![doc = "Persistent research memory and fail-closed experiment retry checks."]

mod catalog;
mod cli;
mod engine1;
mod engine3;
mod guard;
mod ingest;
mod normalize;
mod query;
mod rebuild;
mod reports;
mod retry;
mod rules;
mod schema;
mod store;

use anyhow::Result;
use guard::Update;
use normalize::{field, text};
use schema::Table;
use serde_json::{Value, json};
use std::path::Path;
use store::Store;

pub use cli::run;
pub use ingest::{ingest, virtual_lab_params, virtual_lab_variant};
pub use normalize::{compute_params_hash, normalize_params};
pub use query::Filters;
pub use rebuild::rebuild;
pub use retry::{RetryScreen, check_retry};
pub use schema::meaningful as validate_reopen_reason;

fn host() -> Result<String> {
    Ok(hostname::get()?.to_string_lossy().into_owned())
}

#[doc = "Initialize an empty store or reconcile an existing one."]
pub fn init(root: &Path) -> Result<Value> {
    Ok(Store::open(root, true)?.info())
}

#[doc = "Log a run and return retry warnings from the same locked snapshot. A reason explicitly authorizes reopening."]
pub fn log_run(
    root: &Path,
    raw: Value,
    tags: &[String],
    reopen_reason: Option<&str>,
) -> Result<Value> {
    let mut store = Store::open(root, true)?;
    let params = field(&raw, "params", json!({}))?;
    let warnings = retry::check(
        &store.conn,
        text(&raw, "domain"),
        Some(&params),
        tags,
        text(&raw, "run_id"),
    )?;
    let mut result = store.log(Table::Runs, raw, Update::manual(reopen_reason))?;
    result["warnings"] = warnings;
    Ok(result)
}

#[doc = "Enforce retry blocks and failed-run preservation atomically under one store lock before persisting a run."]
pub fn log_run_strict(
    root: &Path,
    raw: Value,
    tags: &[String],
    reopen_reason: Option<&str>,
) -> Result<Value> {
    log_run_strict_with_extra_screens(root, raw, &[], tags, reopen_reason)
}

#[doc = "Atomically enforce retry blocks on primary params and every extra screen set under one store lock before persisting a run."]
pub fn log_run_strict_with_extra_screens(
    root: &Path,
    mut raw: Value,
    extra_params: &[Value],
    tags: &[String],
    reopen_reason: Option<&str>,
) -> Result<Value> {
    let reason = reopen_reason.map(schema::meaningful).transpose()?;
    let mut store = Store::open_strict(root, true)?;
    let run_id = text(&raw, "run_id").to_owned();
    let params = field(&raw, "params", json!({}))?;
    let mut warnings = retry::check(&store.conn, text(&raw, "domain"), Some(&params), tags, "")?;
    for extra in extra_params {
        let extra_warn = retry::check(&store.conn, "", Some(extra), tags, "")?;
        if extra_warn["blocked"] == true {
            warnings["blocked"] = json!(true);
        }
        for (arr_key, id_key) in [("dead_cards", "card_id"), ("failed_runs", "run_id")] {
            let mut merged = warnings[arr_key].as_array().cloned().unwrap_or_default();
            for item in extra_warn[arr_key].as_array().into_iter().flatten() {
                let id = text(item, id_key);
                if !merged.iter().any(|existing| text(existing, id_key) == id) {
                    merged.push(item.clone());
                }
            }
            warnings[arr_key] = Value::Array(merged);
        }
    }
    let existing_failed = Table::Runs
        .existing(&store.conn, &raw)?
        .is_some_and(|row| schema::failed(text(&row, "verdict")));
    if (warnings["blocked"] == true || existing_failed) && reason.is_none() {
        let cards: Vec<_> = warnings["dead_cards"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| c["card_id"].as_str())
            .collect();
        let runs: Vec<_> = warnings["failed_runs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| r["run_id"].as_str())
            .collect();
        anyhow::bail!(
            "refusing to log {run_id}: blocked by DEAD cards {cards:?}, failed runs {runs:?}, or existing failed run_id without --reopen-reason"
        );
    }
    if let Some(ref cleaned) = reason
        && warnings["blocked"] == true
        && !existing_failed
    {
        raw["notes"] = format!("{} [reopened: {cleaned}]", text(&raw, "notes"))
            .trim()
            .into();
    }
    let mut result = store.log(Table::Runs, raw, Update::manual(reason.as_deref()))?;
    result["warnings"] = warnings;
    Ok(result)
}

#[doc = "Create or edit a card. A reason explicitly authorizes reopening."]
pub fn log_card(root: &Path, raw: Value, reopen_reason: Option<&str>) -> Result<Value> {
    Store::open(root, true)?.log(Table::Cards, raw, Update::manual(reopen_reason))
}

#[doc = "Add or update a typed provenance edge."]
pub fn link(root: &Path, raw: Value) -> Result<Value> {
    Store::open(root, true)?.log(Table::Edges, raw, Update::default())
}

#[doc = "Return matching cards, runs and incident edges."]
pub fn query(root: &Path, filters: &Filters) -> Result<Value> {
    filters.query(&Store::open(root, false)?.conn)
}

#[doc = "Count the current records and cards of each kind."]
pub fn stats(root: &Path) -> Result<Value> {
    query::stats(&Store::open(root, false)?.conn)
}

#[doc = "Write each live card to a separate JSON file in the destination directory."]
pub fn export_cards(root: &Path, dir: &Path) -> Result<Value> {
    Store::open(root, false)?.export(dir)
}

#[cfg(test)]
mod strict_extra_tests {
    use super::*;
    use std::sync::mpsc;
    use std::thread;
    use tempfile::tempdir;

    #[test]
    fn extra_screen_dead_card_committed_under_lock_contention_blocks_atomic_log() {
        let dir = tempdir().unwrap();
        let root = dir.path().to_path_buf();
        init(&root).unwrap();

        let (locked_tx, locked_rx) = mpsc::sync_channel(0);
        let (done_tx, done_rx) = mpsc::sync_channel(0);
        let writer_root = root.clone();
        let writer = thread::spawn(recant_meter::carry(move || {
            let mut store = Store::open_strict(&writer_root, true).unwrap();
            locked_tx.send(()).unwrap();
            thread::sleep(std::time::Duration::from_millis(120));
            store
                .log(
                    Table::Cards,
                    json!({
                        "card_id": "CONCURRENT-TT-DEAD",
                        "domain": "simulation",
                        "kind": "DEAD",
                        "title": "Concurrent TT corner DEAD card",
                        "summary": "Committed while logger waited on store lock",
                        "reopen_condition": "Raise startup transconductance above 80 mS",
                        "measured": {"match_rules": [{"all": [
                            {"field": "mode", "eq": "silicon_codesign"},
                            {"field": "corner", "eq": "TT"},
                            {"field": "gm_start_s", "lte": 0.08}
                        ]}]}
                    }),
                    Update::manual(None),
                )
                .unwrap();
            drop(store);
            done_tx.send(()).unwrap();
        }));

        locked_rx.recv().unwrap();
        let run = json!({
            "run_id": "concurrent-run-1",
            "domain": "simulation",
            "verdict": "PASS",
            "params": {"mode": "silicon_codesign", "corner": "TT,SS,FF", "gm_start_s": 0.08}
        });
        let extra = vec![
            json!({"mode": "silicon_codesign", "corner": "TT", "gm_start_s": 0.08}),
            json!({"mode": "silicon_codesign", "corner": "SS", "gm_start_s": 0.0624}),
            json!({"mode": "silicon_codesign", "corner": "FF", "gm_start_s": 0.0944}),
        ];
        let err = log_run_strict_with_extra_screens(&root, run, &extra, &[], None).unwrap_err();
        done_rx.recv().unwrap();
        writer.join().unwrap();
        assert!(err.to_string().contains("CONCURRENT-TT-DEAD"), "{err:#}");
        assert_eq!(stats(&root).unwrap()["runs"], 0);
    }
}
