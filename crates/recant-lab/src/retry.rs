use crate::normalize::{field, normalize_params, normalized_hash, strings, text};
use crate::schema::{Table, record};
use crate::store::Store;
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

fn specific(tags: &[String]) -> BTreeSet<String> {
    tags.iter()
        .map(|s| s.trim().to_lowercase())
        .filter(|t| !t.is_empty() && !include_str!("stop_tags.txt").lines().any(|s| s == t))
        .collect()
}

const FAILED_RUNS: &str = "SELECT run_id,verdict,domain,created_at,notes
        FROM runs WHERE params_hash=?1 AND verdict IN ('FAIL','BLOCK','RUNAWAY') AND run_id!=?2
        ORDER BY created_at DESC";

pub(crate) const FAILURE_KEYS: &str =
    "SELECT params_hash,run_id FROM runs WHERE verdict IN ('FAIL','BLOCK','RUNAWAY')";

fn failures(db: &Connection, hash: &str, exclude: &str) -> Result<Vec<Value>> {
    if hash.is_empty() {
        return Ok(vec![]);
    }
    let mut stmt = db.prepare(FAILED_RUNS)?;
    Ok(stmt
        .query_map([hash, exclude], record)?
        .collect::<rusqlite::Result<_>>()?)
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
            let measured = field(&row, "measured", json!({}))?;
            for rule in crate::rules::parse(&measured)? {
                if rule.matches(&clean) && !reasons.contains(&rule.reason) {
                    reasons.push(rule.reason);
                }
            }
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

#[doc = "Read-only snapshot for checking many untagged proposals across all domains."]
pub struct RetryScreen {
    failed: BTreeSet<String>,
    rules: Vec<crate::rules::Rule>,
}

impl RetryScreen {
    #[doc = "Read failure keys and compile every DEAD rule in one SQLite transaction."]
    pub fn open(path: &Path) -> Result<Self> {
        let mut db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.busy_timeout(Duration::from_secs(10))?;
        let tx = db.transaction()?;
        let root = path.parent().context("missing lab root")?;
        for table in [Table::Runs, Table::Cards] {
            let offset = table.offset(&tx)?;
            let path = table.mirror(root);
            let meta = path.metadata().with_context(|| {
                format!(
                    "required mirror {} unavailable, run rebuild",
                    path.display()
                )
            })?;
            ensure!(
                meta.is_file()
                    && Some(meta.len()) == offset
                    && (meta.len() > 0 || table.count(&tx)? == 0),
                "{} out of sync, run check-retry or rebuild",
                path.display()
            );
        }
        let failed = tx
            .prepare(FAILURE_KEYS)?
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let mut rules = vec![];
        let mut cards = tx.prepare("SELECT measured_json FROM cards WHERE kind='DEAD'")?;
        for measured in cards.query_map([], |row| row.get::<_, String>(0))? {
            let data: Value = serde_json::from_str(&measured?)?;
            ensure!(
                data.is_object(),
                "expected DEAD measurements to be an object"
            );
            rules.extend(crate::rules::parse(&data)?);
        }
        Ok(Self { failed, rules })
    }

    #[doc = "Block a previous failure or a match against any DEAD rule."]
    pub fn blocked(&self, params: &Value) -> Result<bool> {
        ensure!(params.is_object(), "params must be an object");
        let clean = normalize_params(params)?;
        Ok(self.rules.iter().any(|rule| rule.matches(&clean))
            || (!self.failed.is_empty() && self.failed.contains(&normalized_hash(&clean)?)))
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::log_run;
    use tempfile::tempdir;

    #[test]
    fn screen_waits_for_an_exclusive_writer() {
        use std::{sync::mpsc, thread, time::Instant};

        let dir = tempdir().unwrap();
        let params = json!({"vb":1});
        let run = json!({"run_id":"held","domain":"test","verdict":"BLOCK","params":params});
        log_run(dir.path(), run, &[], None).unwrap();
        let path = dir.path().join("lab.db");
        let writer = Connection::open(&path).unwrap();
        writer
            .pragma_update(None, "journal_mode", "DELETE")
            .unwrap();
        let (locked, wait) = mpsc::sync_channel(0);
        let handle = thread::spawn(recant_meter::carry(move || {
            writer.execute_batch("BEGIN EXCLUSIVE").unwrap();
            locked.send(()).unwrap();
            thread::sleep(Duration::from_millis(250));
            writer.execute_batch("COMMIT").unwrap();
        }));
        wait.recv().unwrap();
        let start = Instant::now();
        let screen = RetryScreen::open(&path);
        let elapsed = start.elapsed();
        handle.join().unwrap();
        assert!(screen.unwrap().blocked(&params).unwrap());
        assert!(elapsed >= Duration::from_millis(200), "{elapsed:?}");
    }

    #[test]
    fn screen_uses_verdict_index() {
        let dir = tempdir().unwrap();
        let store = Store::open(dir.path(), true).unwrap();
        let plan: String = store
            .conn
            .query_row(&format!("EXPLAIN QUERY PLAN {FAILURE_KEYS}"), [], |row| {
                row.get(3)
            })
            .unwrap();
        assert!(plan.contains("idx_runs_verdict"), "{plan}");
    }

    #[test]
    fn zero_spellings_share_the_indexed_failure_key() {
        let zero: Value = serde_json::from_str(r#"{"vb":-0}"#).unwrap();
        for (recorded, proposed) in [(zero.clone(), json!({"vb":0})), (json!({"vb":0}), zero)] {
            let dir = tempdir().unwrap();
            let root = dir.path();
            let raw = json!({"run_id":"z","domain":"test","verdict":"FAIL","params":recorded});
            log_run(root, raw, &[], None).unwrap();
            let result = check_retry(root, "test", &proposed, &[]).unwrap();
            assert_eq!(result["blocked"], true);
            let store = Store::open(root, false).unwrap();
            let mut stmt = store
                .conn
                .prepare(&format!("EXPLAIN QUERY PLAN {FAILED_RUNS}"))
                .unwrap();
            let plan = stmt
                .query_map([text(&result, "params_hash"), ""], |row| {
                    row.get::<_, String>(3)
                })
                .unwrap()
                .collect::<rusqlite::Result<Vec<_>>>()
                .unwrap();
            assert!(
                plan.iter()
                    .any(|step| step.contains("idx_runs_params_hash")),
                "{plan:?}"
            );
        }
    }
}
