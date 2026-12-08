use super::{Metrics, Report, Value};
use crate::check_prove::Proofs;
use recant_syntax::render::string;
use std::collections::{BTreeMap, BTreeSet};

const STOPS: [&str; 2] = ["rmir_stopped_runs", "pisa_stopped_runs"];
const TIERS: [&str; 2] = ["rmir_tier", "pisa_tier"];
const COUNTS: [&str; 4] = ["cost_erased_bits", "rmir_steps", "pisa_steps", "pisa_words"];

pub(super) struct Verdict {
    pub(super) passed: bool,
    pub(super) max_regression_pct: f64,
    pub(super) reasons: Vec<String>,
}

fn count(m: &Metrics, key: &str) -> Option<u64> {
    match m.get(key) {
        Some(Value::Count(n)) => Some(*n),
        _ => None,
    }
}

fn text<'a>(m: &'a Metrics, key: &str) -> Option<&'a str> {
    match m.get(key) {
        Some(Value::Text(s)) => Some(s),
        _ => None,
    }
}

fn rank(tier: &str) -> Option<u8> {
    match tier {
        "A" => Some(0),
        "depends" => Some(1),
        "B" => Some(2),
        _ => None,
    }
}

fn outcomes(p: &Proofs) -> BTreeMap<&str, BTreeSet<&str>> {
    let mut out: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for r in &p.results {
        out.entry(&r.procedure).or_default().insert(r.outcome);
    }
    out
}

fn listed(s: Option<&BTreeSet<&str>>) -> String {
    s.map_or("missing".into(), |s| {
        s.iter().copied().collect::<Vec<_>>().join("/")
    })
}

fn proofs(base: &Proofs, target: &Proofs, reasons: &mut Vec<String>) {
    let (b, t) = (outcomes(base), outcomes(target));
    let mut lost = BTreeSet::new();
    for (name, was) in &b {
        let now = t.get(name);
        if was.contains("proved") && now.is_none_or(|n| !n.contains("proved")) {
            lost.insert(*name);
            reasons.push(format!(
                "proof of {name} regressed from proved to {}",
                listed(now)
            ));
        }
    }
    for (name, now) in &t {
        if lost.contains(name) {
            continue;
        }
        let was = b.get(name);
        for outcome in now {
            if *outcome != "proved" && was.is_none_or(|w| !w.contains(outcome)) {
                reasons.push(format!(
                    "proof of {name} is {outcome} (base: {})",
                    listed(was)
                ));
            }
        }
    }
}

pub(super) fn check(r: &Report, max_pct: f64) -> Verdict {
    let (b, t) = (&r.base.totals, &r.target.totals);
    let mut reasons = Vec::new();
    for key in STOPS {
        if let (Some(x), Some(y)) = (count(b, key), count(t, key))
            && y > x
        {
            reasons.push(format!("{key} increased from {x} to {y}"));
        }
    }
    if text(b, "cost_status") == Some("bounded") && text(t, "cost_status") == Some("unbounded") {
        reasons.push("cost_status regressed from bounded to unbounded".into());
    }
    for key in TIERS {
        if let (Some(x), Some(y)) = (text(b, key), text(t, key))
            && let (Some(rx), Some(ry)) = (rank(x), rank(y))
            && ry > rx
        {
            reasons.push(format!("{key} degraded from {x} to {y}"));
        }
    }
    if let Some((bp, tp)) = &r.proof {
        proofs(bp, tp, &mut reasons);
    }
    let erased = (count(b, "cost_erased_bits"), count(t, "cost_erased_bits"));
    if let (Some(0), Some(y)) = erased
        && y > 0
    {
        reasons.push(format!("cost_erased_bits increased from 0 to {y}"));
    }
    for key in COUNTS {
        let (Some(x), Some(y)) = (count(b, key), count(t, key)) else {
            continue;
        };
        if x == 0 && y > 0 {
            if key != "cost_erased_bits" {
                reasons.push(format!("{key} increased from 0 to {y}"));
            }
        } else if x > 0 && y > x {
            let pct = (y - x) as f64 / x as f64 * 100.0;
            if pct > max_pct {
                reasons.push(format!(
                    "{key} regressed from {x} to {y} (+{pct:.2}% > {max_pct}%)"
                ));
            }
        }
    }
    Verdict {
        passed: reasons.is_empty(),
        max_regression_pct: max_pct,
        reasons,
    }
}

pub(super) fn json(v: Option<&Verdict>) -> String {
    v.map_or("null".into(), |v| {
        let reasons: Vec<_> = v.reasons.iter().map(|s| string(s)).collect();
        format!(
            "{{\"passed\":{},\"max_regression_pct\":{},\"reasons\":[{}]}}",
            v.passed,
            v.max_regression_pct,
            reasons.join(",")
        )
    })
}

pub(super) fn table(v: &Verdict, fmt: impl Fn(&str) -> String) -> String {
    let mut out = format!(
        "\nRegression check: {} (max_regression_pct={}){}\n",
        if v.passed { "PASS" } else { "FAIL" },
        v.max_regression_pct,
        if v.passed { "" } else { ":" }
    );
    for reason in &v.reasons {
        out += &format!("- {}\n", fmt(reason));
    }
    out
}
