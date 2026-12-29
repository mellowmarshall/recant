use crate::normalize::{canonical, field, strings, text};
use crate::schema::{Table, failed, meaningful};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[derive(Default, Clone, Copy)]
pub struct Update<'a> {
    pub preserve: bool,
    pub force: bool,
    pub reason: &'a str,
}

impl<'a> Update<'a> {
    pub fn manual(reason: Option<&'a str>) -> Self {
        Self {
            preserve: false,
            force: reason.is_some(),
            reason: reason.unwrap_or_default(),
        }
    }
}

pub fn merge_card(old: &Value, raw: &mut Value) {
    for (k, v) in old.as_object().unwrap() {
        let keep = if let Some(name) = k.strip_suffix("_json") {
            raw.get(name).is_none() && raw.get(k).is_none()
        } else {
            k != "updated_at" && raw[k].is_null()
        };
        if keep {
            raw[k] = v.clone();
        }
    }
}

fn rules(card: &Value) -> Result<BTreeSet<String>> {
    let measured = field(card, "measured", json!({}))?;
    measured["match_rules"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| r["all"].is_array())
        .map(|r| canonical(&r["all"]))
        .collect()
}

pub fn check(table: Table, old: &Value, new: &mut Value, update: Update<'_>) -> Result<()> {
    match table {
        Table::Runs if failed(text(old, "verdict")) => {
            if failed(text(new, "verdict"))
                && new["params_hash"] == old["params_hash"]
                && new["params_json"] == old["params_json"]
                && new["metrics_json"] == old["metrics_json"]
                && new["notes"] == old["notes"]
                && new["artifact_paths_json"] == old["artifact_paths_json"]
            {
                return Ok(());
            }
            ensure!(
                update.force,
                "refusing to weaken failed run {} without --force and --reopen-reason",
                old["run_id"]
            );
            let reason = meaningful(update.reason)?;
            new["notes"] = format!("{} [reopened: {reason}]", text(new, "notes"))
                .trim()
                .into();
        }
        Table::Cards if old["kind"] == "DEAD" => {
            let tags = strings(new, "tags")?;
            let evidence = strings(new, "evidence_ids")?;
            if new["kind"] == "DEAD"
                && text(old, "domain").to_lowercase() == text(new, "domain").to_lowercase()
                && strings(old, "tags")?.iter().all(|t| tags.contains(t))
                && strings(old, "evidence_ids")?
                    .iter()
                    .all(|id| evidence.contains(id))
                && rules(old)?.is_subset(&rules(new)?)
            {
                return Ok(());
            }
            ensure!(
                update.force,
                "refusing to weaken DEAD card {} without --force and --reopen-reason",
                old["card_id"]
            );
            let reason = meaningful(update.reason)?;
            if new["kind"] != "DEAD" {
                new["reopen_condition"] = reason.into();
            }
        }
        _ => {}
    }
    Ok(())
}
