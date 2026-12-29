use crate::normalize::{
    compute_params_hash, field, normalize_params, normalized_hash, strings, text,
};
use crate::schema::record;
use crate::store::Store;
use anyhow::{Context, Result, ensure};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::Path;

fn folded(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect()
}

fn matches_condition(params: &Value, cond: &Value) -> Result<bool> {
    let lookup = |alias: &str| params.get(alias.trim().to_lowercase());
    let value = match &cond["field"] {
        Value::String(name) => lookup(name),
        Value::Array(names) => names.iter().filter_map(Value::as_str).find_map(lookup),
        _ => anyhow::bail!("invalid match rule field"),
    };
    let Some(value) = value else { return Ok(false) };
    if let Some(target) = cond.get("eq") {
        return Ok(match (value, target) {
            (Value::String(a), Value::String(b)) => a.trim().to_lowercase() == b.to_lowercase(),
            (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
            _ => value == target,
        });
    }
    if let Some(pat) = cond.get("contains") {
        let needle = folded(pat.as_str().context("contains requires a string")?);
        return Ok(
            !needle.is_empty() && value.as_str().is_some_and(|s| folded(s).contains(&needle))
        );
    }
    for op in ["gte", "lte", "gt", "lt"] {
        if let Some(v) = cond.get(op) {
            let Some(n) = value.as_f64() else {
                return Ok(false);
            };
            let t = v
                .as_f64()
                .or_else(|| v.as_str()?.parse().ok())
                .context("invalid numeric threshold")?;
            return Ok(match op {
                "gte" => n >= t,
                "lte" => n <= t,
                "gt" => n > t,
                _ => n < t,
            });
        }
    }
    anyhow::bail!("unknown match rule operator")
}

fn match_rules(params: &Value, measured: &Value, reasons: &mut Vec<String>) -> Result<()> {
    let Some(rules) = measured.get("match_rules") else {
        return Ok(());
    };
    for (idx, rule) in rules
        .as_array()
        .context("match_rules must be an array")?
        .iter()
        .enumerate()
    {
        let conditions = rule["all"].as_array().context("invalid match rule")?;
        ensure!(!conditions.is_empty(), "empty match rule");
        let mut hit = true;
        for cond in conditions {
            hit &= matches_condition(params, cond)?;
        }
        if hit {
            let label = rule["name"]
                .as_str()
                .map_or_else(|| format!("rule_{idx}"), String::from);
            let reason = format!("rule:{label}");
            if !reasons.contains(&reason) {
                reasons.push(reason);
            }
        }
    }
    Ok(())
}

fn specific(tags: &[String]) -> BTreeSet<String> {
    tags.iter()
        .map(|s| s.trim().to_lowercase())
        .filter(|t| !t.is_empty() && !include_str!("stop_tags.txt").lines().any(|s| s == t))
        .collect()
}

fn failures(db: &Connection, hash: &str, exclude: &str) -> Result<Vec<Value>> {
    let mut failed = vec![];
    if hash.is_empty() {
        return Ok(failed);
    }
    let sql = r#"SELECT run_id,verdict,domain,created_at,notes,params_hash,params_json
        FROM runs WHERE verdict IN ('FAIL','BLOCK','RUNAWAY') AND run_id!=?1
        AND (params_hash=?2 OR instr(params_json,'"options":')>0)
        ORDER BY created_at DESC"#;
    let mut stmt = db.prepare(sql)?;
    for row in stmt.query_map([exclude, hash], record)? {
        let mut row = row?;
        if row["params_hash"] != hash
            && compute_params_hash(&field(&row, "params", json!({}))?)? != hash
        {
            continue;
        }
        row.as_object_mut().unwrap().remove("params_hash");
        row.as_object_mut().unwrap().remove("params_json");
        failed.push(row);
    }
    Ok(failed)
}

pub fn check(
    db: &Connection,
    domain: &str,
    params: Option<&Value>,
    tags: &[String],
    exclude: &str,
) -> Result<Value> {
    let clean = normalize_params(params.unwrap_or(&json!({})))?;
    ensure!(clean.is_object(), "params must be an object");
    let hash = if params.is_none() {
        String::new()
    } else {
        normalized_hash(&clean)?
    };
    let failed = failures(db, &hash, exclude)?;
    let ids: BTreeSet<_> = failed.iter().map(|v| text(v, "run_id")).collect();
    let requested = specific(tags);
    let mut dead = vec![];
    let mut stmt=db.prepare("SELECT card_id,domain,title,root_cause,reopen_condition,evidence_ids_json,measured_json,tags_json
        FROM cards WHERE kind='DEAD' ORDER BY card_id")?;
    for row in stmt.query_map([], record)? {
        let row = row?;
        let mut evidence = strings(&row, "evidence_ids")?;
        evidence.sort();
        let mut reasons: Vec<_> = evidence
            .iter()
            .filter(|id| ids.contains(id.as_str()))
            .map(|id| format!("evidence_run:{id}"))
            .collect();
        if domain.is_empty() || text(&row, "domain").to_lowercase() == domain.to_lowercase() {
            match_rules(&clean, &field(&row, "measured", json!({}))?, &mut reasons)?;
            let card_tags = specific(&strings(&row, "tags")?);
            let hits: Vec<_> = requested
                .intersection(&card_tags)
                .take(4)
                .cloned()
                .collect();
            if hits.len() >= 2 {
                reasons.push(format!("tags:{}", hits.join("+")));
            }
        }
        if !reasons.is_empty() {
            dead.push(
                json!({"card_id":row["card_id"],"domain":row["domain"],"title":row["title"],
              "root_cause":row["root_cause"],"reopen_condition":row["reopen_condition"],
              "evidence_ids":evidence,"matched_on":reasons}),
            );
        }
    }
    Ok(
        json!({"blocked":!failed.is_empty() || !dead.is_empty(),"params_hash":hash,"failed_runs":failed,"dead_cards":dead}),
    )
}

#[doc = "Reconcile a store and report failed runs and applicable DEAD cards under one lock."]
pub fn check_retry(root: &Path, domain: &str, params: &Value, tags: &[String]) -> Result<Value> {
    let store = Store::open(root, false)?;
    check(&store.conn, domain, Some(params), tags, "")
}

pub fn brief(result: &Value, domain: &str) -> String {
    let blocked = result["blocked"] == true;
    let status = if blocked { "BLOCKED" } else { "CLEAR" };
    let hash = match text(result, "params_hash") {
        "" => "none",
        s => s,
    };
    let domain = if domain.is_empty() { "any" } else { domain };
    let mut lines = vec![format!(
        "CHECK-RETRY {status} (domain={domain}, params_hash={hash})."
    )];
    if !blocked {
        lines.push("No failed run or DEAD card matches this request.".into());
    }
    for r in result["failed_runs"].as_array().unwrap() {
        let notes = match text(r, "notes") {
            "" => "no notes",
            s => s,
        };
        lines.push(format!(
            "- Prior failed run: {} [{}] ({}) — {notes}",
            text(r, "run_id"),
            text(r, "verdict"),
            text(r, "domain")
        ));
    }
    for c in result["dead_cards"].as_array().unwrap() {
        let reasons = c["matched_on"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", ");
        lines.push(format!(
            "- Active DEAD card: {} [{}] {} (matched: {reasons}).",
            text(c, "card_id"),
            text(c, "domain"),
            text(c, "title")
        ));
        lines.push(format!("  Reopen only if: {}", text(c, "reopen_condition")));
    }
    lines.join("\n")
}
