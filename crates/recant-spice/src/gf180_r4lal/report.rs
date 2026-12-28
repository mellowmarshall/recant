#![doc = "Deterministic JSON and Markdown reporting for GF180MCU R4LAL-Q2 signoff suites."]

use std::collections::BTreeMap;
use std::fmt::Write;

use crate::audit_report::{escape_json_str as quote, format_json_f64 as raw_number};

use super::cmos_deck::build_cmos_deck;
use super::deck::build_r4lal_deck;
use super::metrics::{CmosMetrics, R4lalMetrics};
use super::pdk::{GF180_PINNED_COMMIT, GF180_SOURCE_REPO, Gf180Pdk};
use super::spec::{CmosControlSpec, DriveKind, R4lalSpec};
use super::{
    Gf180Error, MAX_SWEEP_CASES, OFFLINE_PROVENANCE, READINESS_STATUS, SCHEMA, SPICE_PROVENANCE,
    simulate_cmos, simulate_r4lal, tools,
};

#[doc = "Explicit pre-tapeout hardware gates still required before physical silicon freeze."]
pub const HARDWARE_READINESS_CAVEATS: [&str; 4] = [
    "Default presets use fixed schematic capacitances (5 fF node wire caps, 4 pF pad caps); routed KLayout DRC/LVS/PEX extraction is required before finalizing array count M (non-5 fF wire_cap_ff values act as detuning).",
    "Commercial miniature ferrite power chokes (e.g., 1812PS) degrade to Q=11-21 at 1-3 MHz; board bring-up requires VNA-verified high-Q RF toroids (FT50-61/T80-2) or tuned resonators.",
    "Sustainer pulse timing in single-deck runs uses deterministic PWL commands; closed-loop on-chip timing integration (~10 uW at 1.9 V in separate characterization) must be co-simulated post-layout.",
    "Low-voltage 1.9 V operation of GF180MCU 3.3 V FETs requires foundry signoff qualification for production yield; each report certifies only the specific cases executed live.",
];

#[doc = "Pass/fail verdict for one evaluated GF180MCU case."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gf180SignoffVerdict {
    #[doc = "Deck generated and validated without running live ngspice."]
    NotRun,
    #[doc = "Live ngspice 45.2 simulation passed all functional, rail, and settling gates."]
    Pass,
    #[doc = "Live simulation failed one or more functional, rail, or settling bounds."]
    Fail,
}

impl Gf180SignoffVerdict {
    fn as_str(self) -> &'static str {
        match self {
            Self::NotRun => "not_run",
            Self::Pass => "pass",
            Self::Fail => "fail",
        }
    }
}

#[doc = "One validated GF180MCU R4LAL case with generated deck and optional live metrics."]
#[derive(Clone, Debug, PartialEq)]
pub struct R4lalCase {
    #[doc = "Validated simulation configuration."]
    pub spec: R4lalSpec,
    #[doc = "Exact generated ngspice batch deck."]
    pub deck: String,
    #[doc = "Live ngspice 45.2 metrics when executed."]
    pub metrics: Option<R4lalMetrics>,
}

impl R4lalCase {
    #[doc = "Compute verdict against all physical, logic, and settling bounds."]
    pub fn verdict(&self) -> Gf180SignoffVerdict {
        match self.metrics {
            None => Gf180SignoffVerdict::NotRun,
            Some(m) if m.is_passing(&self.spec) => Gf180SignoffVerdict::Pass,
            Some(_) => Gf180SignoffVerdict::Fail,
        }
    }
}

#[doc = "One validated matched GF180MCU CMOS control case with optional live metrics."]
#[derive(Clone, Debug, PartialEq)]
pub struct CmosCase {
    #[doc = "Validated CMOS reference configuration."]
    pub spec: CmosControlSpec,
    #[doc = "Exact generated ngspice batch deck."]
    pub deck: String,
    #[doc = "Live ngspice 45.2 metrics when executed."]
    pub metrics: Option<CmosMetrics>,
}

impl CmosCase {
    #[doc = "Compute verdict for the CMOS baseline."]
    pub fn verdict(&self) -> Gf180SignoffVerdict {
        match self.metrics {
            None => Gf180SignoffVerdict::NotRun,
            Some(m) if m.is_passing(&self.spec) => Gf180SignoffVerdict::Pass,
            Some(_) => Gf180SignoffVerdict::Fail,
        }
    }
}

#[doc = "Complete deterministic suite pairing R4LAL cases with matched GF180MCU CMOS baselines."]
#[derive(Clone, Debug, PartialEq)]
pub struct Gf180SignoffSuite {
    #[doc = "Ordered R4LAL cases keyed by unique case name."]
    pub r4lal: BTreeMap<String, R4lalCase>,
    #[doc = "Ordered CMOS reference cases keyed by unique case name."]
    pub cmos: BTreeMap<String, CmosCase>,
}

impl Gf180SignoffSuite {
    #[doc = "Return true when every executed case has a passing verdict and at least one live run occurred."]
    pub fn all_live_passed(&self) -> bool {
        let mut any = false;
        for row in self.r4lal.values() {
            if row.verdict() != Gf180SignoffVerdict::Pass {
                return false;
            }
            any = true;
        }
        for row in self.cmos.values() {
            if row.verdict() != Gf180SignoffVerdict::Pass {
                return false;
            }
            any = true;
        }
        any
    }

    fn has_live_metrics(&self) -> bool {
        self.r4lal.values().any(|r| r.metrics.is_some())
            || self.cmos.values().any(|c| c.metrics.is_some())
    }
}

#[doc = "Validate all cases, verify pinned PDK bytes into a private snapshot for live runs, and evaluate."]
pub fn evaluate_suite(
    r4lal_specs: &[R4lalSpec],
    cmos_specs: &[CmosControlSpec],
    pdk: &Gf180Pdk,
    run_live: bool,
) -> Result<Gf180SignoffSuite, Gf180Error> {
    if r4lal_specs.is_empty() || r4lal_specs.len() + cmos_specs.len() > MAX_SWEEP_CASES {
        return Err(Gf180Error::InvalidParameter("sweep size"));
    }
    let mut r4lal = BTreeMap::new();
    for spec in r4lal_specs {
        if r4lal.contains_key(&spec.name) {
            return Err(Gf180Error::InvalidParameter("duplicate r4lal name"));
        }
        let deck = build_r4lal_deck(spec, pdk)?;
        r4lal.insert(
            spec.name.clone(),
            R4lalCase {
                spec: spec.clone(),
                deck,
                metrics: None,
            },
        );
    }
    let mut cmos = BTreeMap::new();
    for spec in cmos_specs {
        if cmos.contains_key(&spec.name) {
            return Err(Gf180Error::InvalidParameter("duplicate cmos name"));
        }
        let deck = build_cmos_deck(spec, pdk)?;
        cmos.insert(
            spec.name.clone(),
            CmosCase {
                spec: spec.clone(),
                deck,
                metrics: None,
            },
        );
    }
    if run_live {
        let snap = pdk.verify_and_snapshot()?;
        let t = tools()?;
        let mut live_r4lal = Vec::with_capacity(r4lal.len());
        for (key, row) in &r4lal {
            live_r4lal.push((key.clone(), build_r4lal_deck(&row.spec, snap.pdk())?));
        }
        let mut live_cmos = Vec::with_capacity(cmos.len());
        for (key, row) in &cmos {
            live_cmos.push((key.clone(), build_cmos_deck(&row.spec, snap.pdk())?));
        }
        for (key, exec_deck) in live_r4lal {
            if let Some(row) = r4lal.get_mut(&key) {
                row.metrics = Some(simulate_r4lal(&row.spec, &exec_deck, &t)?);
            }
        }
        for (key, exec_deck) in live_cmos {
            if let Some(row) = cmos.get_mut(&key) {
                row.metrics = Some(simulate_cmos(&row.spec, &exec_deck, &t)?);
            }
        }
    }
    Ok(Gf180SignoffSuite { r4lal, cmos })
}

fn clean_f64(v: f64) -> f64 {
    if v == 0.0 { 0.0 } else { v }
}

fn number(v: f64) -> String {
    raw_number(clean_f64(v))
}

fn opt_num(v: Option<f64>) -> String {
    match v {
        Some(x) => number(x),
        None => "null".into(),
    }
}

fn opt_u32(v: Option<u32>) -> String {
    match v {
        Some(x) => x.to_string(),
        None => "null".into(),
    }
}

fn md_cell(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '|' => out.push_str("\\|"),
            '\\' => out.push_str("\\\\"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\n' | '\r' => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

fn md_fixed(v: f64, prec: usize) -> String {
    if !v.is_finite() {
        return "—".into();
    }
    let x = clean_f64(v);
    format!("{x:.prec$}")
}

fn md_signed(v: f64, prec: usize) -> String {
    if !v.is_finite() {
        return "—".into();
    }
    let x = clean_f64(v);
    format!("{x:+.prec$}")
}

#[doc = "Serialize a suite to deterministic canonical JSON."]
pub fn suite_to_json(suite: &Gf180SignoffSuite) -> String {
    let live = suite.has_live_metrics();
    let provenance = if live {
        SPICE_PROVENANCE
    } else {
        OFFLINE_PROVENANCE
    };
    let mode = if live { "live" } else { "offline" };
    let mut out = String::with_capacity(4096);
    let _ = writeln!(out, "{{");
    let _ = writeln!(out, "  \"schema\": {},", quote(SCHEMA));
    let _ = writeln!(out, "  \"execution_mode\": {},", quote(mode));
    let _ = writeln!(out, "  \"provenance\": {},", quote(provenance));
    let _ = writeln!(out, "  \"readiness_status\": {},", quote(READINESS_STATUS));
    let _ = writeln!(out, "  \"pdk_repo\": {},", quote(GF180_SOURCE_REPO));
    let _ = writeln!(out, "  \"pdk_commit\": {},", quote(GF180_PINNED_COMMIT));
    out.push_str("  \"hardware_readiness_caveats\": [\n");
    for (idx, caveat) in HARDWARE_READINESS_CAVEATS.iter().enumerate() {
        let comma = if idx + 1 < HARDWARE_READINESS_CAVEATS.len() {
            ","
        } else {
            ""
        };
        let _ = writeln!(out, "    {}{comma}", quote(caveat));
    }
    out.push_str("  ],\n  \"r4lal_cases\": [\n");
    for (idx, row) in suite.r4lal.values().enumerate() {
        let comma = if idx + 1 < suite.r4lal.len() { "," } else { "" };
        let drive = match row.spec.drive {
            DriveKind::IdealFlatTop { .. } => "ideal_flat_top",
            DriveKind::SingleBatterySplitDivider(_) => "single_battery_split_divider",
        };
        let _ = writeln!(out, "    {{");
        let _ = writeln!(out, "      \"name\": {},", quote(&row.spec.name));
        let _ = writeln!(
            out,
            "      \"topology\": {},",
            quote(row.spec.topology.id())
        );
        let _ = writeln!(out, "      \"drive\": {},", quote(drive));
        let _ = writeln!(
            out,
            "      \"corner\": {},",
            quote(row.spec.corner.lib_name())
        );
        let _ = writeln!(out, "      \"temp_c\": {},", number(row.spec.temp_c));
        let _ = writeln!(out, "      \"vdd_v\": {},", number(row.spec.vdd_v));
        let _ = writeln!(out, "      \"freq_hz\": {},", number(row.spec.freq_hz));
        let _ = writeln!(
            out,
            "      \"wire_cap_ff\": {},",
            number(row.spec.wire_cap_ff)
        );
        let _ = writeln!(out, "      \"rings\": {},", row.spec.rings);
        let _ = writeln!(out, "      \"mc_seed\": {},", opt_u32(row.spec.mc_seed));
        let _ = writeln!(out, "      \"verdict\": {},", quote(row.verdict().as_str()));
        if let Some(m) = row.metrics {
            let _ = writeln!(
                out,
                "      \"battery_fj_per_op\": {},",
                number(m.battery_fj_per_op)
            );
            let _ = writeln!(
                out,
                "      \"delta_star_fj_per_op\": {},",
                opt_num(m.delta_star_fj_per_op)
            );
            let _ = writeln!(out, "      \"clock_min_v\": {},", number(m.clock_min_v));
            let _ = writeln!(out, "      \"clock_max_v\": {},", number(m.clock_max_v));
            let _ = writeln!(
                out,
                "      \"max_logic_err_v\": {},",
                number(m.max_logic_err_v)
            );
            let _ = writeln!(
                out,
                "      \"reverse_mirror_err_v\": {},",
                opt_num(m.reverse_mirror_err_v)
            );
            let _ = writeln!(
                out,
                "      \"pause_drift_v\": {},",
                opt_num(m.pause_drift_v)
            );
            let _ = writeln!(out, "      \"logic_checks\": {}", m.logic_checks);
        } else {
            out.push_str("      \"metrics\": null\n");
        }
        let _ = writeln!(out, "    }}{comma}");
    }
    out.push_str("  ],\n  \"cmos_controls\": [\n");
    for (idx, row) in suite.cmos.values().enumerate() {
        let comma = if idx + 1 < suite.cmos.len() { "," } else { "" };
        let _ = writeln!(out, "    {{");
        let _ = writeln!(out, "      \"name\": {},", quote(&row.spec.name));
        let _ = writeln!(
            out,
            "      \"corner\": {},",
            quote(row.spec.corner.lib_name())
        );
        let _ = writeln!(out, "      \"temp_c\": {},", number(row.spec.temp_c));
        let _ = writeln!(out, "      \"vdd_v\": {},", number(row.spec.vdd_v));
        let _ = writeln!(out, "      \"freq_hz\": {},", number(row.spec.freq_hz));
        let _ = writeln!(
            out,
            "      \"wire_cap_ff\": {},",
            number(row.spec.wire_cap_ff)
        );
        let _ = writeln!(out, "      \"verdict\": {},", quote(row.verdict().as_str()));
        if let Some(m) = row.metrics {
            let _ = writeln!(
                out,
                "      \"total_fj_per_op\": {},",
                number(m.total_fj_per_op)
            );
            let _ = writeln!(
                out,
                "      \"max_logic_err_v\": {}",
                number(m.max_logic_err_v)
            );
        } else {
            out.push_str("      \"metrics\": null\n");
        }
        let _ = writeln!(out, "    }}{comma}");
    }
    out.push_str("  ]\n}\n");
    out
}

#[doc = "Render a deterministic Markdown signoff summary table with safe cell escaping."]
pub fn suite_to_markdown(suite: &Gf180SignoffSuite) -> String {
    let live = suite.has_live_metrics();
    let provenance = if live {
        SPICE_PROVENANCE
    } else {
        OFFLINE_PROVENANCE
    };
    let mut out = String::with_capacity(2048);
    let _ = writeln!(out, "# GF180MCU R4LAL-Q2 Signoff Report\n");
    let _ = writeln!(out, "- Schema: `{SCHEMA}`");
    let _ = writeln!(out, "- Provenance: `{provenance}`");
    let _ = writeln!(out, "- Readiness: `{READINESS_STATUS}`");
    let _ = writeln!(out, "- PDK: `{GF180_SOURCE_REPO}@{GF180_PINNED_COMMIT}`\n");
    out.push_str("| Case | Topology | Corner | Freq (MHz) | Vdd (V) | Rings | Battery (fJ/op) | Delta Star (fJ/op) | Max Err (mV) | Verdict |\n");
    out.push_str("|---|---|---|---:|---:|---:|---:|---:|---:|---|\n");
    for row in suite.r4lal.values() {
        let name = md_cell(&row.spec.name);
        let f_mhz = md_fixed(row.spec.freq_hz / 1.0e6, 2);
        let vdd = md_fixed(row.spec.vdd_v, 2);
        match row.metrics {
            Some(m) => {
                let ds = m
                    .delta_star_fj_per_op
                    .map_or_else(|| "—".into(), |d| md_signed(d, 4));
                let _ = writeln!(
                    out,
                    "| {name} | {} | {} | {f_mhz} | {vdd} | {} | {} | {ds} | {} | {} |",
                    row.spec.topology.id(),
                    row.spec.corner.lib_name(),
                    row.spec.rings,
                    md_fixed(m.battery_fj_per_op, 3),
                    md_fixed(m.max_logic_err_v * 1e3, 3),
                    row.verdict().as_str()
                );
            }
            None => {
                let _ = writeln!(
                    out,
                    "| {name} | {} | {} | {f_mhz} | {vdd} | {} | — | — | — | {} |",
                    row.spec.topology.id(),
                    row.spec.corner.lib_name(),
                    row.spec.rings,
                    row.verdict().as_str()
                );
            }
        }
    }
    if !suite.cmos.is_empty() {
        out.push_str(
            "\n| CMOS Control | Corner | Freq (MHz) | Vdd (V) | Total (fJ/op) | Max Err (mV) | Verdict |\n",
        );
        out.push_str("|---|---|---:|---:|---:|---:|---|\n");
        for row in suite.cmos.values() {
            let name = md_cell(&row.spec.name);
            let f_mhz = md_fixed(row.spec.freq_hz / 1.0e6, 2);
            let vdd = md_fixed(row.spec.vdd_v, 2);
            match row.metrics {
                Some(m) => {
                    let _ = writeln!(
                        out,
                        "| {name} | {} | {f_mhz} | {vdd} | {} | {} | {} |",
                        row.spec.corner.lib_name(),
                        md_fixed(m.total_fj_per_op, 3),
                        md_fixed(m.max_logic_err_v * 1e3, 4),
                        row.verdict().as_str()
                    );
                }
                None => {
                    let _ = writeln!(
                        out,
                        "| {name} | {} | {f_mhz} | {vdd} | — | — | {} |",
                        row.spec.corner.lib_name(),
                        row.verdict().as_str()
                    );
                }
            }
        }
    }
    out.push_str("\n## Pre-Tapeout Gates\n");
    for caveat in HARDWARE_READINESS_CAVEATS {
        let _ = writeln!(out, "- {caveat}");
    }
    out
}
