use super::{Args, Metrics, Report, Value, gate};
use crate::args::RunOpts;
use crate::check_prove::Proofs;
use recant_syntax::render::string;
use std::collections::BTreeSet;

const METHOD: &str = "Dynamic steps and energy are exclusive per procedure. Steps include stopped runs; energy includes only vectors completed by both engines on both sides. Energy is the profile event-class model, scaled by the core-model Baseline A calibration (aJ, nJ); M uses each level's forward count as its CMOS proxy, not a measured CMOS workload. Ranges span all eta points. Cost totals sum inclusive per-procedure bounds (callees can count more than once). Static words include both compiled directions, at the largest selected memory size. Missing values and percentages from a zero base are n/a.";

impl Value {
    fn json(&self) -> String {
        match self {
            Self::Count(n) => n.to_string(),
            Self::Number(n) if n.is_finite() => n.to_string(),
            Self::Text(s) => string(s),
            _ => "null".into(),
        }
    }

    fn number(&self) -> Option<f64> {
        match self {
            Self::Count(n) => Some(*n as f64),
            Self::Number(n) if n.is_finite() => Some(*n),
            _ => None,
        }
    }

    fn human(&self) -> String {
        match self {
            Self::Count(n) => n.to_string(),
            Self::Number(n) if n.is_finite() => format!("{n:.6e}"),
            Self::Text(s) => s.clone(),
            _ => "n/a".into(),
        }
    }
}

fn delta(a: &Value, b: &Value) -> String {
    match (a, b) {
        (Value::Count(a), Value::Count(b)) => (i128::from(*b) - i128::from(*a)).to_string(),
        _ => match (a.number(), b.number()) {
            (Some(a), Some(b)) if (b - a).is_finite() => (b - a).to_string(),
            _ => "null".into(),
        },
    }
}

fn percent(a: &Value, b: &Value) -> Option<f64> {
    let (x, y) = (a.number()?, b.number()?);
    let d: f64 = delta(a, b).parse().ok()?;
    let p = if x != 0.0 {
        d / x * 100.0
    } else if y == 0.0 {
        0.0
    } else {
        return None;
    };
    p.is_finite().then_some(p)
}

fn names<'a>(a: &'a Metrics, b: &'a Metrics) -> BTreeSet<&'a String> {
    a.keys().chain(b.keys()).collect()
}

fn comparison(a: &Value, b: &Value) -> String {
    let transition = match (a, b) {
        (Value::Text(x), Value::Text(y)) => string(&format!("{x} -> {y}")),
        _ => "null".into(),
    };
    format!(
        "{{\"base\":{},\"target\":{},\"delta\":{},\"percent_change\":{},\"transition\":{transition}}}",
        a.json(),
        b.json(),
        delta(a, b),
        percent(a, b).map_or("null".into(), |p| p.to_string())
    )
}

fn metrics(a: &Metrics, b: &Metrics) -> String {
    let fields: Vec<_> = names(a, b)
        .into_iter()
        .map(|key| {
            format!(
                "{}:{}",
                string(key),
                comparison(
                    a.get(key).unwrap_or(&Value::Missing),
                    b.get(key).unwrap_or(&Value::Missing)
                )
            )
        })
        .collect();
    format!("{{{}}}", fields.join(","))
}

fn verdict(p: &Proofs, name: Option<&str>) -> Value {
    let outcomes: Vec<_> = p
        .results
        .iter()
        .filter(|r| name.is_none_or(|n| n == r.procedure))
        .map(|r| r.outcome)
        .collect();
    Value::Text(
        if outcomes.is_empty() {
            "NoContracts"
        } else if outcomes.contains(&"refuted") {
            "Refuted"
        } else if outcomes.iter().all(|o| *o == "proved") {
            "Proved"
        } else {
            "Unknown"
        }
        .into(),
    )
}

fn proof_metrics(a: &Proofs, b: &Proofs) -> (Metrics, Metrics) {
    let names: BTreeSet<_> = a
        .results
        .iter()
        .chain(&b.results)
        .map(|p| &p.procedure)
        .collect();
    let mut left = Metrics::from([("overall".into(), verdict(a, None))]);
    let mut right = Metrics::from([("overall".into(), verdict(b, None))]);
    for name in names {
        left.insert(format!("procedure:{name}"), verdict(a, Some(name)));
        right.insert(format!("procedure:{name}"), verdict(b, Some(name)));
    }
    (left, right)
}

pub(super) fn json(args: &Args, r: &Report, verdict: Option<&gate::Verdict>) -> String {
    let procs: BTreeSet<_> = r
        .base
        .procedures
        .keys()
        .chain(r.target.procedures.keys())
        .collect();
    let empty = Metrics::new();
    let procedures: Vec<_> = procs
        .into_iter()
        .map(|name| {
            format!(
                "{}:{}",
                string(name),
                metrics(
                    r.base.procedures.get(name).unwrap_or(&empty),
                    r.target.procedures.get(name).unwrap_or(&empty)
                )
            )
        })
        .collect();
    let words = |v: &RunOpts| v.store.as_ref().map_or("null".into(), |s| format!("{s:?}"));
    let vectors: Vec<_> = r
        .vectors
        .iter()
        .zip(&r.target_vectors)
        .map(|(v, t)| {
            let target = if t.store == v.store {
                String::new()
            } else {
                format!(",\"target_store\":{}", words(t))
            };
            format!(
                "{{\"store\":{}{target},\"fuel\":{},\"budget\":{},\"steps\":{}}}",
                words(v),
                v.fuel,
                v.budget,
                v.steps
            )
        })
        .collect();
    let sets: Vec<_> = args
        .sets
        .iter()
        .map(|(p, v)| string(&format!("{p}={v}")))
        .collect();
    let prove = r.proof.as_ref().map_or(String::new(), |(a, b)| {
        let (am, bm) = proof_metrics(a, b);
        format!(
            ",\"prove\":{{\"base\":{},\"target\":{},\"verdicts\":{}}}",
            a.json(),
            b.json(),
            metrics(&am, &bm)
        )
    });
    format!(
        "{{\"schema\":\"recant.diff.v1\",\"base\":{},\"target\":{},\"params\":{},\"opt\":{},\"start\":{},\"set\":[{}],\"method\":{},\"vectors\":[{}],\"energy_runs\":{},\"totals\":{},\"procedures\":{{{}}}{prove},\"regression\":{}}}\n",
        string(args.base_display()),
        string(args.target_display()),
        string(&r.params),
        args.opt,
        string(start(args)),
        sets.join(","),
        string(METHOD),
        vectors.join(","),
        r.energy_runs,
        metrics(&r.base.totals, &r.target.totals),
        procedures.join(","),
        gate::json(verdict)
    )
}

fn clean(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('|', "&#124;")
        .replace(['\r', '\n'], " ")
}

fn code_span(s: &str) -> String {
    let safe = s.replace('\r', "\\r").replace('\n', "\\n");
    let mut longest = 0usize;
    let mut run = 0usize;
    for b in safe.bytes() {
        if b == b'`' {
            run += 1;
            longest = longest.max(run);
        } else {
            run = 0;
        }
    }
    let fence = "`".repeat(longest + 1);
    let pad = safe.starts_with('`')
        || safe.ends_with('`')
        || (safe.starts_with(' ') && safe.ends_with(' ') && safe.bytes().any(|b| b != b' '));
    if pad {
        format!("{fence} {safe} {fence}")
    } else {
        format!("{fence}{safe}{fence}")
    }
}

fn rows(out: &mut String, scope: &str, a: &Metrics, b: &Metrics, markdown: bool) {
    for key in names(a, b) {
        if key.ends_with("_calibration") {
            continue;
        }
        let (a, b) = (
            a.get(key).unwrap_or(&Value::Missing),
            b.get(key).unwrap_or(&Value::Missing),
        );
        let change = match (a, b) {
            (Value::Text(x), Value::Text(y)) => {
                if x == y {
                    "unchanged".into()
                } else {
                    format!("{x} -> {y}")
                }
            }
            _ => {
                let d = delta(a, b);
                if d == "null" {
                    "n/a".into()
                } else if matches!(a, Value::Number(_)) {
                    format!("{:.6e}", d.parse::<f64>().unwrap_or_default())
                } else {
                    d
                }
            }
        };
        let p = percent(a, b).map_or("n/a".into(), |p| format!("{p:.2}%"));
        let cells = [
            scope.to_string(),
            key.clone(),
            a.human(),
            b.human(),
            change,
            p,
        ];
        if markdown {
            *out += &format!(
                "| {} |\n",
                cells
                    .iter()
                    .map(|s| clean(s))
                    .collect::<Vec<_>>()
                    .join(" | ")
            );
        } else {
            *out += &format!(
                "{:<18} {:<26} {:>16} {:>16} {:>16} {:>10}\n",
                cells[0], cells[1], cells[2], cells[3], cells[4], cells[5]
            );
        }
    }
}

fn start(a: &Args) -> &'static str {
    match (&a.store, a.sets.is_empty()) {
        (Some(_), _) => "store",
        (None, false) => "set",
        (None, true) => "runs",
    }
}

fn header(a: &Args, r: &Report) -> String {
    let mut out = String::new();
    if a.opt {
        out += "Optimized: both sides with --opt (native optimizer; no source lines)\n";
    }
    match start(a) {
        "store" => {
            out += &format!(
                "Start: --store {}\n",
                words(r.vectors[0].store.as_deref(), r.base_vars)
            )
        }
        "set" => {
            let sets: Vec<_> = a.sets.iter().map(|(p, v)| format!("{p}={v}")).collect();
            out += &format!(
                "Start: --set {}; base store {}; target store {}\n",
                sets.join(" --set "),
                words(r.vectors[0].store.as_deref(), r.base_vars),
                words(r.target_vectors[0].store.as_deref(), r.target_vars)
            );
        }
        _ => {}
    }
    out
}

fn words(s: Option<&[u32]>, vars: usize) -> String {
    let join = |slice: &[u32]| {
        slice
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(",")
    };
    s.map_or("all 0".into(), |s| {
        if s.len() > vars {
            format!("{} m {}", join(&s[..vars]), join(&s[vars..]))
        } else {
            join(s)
        }
    })
}

pub(super) fn table(a: &Args, r: &Report, verdict: Option<&gate::Verdict>) -> String {
    let fmt = |s: &str| {
        if a.markdown { clean(s) } else { s.to_string() }
    };
    let path = |s: &str| {
        if a.markdown {
            code_span(s)
        } else {
            s.to_string()
        }
    };
    let mut out = format!(
        "Base: {}\nTarget: {}\nParameters: {}\n{}Vectors: {}; energy vectors completed on both sides: {}\n{}\n\n",
        path(a.base_display()),
        path(a.target_display()),
        path(&r.params),
        header(a, r)
            .lines()
            .map(|l| fmt(l) + "\n")
            .collect::<String>(),
        r.vectors.len(),
        r.energy_runs,
        METHOD
    );
    let labels: BTreeSet<_> = r
        .base
        .totals
        .iter()
        .chain(&r.target.totals)
        .filter(|(k, _)| k.ends_with("_calibration"))
        .map(|(_, v)| v.human())
        .collect();
    for label in labels {
        out += &format!("{}\n\n", fmt(&label));
    }
    if a.markdown {
        out += "| Procedure | Metric | Base | Target | Delta | % Change |\n|---|---|---:|---:|---:|---:|\n";
    } else {
        out += &format!(
            "{:<18} {:<26} {:>16} {:>16} {:>16} {:>10}\n",
            "Procedure", "Metric", "Base", "Target", "Delta", "% Change"
        );
    }
    rows(
        &mut out,
        "TOTAL",
        &r.base.totals,
        &r.target.totals,
        a.markdown,
    );
    let names: BTreeSet<_> = r
        .base
        .procedures
        .keys()
        .chain(r.target.procedures.keys())
        .collect();
    let empty = Metrics::new();
    for name in names {
        rows(
            &mut out,
            name,
            r.base.procedures.get(name).unwrap_or(&empty),
            r.target.procedures.get(name).unwrap_or(&empty),
            a.markdown,
        );
    }
    if let Some((x, y)) = &r.proof {
        let (x, y) = proof_metrics(x, y);
        rows(&mut out, "PROOF", &x, &y, a.markdown);
    }
    if let Some(v) = verdict {
        out += &gate::table(v, fmt);
    }
    out
}
