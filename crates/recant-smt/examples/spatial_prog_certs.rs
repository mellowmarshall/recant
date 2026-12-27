#![doc = "Write deterministic spatial certificate reports to the supplied output directory."]

#[path = "spatial_prog_certs/suite.rs"]
mod suite;

use recant_smt::cert::Outcome;
use recant_smt::cert_cache::Cache;
use recant_smt::model::Val;
use recant_smt::{sha256, solver};
use std::fmt::Write;
use std::path::PathBuf;
use std::{env, fs};
use suite::Row;

/// Report keys, policy names, versions and model symbols use a fixed alphabet.
fn quoted(text: &str) -> String {
    assert!(
        text.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b" _.-/".contains(&b))
    );
    format!("\"{text}\"")
}

fn reports(rows: &[Row]) -> (String, String) {
    let version = solver::version();
    let proved = rows
        .iter()
        .filter(|r| r.verdict.outcome == Outcome::Proved)
        .count();
    let replayed = rows.len() - proved;
    let mut json = format!(
        "{{\n  \"z3\": {}, \"logic\": \"QF_BV\", \"proved\": {proved}, \"non_vacuous\": {}, \"replayed\": {replayed}, \"commit_inverse_refused\": true,\n  \"checks\": [\n",
        quoted(version),
        rows.len()
    );
    let mut md = format!(
        "# Spatial MIR certificates\n\nZ3 {version} checked {} satisfiable entry conditions in QF_BV. It proved {proved} claims. MIR replay confirmed {replayed} counterexamples. Inversion refused the commit horizon.\n\n| Network | Claim | Policies | Entry | Result | Z3 resource units | Query SHA-256 |\n|---|---|---|---|---|---:|---|\n",
        rows.len()
    );
    for (i, row) in rows.iter().enumerate() {
        let Row {
            network,
            claim,
            policies,
            verdict,
        } = row;
        let digest = sha256::hex(verdict.query.as_bytes());
        let spent = verdict.rlimit;
        let (status, model) = match &verdict.outcome {
            Outcome::Proved => ("proved", "null".to_string()),
            Outcome::Refuted(values) => {
                let words = values
                    .iter()
                    .map(|(key, value)| {
                        let Val::Bv(word) = value else { unreachable!() };
                        format!("{}: {word}", quoted(key))
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                ("refuted", format!("{{{words}}}"))
            }
            _ => unreachable!(),
        };
        if i > 0 {
            json.push_str(",\n");
        }
        write!(
            json,
            "    {{\"network\": {}, \"claim\": {}, \"policies\": {}, \"entry\": \"sat\", \"result\": \"{status}\", \"rlimit\": {spent}, \"query_sha256\": \"{digest}\", \"mir_replayed\": {}, \"inputs\": {model}}}",
            quoted(network), quoted(claim), quoted(policies), status == "refuted"
        ).unwrap();
        writeln!(
            md,
            "| {network} | {claim} | {policies} | sat | {status} | {spent} | `{digest}` |"
        )
        .unwrap();
    }
    json.push_str("\n  ]\n}\n");
    (json, md)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| env::temp_dir().join("scratch-smt-spatial-prog"));
    let (json, md) = reports(&suite::run_in(&Cache::live(), true)?);
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("spatial_prog_certs.json"), json)?;
    fs::write(dir.join("spatial_prog_certs.md"), md)?;
    Ok(())
}
