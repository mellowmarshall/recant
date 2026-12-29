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
    mut raw: Value,
    tags: &[String],
    reopen_reason: Option<&str>,
) -> Result<Value> {
    let reason = reopen_reason.map(schema::meaningful).transpose()?;
    let mut store = Store::open_strict(root, true)?;
    let run_id = text(&raw, "run_id").to_owned();
    let params = field(&raw, "params", json!({}))?;
    let warnings = retry::check(&store.conn, text(&raw, "domain"), Some(&params), tags, "")?;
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
