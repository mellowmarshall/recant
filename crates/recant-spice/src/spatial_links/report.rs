use std::collections::BTreeMap;
use std::fmt::Write;

use recant_energy::spatial_yield::{
    fabric::{Domain, Model, Prices},
    pvt::Corner,
    workloads::{Channel, Island, Workload},
};

use super::{
    ANALYTICAL_PROVENANCE, LinkSignoffError, LinkSpec, LinkTransientMetrics, MAX_SWEEP_CASES,
    SCHEMA, SPICE_PROVENANCE, build_deck, simulate, tools,
};
use crate::audit_report::{escape_json_str as quote, format_json_f64 as number};

#[doc = "Comparison against the nominal one-bit envelope and the center sample deadline."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkSignoffVerdict {
    #[doc = "Only the analytical model ran."]
    NotRun,
    #[doc = "The transient is within the nominal energy, timing and eye limits."]
    Pass,
    #[doc = "The transient exceeds at least one nominal limit."]
    Fail,
}

#[doc = "One generated deck, its nominal budget and optional live measurements."]
#[derive(Clone, Debug, PartialEq)]
pub struct LinkCase {
    #[doc = "Requested geometry and waveform."]
    pub spec: LinkSpec,
    #[doc = "Exact batch input used for simulation."]
    pub deck: String,
    #[doc = "Nominal one-bit traversal energy in fJ, including endpoint costs."]
    pub budget_fj_per_bit: f64,
    #[doc = "Nominal one-bit traversal latency in ps."]
    pub budget_ps: f64,
    #[doc = "Measurements are absent in deck-only mode."]
    pub transient: Option<LinkTransientMetrics>,
}

impl LinkCase {
    #[doc = "Require a measured eye of at least 10% of the source swing before the bit center and stay inside both nominal budgets."]
    pub fn verdict(&self) -> LinkSignoffVerdict {
        let Some(m) = self.transient else {
            return LinkSignoffVerdict::NotRun;
        };
        if self.spec.validate().is_ok()
            && self.budget_fj_per_bit.is_finite()
            && self.budget_ps.is_finite()
            && m.is_physical(&self.spec)
            && m.energy_fj_per_bit <= self.budget_fj_per_bit
            && m.delay_ps <= self.budget_ps
            && m.delay_ps < 0.25 * self.spec.period_s * 1e12
            && m.swing_v >= 0.1 * self.spec.vdd_v
        {
            LinkSignoffVerdict::Pass
        } else {
            LinkSignoffVerdict::Fail
        }
    }
}

#[doc = "Deterministically ordered cases keyed by unique sweep label."]
pub type LinkSuite = BTreeMap<String, LinkCase>;

fn budget(spec: &LinkSpec) -> Result<(f64, f64), LinkSignoffError> {
    let workload = Workload {
        name: spec.name.clone(),
        islands: ["source", "sink"]
            .map(|name| Island {
                stage: name.into(),
                domain: Domain::Lal2,
                steps: 1.0,
                cycles: 1,
            })
            .into(),
        channels: vec![Channel {
            src: 0,
            dst: 1,
            length_mm: spec.length_mm,
            words: 1,
            word_bits: 1,
            capacity: 1,
        }],
    };
    let cost = Model::new(&workload, Prices::default())
        .and_then(|m| m.link(0, spec.fabric.budget(), Corner::default()))
        .map_err(LinkSignoffError::Budget)?;
    Ok((cost.energy_pj() * 1000.0, cost.delay_ps()))
}

#[doc = "Validate and price every case before optionally executing the bounded suite. An analytical run never receives a passing signoff."]
pub fn evaluate_suite(specs: &[LinkSpec], run_live: bool) -> Result<LinkSuite, LinkSignoffError> {
    if !(1..=MAX_SWEEP_CASES).contains(&specs.len()) {
        return Err(LinkSignoffError::InvalidParameter("sweep size"));
    }
    let mut suite = LinkSuite::new();
    for spec in specs {
        if suite.contains_key(&spec.name) {
            return Err(LinkSignoffError::InvalidParameter("duplicate name"));
        }
        let deck = build_deck(spec)?;
        let (budget_fj_per_bit, budget_ps) = budget(spec)?;
        suite.insert(
            spec.name.clone(),
            LinkCase {
                spec: spec.clone(),
                deck,
                budget_fj_per_bit,
                budget_ps,
                transient: None,
            },
        );
    }
    if run_live {
        let tools = tools()?;
        for row in suite.values_mut() {
            row.transient = Some(simulate(&row.spec, &row.deck, &tools)?);
        }
    }
    Ok(suite)
}

fn measured_json(row: &LinkCase) -> String {
    let Some(m) = row.transient else {
        return "null".into();
    };
    format!(
        concat!(
            "{{\"provenance\": {}, \"energy_fj_per_bit\": {}, \"delay_ps\": {}, ",
            "\"swing_v\": {}, \"eta_recovery\": {}, \"peak_a\": {}, \"rms_a\": {}, ",
            "\"stored_energy_drift_ratio\": {}, \"energy_budget_ratio\": {}, \"delay_budget_ratio\": {}}}"
        ),
        quote(SPICE_PROVENANCE),
        number(m.energy_fj_per_bit),
        number(m.delay_ps),
        number(m.swing_v),
        m.eta_recovery.map(number).unwrap_or_else(|| "null".into()),
        number(m.peak_a),
        number(m.rms_a),
        number(m.stored_energy_drift_ratio),
        number(m.energy_fj_per_bit / row.budget_fj_per_bit),
        number(m.delay_ps / row.budget_ps)
    )
}

#[doc = "RFC 8259 output with explicit nulls for absent or non-finite values."]
pub fn suite_to_json(suite: &LinkSuite) -> String {
    let mut out = format!(
        "{{\n  \"schema\": {},\n  \"calibrated\": false,\n  \"analytical_provenance\": {},\n  \"cases\": [",
        quote(SCHEMA),
        quote(ANALYTICAL_PROVENANCE)
    );
    for (i, (name, row)) in suite.iter().enumerate() {
        if i != 0 {
            out.push(',');
        }
        let s = &row.spec;
        let _ = write!(
            out,
            concat!(
                "\n    {{\"name\": {}, \"fabric\": {}, \"length_mm\": {}, \"period_s\": {}, ",
                "\"sim_cycles\": {}, \"window_cycles\": 2, \"bits_per_cycle\": {}, ",
                "\"budget_fj_per_bit\": {}, \"budget_ps\": {}, \"transient\": {}, \"verdict\": \"{:?}\"}}"
            ),
            quote(name),
            quote(s.fabric.key()),
            number(s.length_mm),
            number(s.period_s),
            s.sim_cycles,
            s.fabric.bits_per_cycle(),
            number(row.budget_fj_per_bit),
            number(row.budget_ps),
            measured_json(row),
            row.verdict()
        );
    }
    out.push_str("\n  ]\n}\n");
    out
}

fn cell(name: &str) -> String {
    name.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('\\', "\\\\")
        .replace('|', "\\|")
        .replace('\x60', "\\\x60")
        .replace(char::is_control, " ")
}

fn display(value: Option<f64>) -> String {
    match value {
        Some(x) if x.is_finite() => format!("{x:.7e}"),
        _ => "—".into(),
    }
}

#[doc = "Markdown report separating measured channel behavior from uncalibrated system budgets."]
pub fn suite_to_markdown(suite: &LinkSuite) -> String {
    let mut out = format!(
        "# Edition 2028 spatial links\n\n{ANALYTICAL_PROVENANCE} nominal recant-energy budgets include endpoint and transport costs for one bit. No silicon calibration.\n\n"
    );
    if suite.values().any(|r| r.transient.is_some()) {
        let _ = writeln!(
            out,
            "{SPICE_PROVENANCE} over the final two cycles. Each ramp carries one bit. Serial and optical cycles carry two alternating bits. WDM covers the electrical modulator driver and TIA only.\n"
        );
        out.push_str("Pass requires energy and delay within budget, delay below a quarter period and sampled swing at least 10% of the source swing. Recovery is relative to CV².\n\n");
    }
    out.push_str("| Case | Fabric | Length (mm) | Budget (fJ/bit) | Budget (ps) | Measured (fJ/bit) | Delay (ps) | Swing (V) | Recovery | Peak (A) | RMS (A) | Drift ratio | Verdict |\n");
    out.push_str("|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|\n");
    for (name, row) in suite {
        let m = row.transient;
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {:?} |",
            cell(name),
            row.spec.fabric.key(),
            display(Some(row.spec.length_mm)),
            display(Some(row.budget_fj_per_bit)),
            display(Some(row.budget_ps)),
            display(m.map(|x| x.energy_fj_per_bit)),
            display(m.map(|x| x.delay_ps)),
            display(m.map(|x| x.swing_v)),
            display(m.and_then(|x| x.eta_recovery)),
            display(m.map(|x| x.peak_a)),
            display(m.map(|x| x.rms_a)),
            display(m.map(|x| x.stored_energy_drift_ratio)),
            row.verdict()
        );
    }
    out
}
