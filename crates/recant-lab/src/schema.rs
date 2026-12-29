use crate::normalize::{canonical, digest, field, scalar_text, stored_params, strings, text};
use anyhow::{Result, ensure};
use rusqlite::{Connection, OptionalExtension, Row, params_from_iter};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use unicode_general_category::{GeneralCategory, get_general_category};

pub const SCHEMA: &str = include_str!("schema.sql");
pub const TABLES: [Table; 3] = [Table::Runs, Table::Cards, Table::Edges];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Table {
    Runs,
    Cards,
    Edges,
}

impl Table {
    pub fn name(self) -> &'static str {
        match self {
            Self::Runs => "runs",
            Self::Cards => "cards",
            Self::Edges => "edges",
        }
    }

    pub fn mirror(self, root: &Path) -> PathBuf {
        root.join(format!("lab_{}.jsonl", self.name()))
    }

    pub fn stamp(self) -> &'static str {
        if self == Self::Cards {
            "updated_at"
        } else {
            "created_at"
        }
    }

    pub fn count(self, conn: &Connection) -> Result<i64> {
        Ok(
            conn.query_row(&format!("SELECT count(*) FROM {}", self.name()), [], |r| {
                r.get(0)
            })?,
        )
    }

    pub fn offset(self, conn: &Connection) -> Result<Option<u64>> {
        let key = format!("{}_offset", self.name());
        let s: Option<String> = conn
            .query_row("SELECT value FROM store_meta WHERE key=?", [key], |row| {
                row.get(0)
            })
            .optional()?;
        Ok(s.map(|x| x.parse()).transpose()?)
    }

    pub fn set_offset(self, conn: &Connection, n: u64) -> Result<()> {
        conn.execute(
            "INSERT OR REPLACE INTO store_meta(key,value) VALUES (?,?)",
            [format!("{}_offset", self.name()), n.to_string()],
        )?;
        Ok(())
    }

    pub fn existing(self, conn: &Connection, v: &Value) -> Result<Option<Value>> {
        let row = match self {
            Self::Runs => conn.query_row(
                "SELECT * FROM runs WHERE run_id=?",
                [text(v, "run_id")],
                record,
            ),
            Self::Cards => conn.query_row(
                "SELECT * FROM cards WHERE card_id=?",
                [text(v, "card_id")],
                record,
            ),
            Self::Edges => conn.query_row(
                "SELECT * FROM edges WHERE src_id=? AND dst_id=? AND relation=?",
                [
                    text(v, "src_id"),
                    text(v, "dst_id"),
                    &text(v, "relation").to_uppercase(),
                ],
                record,
            ),
        };
        Ok(row.optional()?)
    }

    pub fn put(self, conn: &Connection, v: &Value) -> Result<()> {
        let obj = v.as_object().unwrap();
        let cols = obj.keys().map(String::as_str).collect::<Vec<_>>().join(",");
        let sql = format!(
            "INSERT OR REPLACE INTO {} ({cols}) VALUES ({})",
            self.name(),
            vec!["?"; obj.len()].join(",")
        );
        conn.execute(
            &sql,
            params_from_iter(obj.values().map(|x| x.as_str().unwrap())),
        )?;
        Ok(())
    }

    pub fn normalize(self, raw: &Value, now: &str, replay: bool) -> Result<Value> {
        ensure!(raw.is_object(), "expected JSON object");
        let mut v = match self {
            Self::Runs => run(raw, replay)?,
            Self::Cards => card(raw)?,
            Self::Edges => edge(raw)?,
        };
        let stamp = self.stamp();
        v[stamp] = Value::from(match text(raw, stamp) {
            "" => now,
            s => s,
        });
        Ok(v)
    }
}

pub fn now(conn: &Connection) -> Result<String> {
    Ok(
        conn.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%SZ','now')", [], |r| {
            r.get(0)
        })?,
    )
}

pub fn record(row: &Row<'_>) -> rusqlite::Result<Value> {
    let mut v = json!({});
    for (i, name) in row.as_ref().column_names().enumerate() {
        v[name] = Value::String(row.get(i)?);
    }
    Ok(v)
}

pub fn unpack(row: &Value) -> Result<Value> {
    let mut result = json!({});
    for (k, v) in row.as_object().unwrap() {
        if let Some(key) = k.strip_suffix("_json") {
            result[key] = serde_json::from_str(text(row, k))?;
        } else {
            result[k] = v.clone();
        }
    }
    Ok(result)
}

#[doc = "Validate a non-placeholder reopen condition or reason (>= 8 alphanumeric characters after stripping Unicode control and format characters)."]
pub fn meaningful(value: &str) -> Result<String> {
    let cleaned: String = value
        .chars()
        .filter(|&c| {
            !matches!(
                get_general_category(c),
                GeneralCategory::Control | GeneralCategory::Format
            )
        })
        .collect();
    let compact: String = cleaned
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '-' | '_' | '.'))
        .collect();
    ensure!(
        cleaned.chars().filter(|c| c.is_alphanumeric()).count() >= 8
            && !matches!(
                compact.as_str(),
                "placeholder"
                    | "unknown"
                    | "fixme"
                    | "never"
                    | "false"
                    | "true"
                    | "empty"
                    | "none"
                    | "null"
                    | "tbd"
                    | "todo"
                    | "na"
                    | "n/a"
                    | "nil"
            ),
        "reopen condition or reason requires meaningful non-placeholder text (>= 8 alphanumeric characters)"
    );
    Ok(cleaned.trim().to_owned())
}

pub fn card_id(v: &Value) -> Result<&str> {
    let id = text(v, "card_id");
    ensure!(
        !id.is_empty()
            && id != "."
            && !id.contains("..")
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)),
        "invalid card_id"
    );
    Ok(id)
}

pub fn failed(verdict: &str) -> bool {
    matches!(verdict, "FAIL" | "BLOCK" | "RUNAWAY")
}

fn run(raw: &Value, replay: bool) -> Result<Value> {
    let id = text(raw, "run_id");
    ensure!(
        !id.is_empty() && !id.contains(['\n', '\r', '\0']),
        "invalid run_id"
    );
    let verdict = text(raw, "verdict").to_uppercase();
    ensure!(
        failed(&verdict) || matches!(verdict.as_str(), "PASS" | "CONDITIONAL" | "INDEXED"),
        "invalid verdict"
    );
    ensure!(!text(raw, "domain").is_empty(), "domain is required");
    let params = stored_params(raw, replay)?;
    let mut v = json!({
        "run_id":id,"verdict":verdict,
        "params_hash":digest(&params),"params_json":params,
        "metrics_json":canonical(&field(raw,"metrics",json!({}))?)?,
        "artifact_paths_json":canonical(&json!(strings(raw,"artifact_paths")?))?,
    });
    for k in [
        "host",
        "git_sha",
        "branch",
        "engine",
        "domain",
        "pdk",
        "corner",
        "thread_link",
        "notes",
    ] {
        v[k] = scalar_text(raw, k)?.into();
    }
    Ok(v)
}

fn card(raw: &Value) -> Result<Value> {
    let id = card_id(raw)?;
    let kind = text(raw, "kind").to_uppercase();
    ensure!(
        matches!(kind.as_str(), "WIN" | "DEAD" | "HYP"),
        "invalid kind"
    );
    for k in ["domain", "title", "summary"] {
        ensure!(!text(raw, k).is_empty(), "{k} is required");
    }
    let condition = text(raw, "reopen_condition");
    let measured = field(raw, "measured", json!({}))?;
    crate::rules::parse(&measured)?;
    let tags: Vec<_> = strings(raw, "tags")?
        .iter()
        .map(|s| s.to_lowercase())
        .collect();
    let mut v = json!({
        "card_id":id,"kind":kind,
        "tags_json":canonical(&json!(tags))?,
        "measured_json":canonical(&measured)?,
        "evidence_ids_json":canonical(&json!(strings(raw,"evidence_ids")?))?,
        "reopen_condition":if kind=="DEAD" {meaningful(condition)?} else {condition.to_owned()},
    });
    for k in [
        "domain",
        "title",
        "summary",
        "root_cause",
        "consensus",
        "validity_bounds",
        "thread_link",
    ] {
        v[k] = scalar_text(raw, k)?.into();
    }
    Ok(v)
}

fn edge(raw: &Value) -> Result<Value> {
    let src = text(raw, "src_id");
    let dst = text(raw, "dst_id");
    ensure!(
        !src.is_empty() && !dst.is_empty(),
        "src_id and dst_id are required"
    );
    let relation = text(raw, "relation").to_uppercase();
    ensure!(
        matches!(
            relation.as_str(),
            "VERIFIED_BY" | "REFUTED_BY" | "FEEDS_INTO" | "SUPERSEDES" | "DUPLICATES"
        ),
        "invalid relation"
    );
    Ok(json!({"src_id":src,"dst_id":dst,"relation":relation,"notes":scalar_text(raw,"notes")?}))
}
