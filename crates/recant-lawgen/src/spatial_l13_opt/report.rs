use super::{
    BrokenRewrite, LawId, OptLawError::*, Policy, Result, generate_spatial_l13_opt,
    generate_spatial_l13_opt_bend_laws, prove, run_oracle,
};
use crate::spatial_l13_laws::{Model, solve};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

const SCOPE: &str = "Finite SPSC batches from empty queues, enabled source, clean relay boundaries. Z3 specializes control flow for each catalog program and policy. Bend checks clean-slot permutations. Oracle counts include all forward and inverse policy pairs.";

#[doc = "Only complete live verification runs construct a report."]
pub struct Report {
    version: String,
    proofs: BTreeSet<(LawId, Policy)>,
    faults: BTreeMap<(BrokenRewrite, Policy), Model>,
    oracle: BTreeMap<LawId, usize>,
    bend: usize,
    files: BTreeMap<String, String>,
}

fn quoted(text: &str) -> String {
    let mut s = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => s.push_str("\\\""),
            '\\' => s.push_str("\\\\"),
            '\0'..='\u{1f}' => write!(s, "\\u{:04x}", c as u32).unwrap(),
            _ => s.push(c),
        }
    }
    s.push('"');
    s
}

fn cell(text: &str) -> String {
    let mut s = String::new();
    for c in text.chars() {
        if c.is_control() {
            s.push(' ');
        } else {
            if "\\|*_[]\x60<>&".contains(c) {
                s.push('\\');
            }
            s.push(c);
        }
    }
    s
}

fn witness(model: &Model) -> String {
    let pairs = model
        .iter()
        .map(|(k, v)| format!("{}:{v}", quoted(k)))
        .collect::<Vec<_>>();
    format!("{{{}}}", pairs.join(","))
}

impl Report {
    #[doc = "Scripts exactly as checked, and the paired Bend law and proof modules."]
    pub fn artifacts(&self) -> &BTreeMap<String, String> {
        &self.files
    }

    #[doc = "Stable JSON with all model values in unsigned decimal."]
    pub fn json(&self) -> String {
        let proofs = self.proofs.iter().map(|(id, p)| format!(
            r#"    {{"law":"{id:?}","policy":"{p:?}","premises":"sat","forward":"unsat","backward":"unsat"}}"#
        )).collect::<Vec<_>>();
        let faults = self.faults.iter().map(|((id, p), model)| format!(
            r#"    {{"fault":"{id:?}","policy":"{p:?}","result":"sat","replayed":true,"counterexample":{}}}"#,
            witness(model)
        )).collect::<Vec<_>>();
        let counts = self
            .oracle
            .iter()
            .map(|(id, n)| format!(r#""{id:?}":{n}"#))
            .collect::<Vec<_>>();
        format!(
            r#"{{
  "schema": "recant.lawgen.spatial_l13_opt.v1",
  "logic": "QF_BV",
  "z3": {},
  "scope": {},
  "bend_equations": {},
  "oracle_runs": {{{}}},
  "proved": {},
  "satisfiable_premises": {},
  "refuted": {},
  "proofs": [
{}
  ],
  "refutations": [
{}
  ]
}}
"#,
            quoted(&self.version),
            quoted(SCOPE),
            self.bend,
            counts.join(","),
            2 * self.proofs.len(),
            self.proofs.len(),
            self.faults.len(),
            proofs.join(",\n"),
            faults.join(",\n")
        )
    }

    #[doc = "Readable proof matrix and complete replayable counterexamples."]
    pub fn markdown(&self) -> String {
        let mut s = format!(
            "# Edition 2028 Law L13-Opt\n\n{SCOPE}\n\nZ3 {} checked {} equivalences and {} premises. The oracle replayed {} counterexamples. Bend emission contains {} equations.\n\n",
            cell(&self.version),
            2 * self.proofs.len(),
            self.proofs.len(),
            self.faults.len(),
            self.bend
        );
        s.push_str("| Law | Policy | Premises | Forward | Backward |\n|---|---|---|---|---|\n");
        for (id, p) in &self.proofs {
            writeln!(s, "| {id:?} | {p:?} | sat | unsat | unsat |").unwrap();
        }
        s.push_str("\n| Law | Oracle runs |\n|---|---:|\n");
        for (id, n) in &self.oracle {
            writeln!(s, "| {id:?} | {n} |").unwrap();
        }
        s.push_str(
            "\n| Fault | Policy | Z3 | Replayed | Counterexample |\n|---|---|---|---|---|\n",
        );
        for ((id, p), model) in &self.faults {
            writeln!(
                s,
                "| {id:?} | {p:?} | sat | yes | {} |",
                cell(&witness(model))
            )
            .unwrap();
        }
        s
    }
}

#[doc = "Require every proof, witness, concrete round trip and Bend equation before reporting."]
pub fn verify_spatial_l13_opt() -> Result<Report> {
    let info = solve("(get-info :version)\n").map_err(Solver)?;
    let version = info
        .trim()
        .strip_prefix("(:version \"")
        .and_then(|v| v.strip_suffix("\")"))
        .filter(|v| !v.trim().is_empty() && !v.contains(['"', '\n', '\r']))
        .ok_or_else(|| Solver("invalid Z3 version".into()))?
        .to_owned();
    let oracle = run_oracle()?;
    let g = generate_spatial_l13_opt_bend_laws()?;
    let mut files = BTreeMap::from([
        ("LAWS.bend".into(), g.laws),
        ("PROOF.bend".into(), g.proofs),
    ]);
    let mut proofs = BTreeSet::new();
    let mut faults = BTreeMap::new();
    for p in Policy::ALL {
        for id in LawId::ALL {
            let o = generate_spatial_l13_opt(id, p)?;
            prove(&o)?;
            for (part, text) in [
                ("premises", o.premises),
                ("forward", o.forward),
                ("backward", o.backward),
            ] {
                files.insert(format!("{id:?}_{p:?}_{part}.smt2"), text);
            }
            proofs.insert((id, p));
        }
        for fault in BrokenRewrite::ALL {
            let (script, model) = fault.checked_refutation(p)?;
            faults.insert((fault, p), model);
            files.insert(format!("{fault:?}_{p:?}.smt2"), script);
        }
    }
    Ok(Report {
        version,
        proofs,
        faults,
        oracle,
        bend: g.count,
        files,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_solver_text_and_witness_keys() {
        assert_eq!(quoted("\"\\\n\u{0}"), "\"\\\"\\\\\\u000a\\u0000\"");
        assert_eq!(cell("a|b\\c\n<x>_&"), "a\\|b\\\\c \\<x\\>\\_\\&");
        let m = Model::from([("z".into(), 2), ("a\"".into(), 1)]);
        assert_eq!(witness(&m), r#"{"a\"":1,"z":2}"#);
    }
}
