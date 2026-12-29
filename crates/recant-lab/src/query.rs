use crate::normalize::{strings, text};
use crate::schema::{self, unpack};
use anyhow::Result;
use clap::Args;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::collections::HashSet;

#[doc = "Query filters. Empty strings disable individual filters."]
#[derive(Args, Default)]
pub struct Filters {
    #[arg(long, default_value = "")]
    #[doc = "Domain name."]
    pub domain: String,
    #[arg(long, default_value = "")]
    #[doc = "Tag or run search term."]
    pub tag: String,
    #[arg(long, default_value = "")]
    #[doc = "Card kind."]
    pub kind: String,
    #[arg(long, default_value = "")]
    #[doc = "Run verdict."]
    pub verdict: String,
    #[arg(long, default_value = "")]
    #[doc = "Full-text search term."]
    pub text: String,
    #[arg(long, default_value_t = 20, allow_negative_numbers = true)]
    #[doc = "Maximum runs to return, or zero for all."]
    pub limit: i64,
}

fn has(row: &Value, fields: &[&str], needle: &str) -> bool {
    needle.is_empty()
        || fields
            .iter()
            .map(|k| text(row, k))
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
            .contains(&needle.to_lowercase())
}

fn equal(row: &Value, key: &str, filter: &str) -> bool {
    filter.is_empty() || text(row, key).to_lowercase() == filter.to_lowercase()
}

pub fn stats(conn: &Connection) -> Result<Value> {
    let mut result = json!({});
    for t in schema::TABLES {
        result[t.name()] = t.count(conn)?.into();
    }
    for kind in ["DEAD", "WIN", "HYP"] {
        let n: i64 = conn.query_row("SELECT count(*) FROM cards WHERE kind=?", [kind], |r| {
            r.get(0)
        })?;
        result[kind.to_lowercase()] = n.into();
    }
    Ok(result)
}

impl Filters {
    pub(crate) fn query(&self, conn: &Connection) -> Result<Value> {
        let mut cards = vec![];
        let mut runs = vec![];
        let mut keep = HashSet::new();
        let mut linked = HashSet::new();
        let card_sql = "SELECT * FROM cards ORDER BY CASE kind WHEN 'DEAD' THEN 0 WHEN 'WIN' THEN 1 ELSE 2 END, card_id";
        let mut card_stmt = conn.prepare(card_sql)?;
        for row in card_stmt.query_map([], schema::record)? {
            let mut row = row?;
            if !equal(&row, "domain", &self.domain) || !equal(&row, "kind", &self.kind) {
                continue;
            }
            let tags = strings(&row, "tags")?;
            if !self.tag.is_empty() && !tags.contains(&self.tag.to_lowercase()) {
                continue;
            }
            row["tags"] = tags.join(" ").into();
            if !has(
                &row,
                &[
                    "card_id",
                    "title",
                    "summary",
                    "root_cause",
                    "reopen_condition",
                    "tags",
                    "measured_json",
                ],
                &self.text,
            ) {
                continue;
            }
            row.as_object_mut().unwrap().remove("tags");
            keep.insert(text(&row, "card_id").to_owned());
            linked.extend(strings(&row, "evidence_ids")?);
            cards.push(unpack(&row)?);
        }
        let mut matched = 0;
        let mut stmt = conn.prepare(
            "SELECT * FROM runs ORDER BY CASE WHEN engine='program-artifact' THEN 1 ELSE 0 END,
             created_at DESC, run_id",
        )?;
        for r in stmt.query_map([], schema::record)? {
            let row = r?;
            let id = text(&row, "run_id");
            if !equal(&row, "domain", &self.domain)
                || !equal(&row, "verdict", &self.verdict)
                || (!self.kind.is_empty() && self.verdict.is_empty() && !linked.contains(id))
                || !has(
                    &row,
                    &["run_id", "engine", "pdk", "corner", "notes", "params_json"],
                    &self.tag,
                )
                || !has(
                    &row,
                    &[
                        "run_id",
                        "engine",
                        "domain",
                        "pdk",
                        "corner",
                        "notes",
                        "params_json",
                        "metrics_json",
                    ],
                    &self.text,
                )
            {
                continue;
            }
            matched += 1;
            if self.limit <= 0 || matched <= self.limit {
                keep.insert(id.to_owned());
                runs.push(unpack(&row)?);
            }
        }
        let mut edges = vec![];
        let mut edge_stmt = conn.prepare("SELECT * FROM edges ORDER BY src_id,relation,dst_id")?;
        for edge in edge_stmt.query_map([], schema::record)? {
            let edge = edge?;
            if keep.contains(text(&edge, "src_id")) || keep.contains(text(&edge, "dst_id")) {
                edges.push(edge);
            }
        }
        let count = |kind: &str| cards.iter().filter(|c| c["kind"] == kind).count();
        Ok(
            json!({"counts":{"cards":cards.len(),"runs":matched,"shown_runs":runs.len(),"edges":edges.len(),
           "dead":count("DEAD"),"win":count("WIN"),"hyp":count("HYP")},"cards":cards,"runs":runs,"edges":edges}),
        )
    }

    pub(crate) fn brief(&self, result: &Value) -> String {
        let filters = [
            ("domain", &self.domain),
            ("tag", &self.tag),
            ("kind", &self.kind),
            ("verdict", &self.verdict),
            ("text", &self.text),
        ];
        let scope = filters
            .iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(", ");
        let scope = if scope.is_empty() {
            "all domains"
        } else {
            &scope
        };
        let n = &result["counts"];
        let mut lines = vec![
            format!("RECANT-LAB PRE-FLIGHT BRIEF ({scope})"),
            format!(
                "Summary: {} DEAD, {} WIN, {} HYP, {} runs matched ({} shown).",
                n["dead"], n["win"], n["hyp"], n["runs"], n["shown_runs"]
            ),
        ];
        for (kind, title) in [
            ("DEAD", "DO NOT RETRY"),
            ("WIN", "VERIFIED BASELINES"),
            ("HYP", "ACTIVE HYPOTHESES"),
        ] {
            if n[kind.to_lowercase()] == 0 {
                continue;
            }
            lines.push(format!("\n{title} ({kind}):"));
            for c in result["cards"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|c| c["kind"] == kind)
            {
                let header = format!(
                    "- {} [{}]: {}.",
                    text(c, "card_id"),
                    text(c, "domain"),
                    text(c, "title")
                );
                if kind == "HYP" {
                    lines.push(format!("{header} {}", text(c, "summary")));
                    continue;
                }
                lines.push(header);
                let fields = if kind == "DEAD" {
                    [
                        ("Cause", "root_cause"),
                        ("Reopen only if", "reopen_condition"),
                    ]
                } else {
                    [("Result", "summary"), ("Consensus", "consensus")]
                };
                for (label, k) in fields {
                    if !text(c, k).is_empty() {
                        lines.push(format!("  {label}: {}", text(c, k)));
                    }
                }
            }
        }
        if n["shown_runs"] != 0 {
            lines.push(format!(
                "\nMATCHED RUNS (top {} of {}):",
                n["shown_runs"], n["runs"]
            ));
        }
        for r in result["runs"].as_array().unwrap() {
            let engine = match text(r, "engine") {
                "" => text(r, "domain"),
                s => s,
            };
            let corner = [text(r, "pdk"), text(r, "corner")]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("/");
            let corner = if corner.is_empty() { "-" } else { &corner };
            let metrics = r["metrics"]
                .as_object()
                .into_iter()
                .flatten()
                .take(4)
                .filter_map(|(k, v)| {
                    let value = match v {
                        Value::String(s) => s.clone(),
                        Value::Number(n) if n.is_f64() => compact(n.as_f64()?),
                        Value::Number(n) => n.to_string(),
                        Value::Bool(b) => if *b { "True" } else { "False" }.into(),
                        _ => return None,
                    };
                    Some(format!("{k}={value}"))
                })
                .collect::<Vec<_>>()
                .join(", ");
            let tail = if metrics.is_empty() {
                String::new()
            } else {
                format!(" | {metrics}")
            };
            lines.push(format!(
                "- {} [{}] {engine} ({corner}){tail}",
                text(r, "run_id"),
                text(r, "verdict")
            ));
        }
        lines.join("\n")
    }
}

fn compact(number: f64) -> String {
    let s = format!("{number:.3e}");
    let (digits, power) = s.split_once('e').unwrap();
    let exp = power.parse::<i32>().unwrap();
    if !(-4..4).contains(&exp) {
        return format!(
            "{}e{exp:+03}",
            digits.trim_end_matches('0').trim_end_matches('.')
        );
    }
    let rounded = format!("{number:.prec$}", prec = (3 - exp) as usize);
    if rounded.contains('.') {
        rounded.trim_end_matches('0').trim_end_matches('.').into()
    } else {
        rounded
    }
}
