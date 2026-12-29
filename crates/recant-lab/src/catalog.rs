use crate::normalize::text;
use anyhow::Result;
use serde_json::{Value, json};
use std::collections::HashSet;

fn engine3(live: &Value, ids: &[&str]) -> Value {
    let mut card = json!({
        "card_id":"HYP-002","kind":"HYP","domain":"simulation","evidence_ids":ids,
        "root_cause":"","reopen_condition":"",
        "tags":["r4lal-2w","transistor-cells","no-local-artifacts"],
        "title":"Engine 3 GF180MCU R4LAL-2W real transistor cells (no local artifacts)",
        "summary":"Engine 3 GF180MCU R4LAL-2W transistor verification: no local artifacts collected on this host.",
        "measured":{},"consensus":"No local artifacts collected",
        "validity_bounds":"Requires on-disk ngspice measures and recovery evidence before promotion"
    });
    if ids.is_empty() {
        return card;
    }
    card["measured"] = live.clone();
    let title = "Engine 3 GF180MCU R4LAL-2W real transistor cells";
    if live["live_decks"].as_u64().unwrap_or(0) == 0 {
        card["tags"] = json!(["r4lal-2w", "transistor-cells", "unmeasured"]);
        card["title"] = format!("{title} (no recovery measurements)").into();
        card["summary"] = "Engine 3 local files found without parsed recovery measurements.".into();
        card["consensus"] = "No parsed recovery measurements on disk".into();
        card["validity_bounds"] =
            "Requires parsed ngspice recovery measurements before promotion".into();
        return card;
    }
    let sha = match text(live, "commit") {
        "" => String::new(),
        s => format!(" (on-disk commit {s})"),
    };
    let measures = match text(live, "measures_decks_passed") {
        "" => String::new(),
        s => format!("; measures.txt {s} exact-match"),
    };
    card["tags"] = json!(["r4lal-2w", "adder2", "transistor-cells", "bsim4"]);
    card["title"] = format!("{title}{sha}").into();
    let decks = &live["live_decks"];
    let low = &live["min_recovery_pct"];
    let high = &live["max_recovery_pct"];
    card["summary"] = format!(
        "On-disk artifacts{sha} measure {decks} live ngspice decks ({low}%-{high}% recovery{measures}). \
         Held as HYP until freeze signoff artifact for the final commit is present on disk."
    ).into();
    card["consensus"] =
        format!("On-disk measurements attested{sha}; freeze artifact pending on disk").into();
    card["validity_bounds"] =
        "GF180MCU R4LAL-2W transistor decks with driven terminal scratch zeroing in reverse".into();
    card
}

pub fn build(runs: &[Value], e1: Value, e3: Value) -> Result<(Vec<Value>, Vec<Value>)> {
    let program: Value = serde_json::from_str(include_str!("../catalog/program.json"))?;
    let dead: Vec<Value> = serde_json::from_str(include_str!("../catalog/dead.json"))?;
    let present: HashSet<_> = runs.iter().map(|r| text(r, "run_id")).collect();
    let evidence = |key: &str| {
        program["evidence"][key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|s| present.contains(s))
            .collect::<Vec<_>>()
    };
    let mut cards = program["cards"].as_array().unwrap().clone();
    cards[0]["measured"]
        .as_object_mut()
        .unwrap()
        .extend(e1.as_object().unwrap().clone());
    cards.splice(
        1..1,
        std::iter::once(engine3(&e3, &evidence("ENGINE-3"))).chain(dead),
    );
    let mut edges = program["edges"].as_array().unwrap().clone();
    for card in &mut cards {
        let id = text(card, "card_id").to_owned();
        let ids = evidence(if id == "HYP-002" { "ENGINE-3" } else { &id });
        card["evidence_ids"] = json!(ids);
        for run in ids {
            let (src, dst, relation, notes) = match text(card, "kind") {
                "WIN" => (
                    id.as_str(),
                    run,
                    "VERIFIED_BY",
                    "Freeze-cleared artifact evidence",
                ),
                "DEAD" => (id.as_str(), run, "REFUTED_BY", "Observed failure evidence"),
                _ => (
                    run,
                    id.as_str(),
                    "FEEDS_INTO",
                    "Live evidence feeding open hypothesis",
                ),
            };
            edges.push(json!({"src_id":src,"dst_id":dst,"relation":relation,"notes":notes}));
        }
    }
    Ok((cards, edges))
}
