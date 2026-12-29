use crate::ingest::{Source, compact, files, slug};
use crate::normalize::text;
use anyhow::Result;
use regex_lite::Regex;
use serde_json::{Value, json};
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

fn domain(name: &str) -> &'static str {
    let lower = name.to_lowercase();
    let has = |tokens: &[&str]| tokens.iter().any(|s| lower.contains(s));
    if has(&["virtual-lab", "engine4"]) {
        "virtual-lab"
    } else if has(&["magnet", "coil", "htree", "shuttle", "battery-ladder"]) {
        "magnetics"
    } else if has(&["thermal", "3d-cube", "moonshot1"]) {
        "thermal"
    } else if has(&["discovery", "bitnet", "reversible"]) {
        "reversible-logic"
    } else if has(&["gds", "pex", "abutted", "trim", "layout", "floorplan"]) {
        "layout"
    } else {
        "simulation"
    }
}

fn pdk(s: &str) -> &'static str {
    let s = s.to_lowercase();
    if s.contains("asap7") || s.contains("7nm") {
        "asap7"
    } else if s.contains("gf180") {
        "gf180"
    } else {
        ""
    }
}

fn nested(data: &Value, depth: u8, fail: &mut bool, pass: &mut bool) {
    if depth > 4 {
        return;
    }
    if let Some(obj) = data.as_object() {
        for field in ["passed", "ok", "arith_ok", "all_passed", "verified"] {
            if let Some(ok) = data[field].as_bool() {
                *fail |= !ok;
                *pass |= ok;
            }
        }
        *fail |= !text(data, "error").is_empty();
        for child in obj.values() {
            nested(child, depth + 1, fail, pass);
        }
    } else if let Some(list) = data.as_array() {
        for child in list.iter().take(200) {
            nested(child, depth + 1, fail, pass);
        }
    }
}

fn verdict(data: &Value) -> &'static str {
    if !data.is_object() {
        return "INDEXED";
    }
    let (mut fail, mut pass) = (false, false);
    nested(data, 0, &mut fail, &mut pass);
    for field in ["verdict", "status"] {
        match text(data, field).to_uppercase().as_str() {
            "PASS" | "OK" | "GO" | "VERIFIED" => return if fail { "FAIL" } else { "PASS" },
            "FAIL" | "FAILED" | "ERROR" => return "FAIL",
            "BLOCK" | "BLOCKED" | "NO-GO" | "NOGO" => return "BLOCK",
            "RUNAWAY" => return "RUNAWAY",
            "CONDITIONAL" | "HOLD" | "ADVISORY" => return "CONDITIONAL",
            _ => {}
        }
    }
    if fail {
        "FAIL"
    } else if pass {
        "PASS"
    } else {
        "INDEXED"
    }
}

fn report_verdict(head: &str) -> Result<&'static str> {
    let label = Regex::new(r"^(?:verdict|conclusion|status|decision)\s*:\s*")?;
    let stop = Regex::new(r"(?:^|\.\s+)no-go\b|^block(?:ed)?\b")?;
    let hold = Regex::new(r"(?:^|\.\s+)hold\b|advisory|do not freeze|do not claim|not viable")?;
    let go = Regex::new(r"^(?:pass|go)\b|passes official foundry drc|pass official drc")?;
    let (mut block, mut conditional, mut pass) = (false, false, false);
    for line in head.lines().take(45) {
        let line = line.replace(['*', '_', '\x60'], "").to_lowercase();
        let raw = line.trim();
        if raw.starts_with(['#', '|']) {
            continue;
        }
        let value = label.replace(raw, "");
        block |= stop.is_match(&value);
        conditional |= hold.is_match(&value);
        pass |= go.is_match(&value);
    }
    Ok(if block && !pass {
        "BLOCK"
    } else if conditional || block {
        "CONDITIONAL"
    } else if pass {
        "PASS"
    } else {
        "INDEXED"
    })
}

fn report(path: &Path, name: &str, count: Option<usize>) -> Result<Value> {
    let mut bytes = vec![];
    File::open(path)?.take(16000).read_to_end(&mut bytes)?;
    let head = String::from_utf8_lossy(&bytes)
        .chars()
        .take(4000)
        .collect::<String>();
    let title = head
        .lines()
        .find(|l| !l.trim().is_empty())
        .map(|l| l.trim_start_matches(['#', ' ']).trim())
        .unwrap_or(name);
    let size = path.metadata()?.len();
    let (params, metrics, process) = if let Some(n) = count {
        (
            json!({"directory":name,"kind":"report"}),
            json!({"json_artifacts":n,"report_bytes":size}),
            pdk(&format!("{name} {head}")),
        )
    } else {
        (
            json!({"report_name":name}),
            json!({"bytes":size}),
            pdk(&head),
        )
    };
    Ok(
        json!({"run_id":format!("report-{}",slug(name)),"engine":"program-report","domain":domain(name),"pdk":process,
       "params":params,"metrics":metrics,"verdict":report_verdict(&head)?,"artifact_paths":[path],
       "notes":title.chars().take(200).collect::<String>()}),
    )
}

pub fn collect(src: &mut Source<'_>) -> Result<()> {
    if !src.root.try_exists()? {
        return Ok(());
    }
    let start = src.runs.len();
    let mut entries = fs::read_dir(src.root)?
        .map(|e| e.map(|entry| entry.path()))
        .collect::<std::io::Result<Vec<_>>>()?;
    entries.sort();
    for entry in entries {
        let name = entry.file_name().unwrap().to_string_lossy();
        if !name.starts_with("track") && !name.starts_with("moonshot") {
            continue;
        }
        if entry.is_file() && name.ends_with(".md") {
            src.runs
                .push(report(&entry, &name[..name.len() - 3], None)?);
            continue;
        }
        if !entry.is_dir() {
            continue;
        }
        let mut jsons = files(&entry, "json", 1)?;
        jsons.retain(|p| {
            !matches!(
                p.file_name().unwrap().to_str().unwrap_or(""),
                ".rustc_info.json"
                    | "fleet-shape.json"
                    | "playbook.json"
                    | "round2_env.json"
                    | "round2_size.json"
                    | "package.json"
                    | "tsconfig.json"
            )
        });
        let file = entry.join("REPORT.md");
        if file.try_exists()? {
            src.runs.push(report(&file, &name, Some(jsons.len()))?);
        }
        for path in jsons {
            let Some(data) = src.load(&path, true)? else {
                continue;
            };
            let rel = path.strip_prefix(&entry)?.with_extension("");
            let rel = rel.to_string_lossy();
            src.runs.push(json!({"run_id":format!("artifact-{}-{}",slug(&name),slug(&rel)),
                "engine":"program-artifact","domain":domain(&name),"pdk":pdk(&format!("{name} {rel}")),
                "corner":text(&data,"corner"),"params":{"directory":name,"artifact":rel},
                "metrics":compact(&data),"verdict":verdict(&data),"artifact_paths":[path],
                "notes":format!("Indexed artifact {name}/{rel}.json")}));
        }
    }
    for row in &mut src.runs[start..] {
        row["host"] = json!(src.host);
    }
    Ok(())
}
