use crate::ingest::{Source, compact, select, slug};
use crate::normalize::text;
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::path::Path;

struct Review<'a> {
    commit: &'a str,
    linux: &'a str,
    path: &'a Path,
}

fn numeric(v: &Value) -> Result<f64> {
    v.as_f64()
        .or_else(|| v.as_str()?.parse().ok())
        .filter(|n| n.is_finite())
        .context("invalid Engine 1 measurement")
}

fn summarize(out: &mut Value, key: &str, metric: &Value, digits: usize) -> Result<()> {
    if !metric.is_null() {
        out[key] = format!("{:.*}", digits, numeric(metric)?)
            .parse::<f64>()?
            .into();
    }
    Ok(())
}

impl Review<'_> {
    fn base(&self, id: &str, note: &str) -> Value {
        json!({"run_id":id,"host":self.linux,"git_sha":self.commit,
          "branch":"feat/fast-resonant-pss-sim","engine":"engine1-pss","domain":"simulation",
          "pdk":"gf180","corner":"TT","artifact_paths":[self.path],"notes":note,"verdict":"PASS"})
    }

    fn entry(&self, id: &str, data: &Value, host: &str, note: &str) -> Result<Value> {
        let mut row = self.base(id, note);
        row["host"] = host.into();
        if !data["process"].is_null() {
            row["pdk"] = data["process"].clone();
        }
        row["params"] = select(
            data,
            &[
                "circuit",
                "physical_mos",
                "representative_mos",
                "copies",
                "baseline",
                "tank",
                "orbit_clocks",
                "steps",
                "sram_read_ports_per_tile",
                "asta_cell",
                "cache",
            ],
        );
        row["metrics"] = select(
            data,
            &[
                "warm_speedup",
                "with_setup_speedup",
                "core_err_pct",
                "channel_err_pct",
                "clock_max_mv",
                "phase_err_deg",
                "fast_bit_errors",
                "solve_s",
                "spice_s",
            ],
        );
        if !data["fast_bit_errors"].is_null() && numeric(&data["fast_bit_errors"])? != 0.0 {
            row["verdict"] = "FAIL".into();
        }
        Ok(row)
    }

    fn sensitivity(&self, name: &str, entry: &Value) -> Result<Value> {
        let fault = !name.to_lowercase().contains("baseline");
        let mut row = self.base(
            &format!("e1-sensitivity-{}", slug(name)),
            &format!("Engine 1 LUT sensitivity check: {name}"),
        );
        row["params"] = json!({"sensitivity_case":name,"fault_injected":fault});
        row["metrics"] = compact(entry);
        if fault
            && (entry["core_err_pct"].is_null() || numeric(&entry["core_err_pct"])?.abs() <= 1.0)
        {
            row["verdict"] = "FAIL".into();
        }
        Ok(row)
    }
}

pub fn collect(src: &mut Source<'_>) -> Result<Value> {
    let dir = src.root.join("sim-engine1-review-r2/artifacts");
    let path = dir.join("round2_measurements.json");
    let mut summary = json!({});
    let Some(data) = src.load(&path, false)? else {
        return Ok(summary);
    };
    let sha = data["commit"]
        .as_str()
        .unwrap_or("a0c67a35")
        .chars()
        .take(12)
        .collect::<String>();
    let linux = data["machines"]["linux"]
        .as_str()
        .unwrap_or(&src.host)
        .to_owned();
    let review = Review {
        commit: &sha,
        linux: &linux,
        path: &path,
    };
    let machine = |key: &str| data["machines"][key].as_str().unwrap_or("apple-m5");
    for (key, id) in [
        ("grouped_50k", "e1-m5-grouped-50k"),
        ("explicit50", "e1-m5-explicit-50k"),
    ] {
        if data[key].is_object() {
            src.runs.push(review.entry(
                id,
                &data[key],
                machine(key),
                &format!("Engine 1 round2 {key}"),
            )?);
        }
    }
    summarize(
        &mut summary,
        "m5_warm_50k_speedup",
        &data["grouped_50k"]["warm_speedup"],
        3,
    )?;
    summarize(
        &mut summary,
        "core_err_50k_pct",
        &data["grouped_50k"]["core_err_pct"],
        4,
    )?;
    for (idx, entry) in data["mac_verify"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        if !entry.is_object() {
            continue;
        }
        let note = format!("Engine 1 M5 verify #{idx} ({})", text(entry, "circuit"));
        src.runs.push(review.entry(
            &format!("e1-m5-mac-verify-{idx}"),
            entry,
            machine("mac_verify"),
            &note,
        )?);
        if entry["physical_mos"] == 2304 && !entry["warm_speedup"].is_null() {
            summarize(
                &mut summary,
                "m5_mac_row_warm_speedup",
                &entry["warm_speedup"],
                3,
            )?;
            summarize(
                &mut summary,
                "m5_mac_row_cold_speedup",
                &entry["with_setup_speedup"],
                3,
            )?;
        }
    }
    for (key, note) in [
        ("asap7", "Engine 1 Linux ASAP7"),
        ("row", "Engine 1 Linux extracted 3-PE MAC row"),
    ] {
        if data["linux"][key].is_object() {
            src.runs.push(review.entry(
                &format!("e1-linux-{key}"),
                &data["linux"][key],
                &linux,
                note,
            )?);
        }
    }
    summarize(
        &mut summary,
        "linux_row_warm_speedup",
        &data["linux"]["row"]["warm_speedup"],
        3,
    )?;
    for (idx, entry) in data["linux"]["verify"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        if !entry.is_object() {
            continue;
        }
        src.runs.push(review.entry(
            &format!("e1-linux-verify-{idx}"),
            entry,
            &linux,
            &format!("Engine 1 Linux verify #{idx}"),
        )?);
        if entry["physical_mos"] == 50000 {
            summarize(
                &mut summary,
                "linux_warm_50k_speedup",
                &entry["warm_speedup"],
                3,
            )?;
        }
    }
    for (name, entry) in data["sensitivity"].as_object().into_iter().flatten() {
        if entry.is_object() {
            src.runs.push(review.sensitivity(name, entry)?);
        }
    }
    for name in ["asap7", "fredkin"] {
        let file = format!("round2_{name}.json");
        let path = dir.join(&file);
        if let Some(c) = src.load(&path, false)? {
            let mut row = review.base(
                &format!("e1-char-{name}"),
                &format!("Engine 1 cell characterization ({file})"),
            );
            row["pdk"] = c["pdk"].clone();
            row["corner"] = c.get("corner").cloned().unwrap_or_else(|| "TT".into());
            row["params"] = select(&c, &["waveform", "f_clk_hz", "vdd_v", "pdk"]);
            row["metrics"] = compact(&c["cells"][0]);
            row["artifact_paths"] = json!([path]);
            src.runs.push(row);
        }
    }
    Ok(summary)
}
