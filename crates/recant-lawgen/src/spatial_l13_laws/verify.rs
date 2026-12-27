#![doc = "Run fresh Z3 processes. Accept exactly one result and a total, typed assignment for each mutant."]

use super::{Obligation, Report, WIDTHS, generate_spatial_l13_laws, replay, report::Row};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

pub(crate) type Model = BTreeMap<String, u32>;

fn z3_path() -> PathBuf {
    let tools = std::env::var_os("RECANT_TOOLS").map_or_else(
        || PathBuf::from(include_str!("../../../../config/tools-dir").trim()),
        PathBuf::from,
    );
    let version = include_str!("../../../../scripts/smt/z3.pin")
        .lines()
        .find_map(|line| line.strip_prefix("version "))
        .expect("missing version in scripts/smt/z3.pin")
        .trim();
    let pinned = tools.join(format!("z3-{version}/bin/z3"));
    if pinned.is_file() {
        pinned
    } else {
        PathBuf::from("z3")
    }
}

pub(crate) fn solve(script: &str) -> Result<String, String> {
    let bin = z3_path();
    let mut child = Command::new(&bin)
        .args(["-in", "-smt2", "-T:15"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("start {}: {err}", bin.display()))?;
    let written = child.stdin.take().unwrap().write_all(script.as_bytes());
    let out = child.wait_with_output().map_err(|err| err.to_string())?;
    if !out.status.success() || !out.stderr.is_empty() {
        return Err(format!(
            "Z3 {}: {}{}",
            out.status,
            String::from_utf8_lossy(&out.stderr),
            String::from_utf8_lossy(&out.stdout)
        ));
    }
    written.map_err(|err| err.to_string())?;
    String::from_utf8(out.stdout).map_err(|err| err.to_string())
}

pub(crate) fn parse_model(output: &str, inputs: &BTreeMap<String, usize>) -> Result<Model, String> {
    let spaced = output.replace('(', " ( ").replace(')', " ) ");
    let mut tokens = spaced.split_whitespace().peekable();
    let mut model = Model::new();
    if tokens.next() != Some("sat") || tokens.next() != Some("(") {
        return Err("expected sat followed by a model".into());
    }
    tokens.next_if_eq(&"model");
    while tokens.next_if_eq(&"(").is_some() {
        if tokens.next() != Some("define-fun") {
            return Err("expected a model definition".into());
        }
        let name = tokens.next().ok_or("missing name")?;
        let width = *inputs
            .get(name)
            .ok_or_else(|| format!("unexpected input {name}"))?;
        for expected in ["(", ")", "(", "_", "BitVec", &width.to_string(), ")"] {
            if tokens.next() != Some(expected) {
                return Err(format!("wrong model sort for {name}"));
            }
        }
        let literal = tokens.next().ok_or("missing model value")?;
        if literal.contains('+') {
            return Err(format!("bad bit-vector {literal}"));
        }
        let value = match literal.get(..2) {
            Some("#x") if literal.len() == 2 + width / 4 => u32::from_str_radix(&literal[2..], 16),
            Some("#b") if literal.len() == 2 + width => u32::from_str_radix(&literal[2..], 2),
            _ => return Err(format!("bad bit-vector {literal}")),
        }
        .map_err(|err| err.to_string())?;
        if tokens.next() != Some(")") || model.insert(name.to_owned(), value).is_some() {
            return Err(format!("invalid or repeated assignment {name}"));
        }
    }
    if tokens.next() != Some(")") || tokens.next().is_some() || model.len() != inputs.len() {
        return Err("incomplete model or trailing solver output".into());
    }
    Ok(model)
}

fn check(case: &Obligation, n: usize, w: usize) -> Result<Row, String> {
    for (part, script, expected) in [
        ("premises", &case.premises, "sat"),
        ("theorem", &case.theorem, "unsat"),
    ] {
        let actual = solve(script)?;
        if actual.trim() != expected {
            return Err(format!("{part} expected {expected}, got {actual}"));
        }
    }
    let model = parse_model(&solve(&case.mutant)?, &case.inputs)?;
    if !replay::violates(case.law, n, w, &model) {
        return Err(format!(
            "counterexample failed independent replay {model:?}"
        ));
    }
    Ok(Row {
        n,
        w,
        id: case.id,
        fault: case.fault,
        model,
    })
}

/// Check all bounds with Z3 and independently replay each mutant
/// witness. A missing solver, timeout, unknown, or malformed model is an error.
pub fn verify_spatial_l13_laws() -> Result<Report, String> {
    let mut rows = Vec::new();
    for n in 1..=4 {
        for w in WIDTHS {
            for case in generate_spatial_l13_laws(n, w)? {
                let row =
                    check(&case, n, w).map_err(|err| format!("{} N={n} W={w}: {err}", case.id))?;
                rows.push(row);
            }
        }
    }
    Ok(Report(rows))
}

#[cfg(test)]
mod solver_tests {
    use super::*;

    #[test]
    fn require_exact_width_total_unique_model() {
        let inputs = BTreeMap::from([("x".to_string(), 8)]);
        let binding = "(define-fun x () (_ BitVec 8) #xff)";
        let valid = format!("sat ({binding})");
        assert_eq!(parse_model(&valid, &inputs).unwrap()["x"], 255);
        assert_eq!(
            parse_model(&valid.replace("#xff", "#b00101111"), &inputs).unwrap()["x"],
            47
        );
        for text in [
            "unsat".into(),
            "unknown".into(),
            "sat ()".into(),
            format!("sat ({binding} {binding})"),
            format!("{valid} sat"),
            valid.replace("x ()", "y ()"),
            valid.replace("8", "16"),
            valid.replace("#xff", "#xf"),
            valid.replace("#xff", "#x+1"),
            valid.replace("#xff", "#xgg"),
            valid.replace("sat", "unsat"),
        ] {
            assert!(parse_model(&text, &inputs).is_err(), "{text}");
        }
    }

    #[cfg(feature = "opt-in")]
    #[test]
    #[ignore = "audit: live Z3 ring check"]
    fn z3_checks_non_power_of_two_ring_and_rejects_false_witnesses() {
        for (n, w) in [(3, 8), (1, 32)] {
            check_bounds(n, w);
        }
    }

    #[cfg(feature = "opt-in")]
    fn check_bounds(n: usize, w: usize) {
        use crate::spatial_l13_laws::Law;
        let mut cases = generate_spatial_l13_laws(n, w).unwrap();
        let mut rows = Vec::new();
        for case in &cases {
            let row =
                check(case, n, w).unwrap_or_else(|err| panic!("{} N={n} W={w}: {err}", case.id));
            let mut model = row.model.clone();
            rows.push(row);
            for v in model.values_mut() {
                *v = 0;
            }
            if case.law == Law::Unrecv {
                if n == 1 {
                    model.insert("q_len".into(), 1);
                } else {
                    model.insert("q_head".into(), 1);
                    model.insert("q_tail".into(), 1);
                }
            }
            assert!(
                !replay::violates(case.law, n, w, &model),
                "{} N={n} W={w}",
                case.id
            );
        }
        let report = Report(rows);
        let json = report.json();
        let md = report.markdown();
        assert_eq!(json, report.json());
        assert_eq!(md, report.markdown());
        assert_eq!(
            json.matches(r#""theorem":"unsat","premises":"sat","#)
                .count(),
            cases.len()
        );
        assert_eq!(md.matches("| unsat | sat | sat |").count(), cases.len());
        for case in &cases {
            for text in [&json, &md] {
                assert_eq!(text.matches(case.id).count(), 1);
                assert!(text.contains(case.fault));
                assert!(text.contains("[I] UNCALIBRATED"));
            }
        }
        let mut vacuous = cases.pop().unwrap();
        vacuous.premises = vacuous.theorem.clone();
        assert!(
            matches!(check(&vacuous, n, w), Err(err) if err.contains("premises expected sat, got unsat"))
        );
    }
}
