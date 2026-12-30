mod cli;
mod physics;
#[cfg(test)]
mod tests;

use crate::{Result, search};
pub(crate) use cli::cli;
pub use physics::{calibrated_spec, calibrated_spec_from_grid, calibrated_spec_from_perf};
use physics::{evaluate_corner, non_negative, positive};
use recant_em3d::Performance;
use serde_json::{Value, json};
use std::{collections::BTreeMap, f64::consts::TAU, path::Path};

#[doc = "Minimum Barkhausen startup loop-gain margin required to pass fail-closed screening."]
pub const MIN_STARTUP_MARGIN: f64 = 1.5;
#[doc = "Startup loop-gain threshold below which marginal collapse risk is flagged."]
pub const MARGINAL_STARTUP_WARNING: f64 = 2.0;
#[doc = "Loaded tank quality threshold below which low-Q collapse risk is flagged."]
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
    #[doc = "Target oscillation frequency f_target in hertz."]
    pub f_target_hz: f64,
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
            f_target_hz: perf.f_hz,
            phases,
            n_cores,
        };
        tank.validate()?;
        Ok(tank)
    }

    fn validate(&self) -> Result<()> {
        if ![self.l_eff_h, self.c_total_f, self.q_eff, self.f_target_hz]
            .into_iter()
            .all(positive)
        {
            return Err("tank L_eff, C_total, Q_eff and f_target must be positive finite".into());
        }
        if !(1..=16).contains(&self.phases) {
            return Err("tank phase count must lie in 1..=16".into());
        }
        if self.n_cores == 0 {
            return Err("tank core count must be at least 1".into());
        }
        let hz_int = self.f_target_hz.round();
        if !hz_int.is_finite() || hz_int < 1.0 || hz_int > u64::MAX as f64 {
            return Err("target frequency cannot be represented as positive integer Hz".into());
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
    #[doc = "Small-signal startup negative transconductance g_m_start in siemens."]
    pub g_m_start_s: f64,
    #[doc = "Static corner supply leakage current I_leak_corner in amperes."]
    pub i_leak_a: f64,
}

impl CornerLoad {
    fn validate(&self) -> Result<()> {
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
            || !positive(self.g_m_start_s)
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
    #[doc = "Technology node identifier (for example gf180, gf22fdx or custom)."]
    pub node: String,
    #[doc = "Optional EM3D coil family label."]
    pub family: Option<String>,
    #[doc = "Optional magnetic reference plane label."]
    pub plane: Option<String>,
    #[doc = "Resonant tank specification."]
    pub tank: TankInput,
    #[doc = "Corner load definitions covering TT, SS and FF."]
    pub corners: [CornerLoad; 3],
}

#[derive(Clone, Debug, PartialEq)]
#[doc = "Analytical and harmonic-balance screening metrics for one process corner."]
pub struct CornerResult {
    #[doc = "Process corner identifier."]
    pub corner: CornerKind,
    #[doc = "Corner temperature in degrees Celsius."]
    pub temp_c: i32,
    #[doc = "Self-consistent harmonic-balance oscillation frequency in hertz."]
    pub f_osc_hz: f64,
    #[doc = "Fractional frequency pull (f_osc - f_target) / f_target."]
    pub freq_pull: f64,
    #[doc = "Frequency pull in parts per million."]
    pub freq_pull_ppm: f64,
    #[doc = "Effective parallel tank capacitance at f_osc in farads."]
    pub c_eff_f: f64,
    #[doc = "Unloaded tank parallel resistance at f_osc in ohms."]
    pub r_p_tank_ohm: f64,
    #[doc = "Loaded effective tank parallel resistance R_p_eff in ohms."]
    pub r_p_eff_ohm: f64,
    #[doc = "Exact loaded tank quality factor Q_loaded."]
    pub q_loaded: f64,
    #[doc = "Critical startup transconductance g_m_crit = 1 / R_p_eff in siemens."]
    pub g_m_crit_s: f64,
    #[doc = "Barkhausen startup loop-gain margin M_start = g_m_start * R_p_eff."]
    pub m_start: f64,
    #[doc = "Whether M_start meets the fail-closed 1.5 minimum."]
    pub startup_ok: bool,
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
    #[doc = "Technology node identifier."]
    pub node: String,
    #[doc = "Optional EM3D coil family label."]
    pub family: Option<String>,
    #[doc = "Optional magnetic reference plane label."]
    pub plane: Option<String>,
    #[doc = "Exact integer target frequency in hertz used for retry screening."]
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
    #[doc = "Maximum absolute fractional frequency pull across corners."]
    pub max_abs_freq_pull: f64,
    #[doc = "Fractional oscillation frequency spread (f_max - f_min) / f_target across corners."]
    pub corner_freq_spread: f64,
    #[doc = "True when all corners satisfy M_start >= 1.5."]
    pub startup_passed: bool,
    #[doc = "True when any corner or cross-corner metric triggers collapse risk."]
    pub corner_collapse_risk: bool,
    #[doc = "Deterministic summary of all triggered collapse risk flags."]
    pub collapse_reasons: Vec<String>,
}

#[doc = "Evaluate analytical and harmonic-balance oscillator margins across TT, SS and FF."]
pub fn analyze(spec: &OscScreenSpec) -> Result<OscScreenReport> {
    if spec.node.trim().is_empty() {
        return Err("oscillator node label must not be empty".into());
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
    let corner_freq_spread = (f_max - f_min) / spec.tank.f_target_hz;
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
    let corner_collapse_risk = !startup_passed || !collapse_reasons.is_empty();
    Ok(OscScreenReport {
        node: spec.node.clone(),
        family: spec.family.clone(),
        plane: spec.plane.clone(),
        f_target_hz: spec.tank.f_target_hz.round() as u64,
        tank: spec.tank,
        corners,
        min_startup_margin,
        worst_startup_corner,
        worst_energy_corner,
        max_abs_freq_pull,
        corner_freq_spread,
        startup_passed,
        corner_collapse_risk,
        collapse_reasons,
    })
}

fn screen_params(spec: &OscScreenSpec, f_hz_int: u64, load: &CornerLoad) -> Value {
    let mut params = json!({
        "mode": "osc_screen",
        "pdk": spec.node,
        "node": spec.node,
        "f_hz": f_hz_int,
        "f_clk_hz": f_hz_int,
        "corner": load.corner.as_str(),
        "temp_c": load.temp_c,
        "v_swing_v": load.v_swing_v,
        "phases": spec.tank.phases,
        "n_cores": spec.tank.n_cores,
    });
    if let Some(family) = &spec.family {
        params["family"] = json!(family);
    }
    if let Some(plane) = &spec.plane {
        params["plane"] = json!(plane);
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
    let f_hz_int = spec.tank.f_target_hz.round() as u64;
    let db = lab_root.map(|path| path.join("lab.db"));
    let lab = search::retry_screen(db.as_deref(), workspace)?;
    if let Some(lab) = &lab {
        let mut ordered = BTreeMap::new();
        for &load in &spec.corners {
            ordered.insert(load.corner, load);
        }
        for (_, load) in ordered {
            let params = screen_params(spec, f_hz_int, &load);
            if lab
                .blocked(&params)
                .map_err(|e| format!("lab screening failed: {e:#}"))?
            {
                return Err(format!(
                    "lab screening blocked osc-screen {} {} Hz corner {}",
                    spec.node,
                    f_hz_int,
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
