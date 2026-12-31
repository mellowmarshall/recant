mod cli;
mod physics;
mod spec;
#[cfg(test)]
mod tests;

use crate::{Result, search};
pub(crate) use cli::cli;
pub use physics::{
    FREQ_PULL_MODEL, calibrated_spec, calibrated_spec_from_grid, calibrated_spec_from_perf,
};
use physics::{evaluate_corner, non_negative, positive};
use recant_em3d::Performance;
use serde_json::{Value, json};
pub(crate) use spec::parse_scaled_decimal;
pub use spec::{OscFamily, OscNode, OscPlane, parse_mhz_to_exact_hz, parse_spec_json};
use std::{collections::BTreeMap, f64::consts::TAU, path::Path};

#[doc = "Maximum exact integer frequency representable losslessly in IEEE-754 f64 (2^53 Hz)."]
pub const MAX_EXACT_HZ: u64 = 1_u64 << 53;
#[doc = "Minimum Barkhausen startup loop-gain margin required to pass fail-closed screening."]
pub const MIN_STARTUP_MARGIN: f64 = 1.5;
#[doc = "Startup loop-gain threshold below which marginal collapse risk is flagged."]
pub const MARGINAL_STARTUP_WARNING: f64 = 2.0;
#[doc = "Loaded tank quality threshold below which nonlinear low-Q pull risk is flagged."]
pub const LOW_Q_PULL_SCOPE_WARNING: f64 = 5.0;
#[doc = "Loaded tank quality threshold below which severe low-Q collapse risk is flagged."]
pub const MIN_LOADED_Q_RISK: f64 = 2.0;
#[doc = "Fractional frequency pull threshold above which detuning collapse risk is flagged."]
pub const MAX_FREQ_PULL_RISK: f64 = 0.05;
#[doc = "Cross-corner startup margin ratio above which corner collapse risk is flagged."]
pub const MAX_CORNER_MARGIN_SPREAD: f64 = 2.5;
#[doc = "Leakage fraction of total energy above which leakage-collapse risk is flagged."]
pub const MAX_LEAKAGE_FRACTION_RISK: f64 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[doc = "Process corner evaluated by the autonomous oscillator margin screener."]
pub enum CornerKind {
    #[doc = "Typical-typical corner (27 C)."]
    Tt,
    #[doc = "Slow-slow cold corner (-40 C)."]
    Ss,
    #[doc = "Fast-fast hot corner (125 C)."]
    Ff,
}

impl CornerKind {
    #[doc = "Canonical short corner label."]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tt => "TT",
            Self::Ss => "SS",
            Self::Ff => "FF",
        }
    }

    #[doc = "Parse a corner label case-insensitively."]
    pub fn parse(s: &str) -> Result<Self> {
        match s.trim().to_ascii_uppercase().as_str() {
            "TT" => Ok(Self::Tt),
            "SS" => Ok(Self::Ss),
            "FF" => Ok(Self::Ff),
            _ => Err(format!("unknown corner {s}, expected TT, SS or FF")),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[doc = "Resonant tank parameters per clock phase, directly compatible with recant-em3d."]
pub struct TankInput {
    #[doc = "Effective parallel inductance L_eff in henries."]
    pub l_eff_h: f64,
    #[doc = "Nominal total resonant capacitance C_total per phase in farads."]
    pub c_total_f: f64,
    #[doc = "Unloaded effective tank quality factor Q_eff at f_target."]
    pub q_eff: f64,
    #[doc = "Canonical exact integer target oscillation frequency f_target_hz in hertz."]
    pub f_target_hz: u64,
    #[doc = "Number of synchronized clock phases (1 to 16; 4 for four-phase resonant logic)."]
    pub phases: usize,
    #[doc = "Number of identical cores sharing the resonant tank array."]
    pub n_cores: u64,
}

impl TankInput {
    #[doc = "Build a tuned tank directly from an evaluated recant-em3d winding performance."]
    pub fn from_em3d(perf: &Performance, phases: usize, n_cores: u64) -> Result<Self> {
        if ![perf.f_hz, perf.l_h, perf.q_eff, perf.f_srf_hz]
            .into_iter()
            .all(positive)
            || !perf.r_ac_ohm.is_finite()
            || perf.r_ac_ohm < 0.0
            || !perf.g_loss_s.is_finite()
            || perf.g_loss_s < 0.0
        {
            return Err("invalid recant-em3d performance record".into());
        }
        if perf.f_hz < 1.0 || perf.f_hz > MAX_EXACT_HZ as f64 || perf.f_hz.fract() != 0.0 {
            return Err(format!(
                "f_target_hz {} must be an exact positive integer Hz <= {MAX_EXACT_HZ}",
                perf.f_hz
            ));
        }
        if perf.f_srf_hz <= 2.0 * perf.f_hz {
            return Err("tank SRF must exceed twice the target frequency".into());
        }
        let w = TAU * perf.f_hz;
        let x = w * perf.l_h;
        let g = perf.r_ac_ohm / (perf.r_ac_ohm * perf.r_ac_ohm + x * x) + perf.g_loss_s;
        let l_eff_h = (w * perf.q_eff * g).recip();
        let c_total_f = (w * w * l_eff_h).recip();
        let tank = Self {
            l_eff_h,
            c_total_f,
            q_eff: perf.q_eff,
            f_target_hz: perf.f_hz as u64,
            phases,
            n_cores,
        };
        tank.validate()?;
        Ok(tank)
    }

    pub(super) fn validate(&self) -> Result<()> {
        if ![self.l_eff_h, self.c_total_f, self.q_eff]
            .into_iter()
            .all(positive)
        {
            return Err("tank L_eff, C_total and Q_eff must be positive finite".into());
        }
        if self.f_target_hz == 0 || self.f_target_hz > MAX_EXACT_HZ {
            return Err(format!(
                "tank f_target_hz {} outside exact integer Hz range 1..={MAX_EXACT_HZ}",
                self.f_target_hz
            ));
        }
        if !(1..=16).contains(&self.phases) {
            return Err("tank phase count must lie in 1..=16".into());
        }
        if self.n_cores == 0 {
            return Err("tank core count must be at least 1".into());
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[doc = "Per-corner core switch, capacitive load, driver transconductance and leakage."]
pub struct CornerLoad {
    #[doc = "Process corner identifier (TT, SS or FF)."]
    pub corner: CornerKind,
    #[doc = "Junction temperature in degrees Celsius."]
    pub temp_c: i32,
    #[doc = "Effective series switch resistance R_on_eff in ohms per tank phase."]
    pub r_on_eff_ohm: f64,
    #[doc = "Core capacitive load C_core in farads per tank phase."]
    pub c_core_f: f64,
    #[doc = "Peak-to-peak sinusoidal clock voltage swing V_swing in volts."]
    pub v_swing_v: f64,
    #[doc = "Explicit small-signal startup negative transconductance gm_start_s in siemens."]
    pub gm_start_s: f64,
    #[doc = "Static corner supply leakage current I_leak_corner in amperes."]
    pub i_leak_a: f64,
}

impl CornerLoad {
    pub(super) fn validate(&self) -> Result<()> {
        if !(-55..=175).contains(&self.temp_c) {
            return Err(format!(
                "corner {} temperature {} C outside [-55, 175] C",
                self.corner.as_str(),
                self.temp_c
            ));
        }
        if !non_negative(self.r_on_eff_ohm)
            || !non_negative(self.c_core_f)
            || !positive(self.v_swing_v)
            || !positive(self.gm_start_s)
            || !non_negative(self.i_leak_a)
        {
            return Err(format!(
                "invalid electrical load parameter at corner {}",
                self.corner.as_str()
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
#[doc = "Complete autonomous LC oscillator screening specification across TT, SS and FF."]
pub struct OscScreenSpec {
    #[doc = "Validated normalized semiconductor node identifier."]
    pub node: OscNode,
    #[doc = "Optional validated EM3D coil family label."]
    pub family: Option<OscFamily>,
    #[doc = "Optional validated magnetic reference plane label."]
    pub plane: Option<OscPlane>,
    #[doc = "Provenance of the supplied startup transconductance gm_start_s."]
    pub gm_source: String,
    #[doc = "Provenance of the corner electrical load parameters."]
    pub load_provenance: String,
    #[doc = "Resonant tank specification."]
    pub tank: TankInput,
    #[doc = "Corner load definitions covering TT, SS and FF."]
    pub corners: [CornerLoad; 3],
    pub(crate) exact_l_nh: Option<(u64, f64)>,
    pub(crate) exact_c_pf: Option<(u64, f64)>,
}

impl OscScreenSpec {
    fn l_eff_nh(&self) -> f64 {
        match self.exact_l_nh {
            Some((bits, scaled)) if bits == self.tank.l_eff_h.to_bits() => scaled,
            _ => self.tank.l_eff_h * 1e9,
        }
    }

    fn c_total_pf(&self) -> f64 {
        match self.exact_c_pf {
            Some((bits, scaled)) if bits == self.tank.c_total_f.to_bits() => scaled,
            _ => self.tank.c_total_f * 1e12,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
#[doc = "Analytical and harmonic-balance screening metrics for one process corner."]
pub struct CornerResult {
    #[doc = "Process corner identifier."]
    pub corner: CornerKind,
    #[doc = "Corner temperature in degrees Celsius."]
    pub temp_c: i32,
    #[doc = "Self-consistent small-signal LC oscillation frequency in hertz."]
    pub f_osc_hz: f64,
    #[doc = "Fractional linear small-signal frequency pull (f_osc - f_target) / f_target."]
    pub freq_pull: f64,
    #[doc = "Linear small-signal frequency pull in percent."]
    pub freq_pull_pct: f64,
    #[doc = "Linear small-signal frequency pull in parts per million."]
    pub freq_pull_ppm: f64,
    #[doc = "Effective parallel tank capacitance at f_osc in farads."]
    pub c_eff_f: f64,
    #[doc = "Unloaded tank parallel resistance at f_osc in ohms."]
    pub r_p_tank_ohm: f64,
    #[doc = "Loaded effective tank parallel resistance R_p_eff in ohms."]
    pub r_p_eff_ohm: f64,
    #[doc = "Exact loaded tank quality factor Q_loaded."]
    pub q_loaded: f64,
    #[doc = "Supplied startup transconductance gm_start_s in siemens."]
    pub gm_start_s: f64,
    #[doc = "Critical startup transconductance gm_crit_s = 1 / R_p_eff in siemens."]
    pub gm_crit_s: f64,
    #[doc = "Barkhausen startup loop-gain margin M_start = gm_start_s * R_p_eff."]
    pub m_start: f64,
    #[doc = "Whether M_start meets the fail-closed 1.5 minimum."]
    pub startup_ok: bool,
    #[doc = "True when Q_loaded < 5.0 (nonlinear large-signal harmonic pull unmodeled)."]
    pub low_q_collapse_risk: bool,
    #[doc = "Harmonic-balance normalized steady-state amplitude factor sqrt(max(0, 1 - 1/M_start))."]
    pub hb_amplitude_ratio: f64,
    #[doc = "Dimensionless harmonic-balance reactive balance residual."]
    pub hb_residual: f64,
    #[doc = "Steady-state core switch ohmic dissipation per core per cycle in fJ."]
    pub e_core_ohmic_fj: f64,
    #[doc = "Steady-state static leakage dissipation per core per cycle in fJ."]
    pub e_leakage_fj: f64,
    #[doc = "Steady-state tank 1/Q dissipation per core per cycle in fJ."]
    pub e_tank_1q_fj: f64,
    #[doc = "Total steady-state dissipation per core per cycle in fJ."]
    pub e_total_fj: f64,
    #[doc = "Whether this corner carries a collapse risk."]
    pub corner_collapse_risk: bool,
    #[doc = "Specific collapse risk triggers observed at this corner."]
    pub risk_reasons: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
#[doc = "Deterministic autonomous oscillator screening report across TT, SS and FF."]
pub struct OscScreenReport {
    #[doc = "Normalized technology node identifier."]
    pub node: OscNode,
    #[doc = "Optional validated EM3D coil family label."]
    pub family: Option<OscFamily>,
    #[doc = "Optional validated magnetic reference plane label."]
    pub plane: Option<OscPlane>,
    #[doc = "Provenance of the supplied startup transconductance gm_start_s."]
    pub gm_source: String,
    #[doc = "Provenance of the corner electrical load parameters."]
    pub load_provenance: String,
    #[doc = "Canonical exact integer target frequency in hertz."]
    pub f_target_hz: u64,
    #[doc = "Evaluated resonant tank specification."]
    pub tank: TankInput,
    #[doc = "Per-corner results in deterministic TT, SS, FF order."]
    pub corners: Vec<CornerResult>,
    #[doc = "Minimum Barkhausen startup margin across all three corners."]
    pub min_startup_margin: f64,
    #[doc = "Corner with the lowest Barkhausen startup margin."]
    pub worst_startup_corner: CornerKind,
    #[doc = "Corner with the highest total energy per core per cycle."]
    pub worst_energy_corner: CornerKind,
    #[doc = "Maximum absolute fractional linear frequency pull across corners."]
    pub max_abs_freq_pull: f64,
    #[doc = "Fractional oscillation frequency spread (f_max - f_min) / f_target across corners."]
    pub corner_freq_spread: f64,
    #[doc = "True when all corners satisfy M_start >= 1.5."]
    pub startup_passed: bool,
    #[doc = "True when any corner has Q_loaded < 5.0."]
    pub low_q_collapse_risk: bool,
    #[doc = "True when any corner or cross-corner metric triggers collapse risk."]
    pub corner_collapse_risk: bool,
    #[doc = "Deterministic summary of all triggered collapse risk flags."]
    pub collapse_reasons: Vec<String>,
}

#[doc = "Evaluate analytical and harmonic-balance oscillator margins across TT, SS and FF."]
pub fn analyze(spec: &OscScreenSpec) -> Result<OscScreenReport> {
    if spec.gm_source.trim().is_empty() {
        return Err("gm_source label must not be empty".into());
    }
    spec.tank.validate()?;
    let mut ordered = BTreeMap::new();
    for &load in &spec.corners {
        load.validate()?;
        if ordered.insert(load.corner, load).is_some() {
            return Err(format!("duplicate corner {}", load.corner.as_str()));
        }
    }
    let tt = ordered
        .get(&CornerKind::Tt)
        .ok_or("missing required TT corner")?;
    if !ordered.contains_key(&CornerKind::Ss) || !ordered.contains_key(&CornerKind::Ff) {
        return Err("osc-screen requires TT, SS and FF corners".into());
    }
    let c_shunt = spec.tank.c_total_f - tt.c_core_f;
    if !c_shunt.is_finite() || c_shunt < 0.0 {
        return Err("TT core capacitance exceeds total tank capacitance".into());
    }
    let mut corners = Vec::with_capacity(3);
    for (_, load) in ordered {
        corners.push(evaluate_corner(&spec.tank, &load, c_shunt)?);
    }
    let (min_startup_margin, worst_startup_corner) = corners
        .iter()
        .min_by(|a, b| a.m_start.total_cmp(&b.m_start))
        .map(|c| (c.m_start, c.corner))
        .ok_or("missing evaluated corners")?;
    let max_startup_margin = corners.iter().map(|c| c.m_start).fold(0.0_f64, f64::max);
    let worst_energy_corner = corners
        .iter()
        .max_by(|a, b| a.e_total_fj.total_cmp(&b.e_total_fj))
        .map(|c| c.corner)
        .ok_or("missing evaluated corners")?;
    let f_min = corners
        .iter()
        .map(|c| c.f_osc_hz)
        .fold(f64::INFINITY, f64::min);
    let f_max = corners.iter().map(|c| c.f_osc_hz).fold(0.0_f64, f64::max);
    let max_abs_freq_pull = corners
        .iter()
        .map(|c| c.freq_pull.abs())
        .fold(0.0_f64, f64::max);
    let corner_freq_spread = (f_max - f_min) / spec.tank.f_target_hz as f64;
    let mut collapse_reasons: Vec<String> = corners
        .iter()
        .flat_map(|c| c.risk_reasons.iter().cloned())
        .collect();
    if max_startup_margin / min_startup_margin > MAX_CORNER_MARGIN_SPREAD {
        collapse_reasons.push(format!(
            "corner startup margin spread {:.2}x exceeds {:.1}x",
            max_startup_margin / min_startup_margin,
            MAX_CORNER_MARGIN_SPREAD
        ));
    }
    if corner_freq_spread > MAX_FREQ_PULL_RISK {
        collapse_reasons.push(format!(
            "corner frequency spread {:.2}% exceeds 5%",
            corner_freq_spread * 100.0
        ));
    }
    let startup_passed = corners.iter().all(|c| c.startup_ok);
    let low_q_collapse_risk = corners.iter().any(|c| c.low_q_collapse_risk);
    let corner_collapse_risk = !startup_passed || !collapse_reasons.is_empty();
    Ok(OscScreenReport {
        node: spec.node,
        family: spec.family,
        plane: spec.plane,
        gm_source: spec.gm_source.clone(),
        load_provenance: spec.load_provenance.clone(),
        f_target_hz: spec.tank.f_target_hz,
        tank: spec.tank,
        corners,
        min_startup_margin,
        worst_startup_corner,
        worst_energy_corner,
        max_abs_freq_pull,
        corner_freq_spread,
        startup_passed,
        low_q_collapse_risk,
        corner_collapse_risk,
        collapse_reasons,
    })
}

fn screen_params(spec: &OscScreenSpec, load: &CornerLoad) -> Value {
    let mut params = json!({
        "mode": "osc_screen",
        "pdk": spec.node.as_str(),
        "node": spec.node.as_str(),
        "f_target_hz": spec.tank.f_target_hz,
        "f_hz": spec.tank.f_target_hz,
        "f_clk_hz": spec.tank.f_target_hz,
        "corner": load.corner.as_str(),
        "temp_c": load.temp_c,
        "gm_start_s": load.gm_start_s,
        "q_eff": spec.tank.q_eff,
        "l_eff_nh": spec.l_eff_nh(),
        "c_total_pf": spec.c_total_pf(),
        "r_on_ohm": load.r_on_eff_ohm,
        "v_swing_v": load.v_swing_v,
        "phases": spec.tank.phases,
        "n_cores": spec.tank.n_cores,
    });
    if let Some(family) = spec.family {
        params["coil_family"] = json!(family.as_str());
        params["family"] = json!(family.as_str());
    }
    if let Some(plane) = spec.plane {
        params["plane"] = json!(plane.as_str());
    }
    params
}

#[doc = "Run recant-lab retry screening and fail-closed Barkhausen startup margin screening."]
pub fn screen(
    spec: &OscScreenSpec,
    workspace: &Path,
    lab_root: Option<&Path>,
) -> Result<OscScreenReport> {
    spec.tank.validate()?;
    for load in &spec.corners {
        load.validate()?;
    }
    let db = lab_root.map(|path| path.join("lab.db"));
    let lab = search::retry_screen(db.as_deref(), workspace)?;
    if let Some(lab) = &lab {
        if spec.family.is_none() || spec.plane.is_none() {
            return Err(
                "lab screening requires explicit coil family and reference plane labels".into(),
            );
        }
        let mut ordered = BTreeMap::new();
        for &load in &spec.corners {
            ordered.insert(load.corner, load);
        }
        for (_, load) in ordered {
            let params = screen_params(spec, &load);
            if lab
                .blocked(&params)
                .map_err(|e| format!("lab screening failed: {e:#}"))?
            {
                return Err(format!(
                    "lab screening blocked osc-screen {} {} Hz corner {}",
                    spec.node.as_str(),
                    spec.tank.f_target_hz,
                    load.corner.as_str()
                ));
            }
        }
    }
    let report = analyze(spec)?;
    if !report.startup_passed {
        return Err(format!(
            "barkhausen startup margin failed closed: corner {} M_start={:.4} < {:.1}",
            report.worst_startup_corner.as_str(),
            report.min_startup_margin,
            MIN_STARTUP_MARGIN
        ));
    }
    Ok(report)
}
