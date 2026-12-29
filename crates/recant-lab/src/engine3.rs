use crate::ingest::{Source, compact, files};
use anyhow::Result;
use regex_lite::Regex;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

fn read(path: &Path) -> Result<String> {
    Ok(String::from_utf8_lossy(&fs::read(path)?).into_owned())
}

fn metadata(root: &Path) -> Result<Value> {
    let mut summary = json!({});
    for file in ["remote-final.log", "remote.log"] {
        let path = root.join("sim-engine3-review-r3").join(file);
        if !path.try_exists()? {
            continue;
        }
        let content = read(&path)?;
        let mut lines = content.lines().map(str::trim).filter(|l| !l.is_empty());
        let sha = lines.next().unwrap_or("");
        if (7..=40).contains(&sha.len()) && sha.bytes().all(|b| b.is_ascii_hexdigit()) {
            summary["commit"] = sha.chars().take(12).collect::<String>().into();
            if let Some(branch) = lines.next() {
                summary["branch"] = branch.into();
            }
            break;
        }
    }
    Ok(summary)
}

fn suite(
    id: &str,
    note: &str,
    paths: &[PathBuf],
    params: Value,
    metrics: Value,
    verdict: &str,
) -> Value {
    json!({"run_id":id,"engine":"engine3-ngspice","domain":"simulation","pdk":"gf180","corner":"TT",
      "params":params,"metrics":metrics,"verdict":verdict,"artifact_paths":paths,"notes":note})
}

fn spice(dir: &Path) -> Result<Option<Value>> {
    let decks = files(dir, "cir", 0)?;
    let live = dir.join("live_test.log");
    let clean = dir.join("run_clean.log");
    if decks.is_empty() && !live.try_exists()? && !clean.try_exists()? {
        return Ok(None);
    }
    let mut metrics = json!({"local_cir_decks":decks.len()});
    let mut paths: Vec<_> = decks.iter().take(6).cloned().collect();
    let mut verdict = "INDEXED";
    if live.try_exists()? {
        let content = read(&live)?;
        paths.insert(0, live);
        let pattern = Regex::new(
            r"LIVE_NGSPICE\s+(\S+)\s+\|\s+fwd\s+E_del=\s*[0-9.]+fJ\s+E_net=\s*[0-9.]+fJ\s+eta=([0-9.]+)%\s+\|\s+rev\s+E_del=\s*[0-9.]+fJ\s+E_net=\s*[0-9.]+fJ\s+eta=([0-9.]+)%",
        )?;
        let mut names = std::collections::HashSet::new();
        for m in pattern.captures_iter(&content) {
            names.insert(m[1].to_owned());
            let fwd = m[2].parse::<f64>()?;
            match &m[1] {
                "adder2_3_2" => {
                    metrics["adder2_fwd_recovery_pct"] = fwd.into();
                    metrics["adder2_rev_recovery_pct"] = m[3].parse::<f64>()?.into();
                }
                "rot_toffoli4" => metrics["rot_toffoli4_recovery_pct"] = fwd.into(),
                "swap_10" => metrics["swap_10_recovery_pct"] = fwd.into(),
                _ => {}
            }
        }
        if !names.is_empty() {
            metrics["live_cases_measured"] = names.len().into();
        }
        if content.contains("test result: ok.") && content.contains("; 0 failed;") {
            verdict = "PASS";
        } else if content.contains("FAILED") {
            verdict = "FAIL";
        }
    }
    if clean.try_exists()? {
        let ok = read(&clean)?.contains("ALL_NGSPICE_CLEAN");
        paths.push(clean);
        metrics["all_ngspice_clean"] = ok.into();
        if ok && verdict == "INDEXED" {
            verdict = "PASS";
        }
    }
    Ok(Some(suite(
        "e3-spice-check-suite",
        "Engine 3 GF180 R4LAL-2W live ngspice 45.2 transistor deck suite",
        &paths,
        json!({"suite":"r4lal-2w-real-transistors","deck_count":decks.len()}),
        metrics,
        verdict,
    )))
}

fn measures(path: PathBuf, summary: &mut Value) -> Result<Option<Value>> {
    if !path.try_exists()? {
        return Ok(None);
    }
    let pattern = Regex::new(
        r"^(\S+)\s+\S+\s+\S+\s+exact_match\s+(True|False)\s+\d+\s+measurements\s+[0-9.]+\s+[0-9.]+\s+[-0-9.]+\s+([0-9.]+)\s+[0-9.]+\s+ideal\s+(\[.*\])",
    )?;
    let mut metrics = json!({});
    let (mut n, mut exact, mut zero) = (0, 0, true);
    for m in read(&path)?
        .lines()
        .filter_map(|l| pattern.captures(l.trim()))
    {
        n += 1;
        exact += i32::from(&m[2] == "True");
        zero &= &m[4] == "[]";
        if matches!(&m[1], "adder2_fwd" | "adder2_rev") {
            metrics[format!("{}_recovery_pct", &m[1])] = format!("{:.3}", m[3].parse::<f64>()?)
                .parse::<f64>()?
                .into();
        }
    }
    if n == 0 {
        return Ok(None);
    }
    metrics["decks_checked"] = n.into();
    metrics["exact_match_passed"] = exact.into();
    metrics["zero_ideal_switches"] = zero.into();
    summary["measures_decks_passed"] = format!("{exact}/{n}").into();
    summary["zero_ideal_switches"] = zero.into();
    Ok(Some(suite(
        "e3-review-r2-measures",
        "Engine 3 GF180 R4LAL-2W review measures (exact_match & zero ideal switches)",
        &[path],
        json!({"suite":"engine3-measures","decks":n}),
        metrics,
        if exact == n && zero { "PASS" } else { "FAIL" },
    )))
}

fn recovery(path: PathBuf) -> Result<Option<Value>> {
    if !path.try_exists()? {
        return Ok(None);
    }
    let content = read(&path)?;
    let pattern =
        Regex::new(r"^\S+\s+E_del_fJ\s+[0-9.]+\s+E_net_fJ\s+[0-9.]+\s+recovery_pct\s+([0-9.]+)$")?;
    let mut pcts = vec![];
    for m in content.lines().filter_map(|l| pattern.captures(l.trim())) {
        pcts.push(m[1].parse::<f64>()?);
    }
    if pcts.is_empty() {
        return Ok(None);
    }
    pcts.sort_by(f64::total_cmp);
    let zero = content.contains("scratch digital zero:");
    let both = content.contains("Results match both runs");
    let rounded = |n: f64| format!("{n:.2}").parse::<f64>();
    let metrics = json!({"live_decks":pcts.len(),"min_recovery_pct":rounded(pcts[0])?,"max_recovery_pct":rounded(*pcts.last().unwrap())?,
       "scratch_zero_verified":zero,"results_match_both_runs":both});
    Ok(Some(suite(
        "e3-review-r3-recovery",
        "Engine 3 Round-3 live recovery verification across 22 decks",
        &[path],
        json!({"suite":"engine3-r3-recovery","decks":pcts.len()}),
        metrics,
        if zero && both { "PASS" } else { "CONDITIONAL" },
    )))
}

pub fn collect(src: &mut Source<'_>) -> Result<Value> {
    let mut summary = metadata(src.root)?;
    let r2 = src.root.join("sim-engine3-review-r2");
    let start = src.runs.len();
    if let Some(run) = spice(&src.root.join("sim-engine3-spice-check"))? {
        summary
            .as_object_mut()
            .unwrap()
            .extend(run["metrics"].as_object().unwrap().clone());
        src.runs.push(run);
    }
    src.runs
        .extend(measures(r2.join("measures.txt"), &mut summary)?);
    if let Some(run) = recovery(src.root.join("sim-engine3-review-r3/recovery.txt"))? {
        summary
            .as_object_mut()
            .unwrap()
            .extend(run["metrics"].as_object().unwrap().clone());
        src.runs.push(run);
    }
    let path = r2.join("island.json");
    if let Some(data) = src.load(&path, false)? {
        let mut run = suite(
            "e3-review-r2-island-adder4",
            "Engine 3 ASTA island verification (adder4)",
            &[path],
            json!({"name":data["name"].as_str().unwrap_or("adder4"),"node":data["node"]}),
            compact(&data),
            if data["passed"] == true {
                "PASS"
            } else {
                "FAIL"
            },
        );
        run["engine"] = "engine3-asta".into();
        src.runs.push(run);
    }
    for row in &mut src.runs[start..] {
        row["host"] = json!(src.host);
        row["git_sha"] = summary["commit"].clone();
        row["branch"] = summary["branch"].clone();
    }
    Ok(summary)
}
