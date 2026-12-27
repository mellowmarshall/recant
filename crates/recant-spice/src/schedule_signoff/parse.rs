//! Live `ngspice 45.2` `.meas` telemetry parser and fail-closed energy,
//! ripple, skew, and hybrid-bond loss accumulator.

use std::collections::BTreeMap;

use crate::ngspice;

use super::deck::EmittedDeck;
use super::model::{ResonantTankSpec, ScheduleCandidate, SignoffBenchmark};
use super::{SPICE_PROVENANCE, SignoffError};

/// Maximum fraction of steady-window input energy that may remain as stored-energy drift.
pub const MAX_STORED_ENERGY_DRIFT_RATIO: f64 = 0.01;

/// Live `[S] SPICE-SIMULATED (ngspice 45.2)` transient electrical measurements.
#[derive(Debug, Clone, PartialEq)]
pub struct SpiceMetrics {
    /// Explicit simulation provenance (`"[S] SPICE-SIMULATED (ngspice 45.2)"`).
    pub provenance: &'static str,
    /// Steady-window resonant tank energy recovery efficiency in `[0.0, 1.0)`.
    pub eta_recovery: f64,
    /// Cycle-averaged DC supply current `-avg(I(Vsup))`, microamperes.
    pub i_sup_avg_ua: f64,
    /// Peak forward DC supply current `max(-I(Vsup))`, microamperes.
    pub i_sup_peak_ua: f64,
    /// RMS DC supply current, microamperes.
    pub i_sup_rms_ua: f64,
    /// Supply current peak-to-average ripple ratio (`I_peak / I_avg`).
    pub i_ripple_papr: f64,
    /// Worst-case H-tree leaf 50%-crossing clock skew across all phases, picoseconds.
    pub skew_ps: f64,
    /// Net dissipation per clock cycle over the steady window, femtojoules.
    pub e_diss_fj: f64,
    /// Tank reference energy `sum(C_tot * V_dd^2)` per cycle, femtojoules.
    /// `C_tot` includes ballast, so recovery describes the full resonant tank.
    pub e_cmos_ref_fj: f64,
    /// Total tank stored energy at start of steady window, femtojoules.
    pub stored_energy_start_fj: f64,
    /// Total tank stored energy at end of steady window, femtojoules.
    pub stored_energy_end_fj: f64,
    /// Relative stored-energy drift `|E_end - E_start| / |E_in|` over the steady window.
    pub stored_energy_drift_ratio: f64,
    /// Per-cycle input supply energy over each cycle in the steady window, femtojoules.
    pub cycle_supply_energy_fj: Vec<f64>,
    /// Minimum peak-to-peak leaf rail swing observed across all phases, volts.
    pub min_rail_swing_v: f64,
    /// Maximum peak-to-peak leaf rail swing observed across all phases, volts.
    pub max_rail_swing_v: f64,
    /// Per-cycle vertical hybrid-bond bridge dissipation when coupled, femtojoules.
    pub hybrid_bridge_loss_fj: Option<f64>,
}

struct IslandParseCtx<'a> {
    candidate_name: &'a str,
    prefix: &'a str,
    tank: &'a ResonantTankSpec,
    c_wire_f: f64,
    loads: &'a [f64],
    sim_cycles: usize,
}

struct SpiceAccumulator {
    e_start: f64,
    e_end: f64,
    e_cmos: f64,
    deltas_ps: Vec<f64>,
    min_swing: f64,
    max_swing: f64,
}

impl SpiceAccumulator {
    fn new() -> Self {
        Self {
            e_start: 0.0,
            e_end: 0.0,
            e_cmos: 0.0,
            deltas_ps: Vec::new(),
            min_swing: f64::INFINITY,
            max_swing: 0.0,
        }
    }

    fn accumulate(
        &mut self,
        vals: &BTreeMap<String, f64>,
        ctx: &IslandParseCtx<'_>,
    ) -> Result<(), SignoffError> {
        let n = ctx.loads.len();
        let period = 1.0 / ctx.tank.freq_hz;
        let cross_cycle = ctx.sim_cycles - 2;
        let vdd2 = ctx.tank.vdd_v * ctx.tank.vdd_v;
        let pfx = ctx.prefix;
        let cname = ctx.candidate_name;
        for (p, &cp) in ctx.loads.iter().enumerate() {
            let c_tot = ctx.tank.c_ballast_f + ctx.c_wire_f + cp;
            let il1 = require_meas(vals, cname, &format!("il1_{pfx}{p}"))?;
            let il2 = require_meas(vals, cname, &format!("il2_{pfx}{p}"))?;
            let vt1 = require_meas(vals, cname, &format!("vt1_{pfx}{p}"))?;
            let vt2 = require_meas(vals, cname, &format!("vt2_{pfx}{p}"))?;
            let tc = require_meas(vals, cname, &format!("tc_{pfx}{p}"))?;
            let vpk = require_meas(vals, cname, &format!("vpk_{pfx}{p}"))?;
            let vmn = require_meas(vals, cname, &format!("vmn_{pfx}{p}"))?;

            self.e_start += 0.5 * ctx.tank.l_tank_h * il1 * il1 + 0.5 * c_tot * vt1 * vt1;
            self.e_end += 0.5 * ctx.tank.l_tank_h * il2 * il2 + 0.5 * c_tot * vt2 * vt2;
            self.e_cmos += c_tot * vdd2;

            let swing = vpk - vmn;
            if !swing.is_finite() || swing <= 0.1 * ctx.tank.vdd_v {
                return Err(SignoffError::NonFiniteMeasurement {
                    candidate: cname.to_string(),
                    metric: format!("rail_swing_{pfx}{p}"),
                });
            }
            self.min_swing = self.min_swing.min(swing);
            self.max_swing = self.max_swing.max(swing);

            let t_nom = (cross_cycle as f64 + p as f64 / n as f64) * period;
            self.deltas_ps.push((tc - t_nom) * 1e12);
        }
        Ok(())
    }
}

fn require_meas(
    vals: &BTreeMap<String, f64>,
    candidate: &str,
    key: &str,
) -> Result<f64, SignoffError> {
    let Some(&v) = vals.get(key) else {
        return Err(SignoffError::MissingMeasurement {
            candidate: candidate.to_string(),
            metric: key.to_string(),
        });
    };
    if !v.is_finite() {
        return Err(SignoffError::NonFiniteMeasurement {
            candidate: candidate.to_string(),
            metric: key.to_string(),
        });
    }
    Ok(v)
}

/// Parse `ngspice` batch output into verified [`SpiceMetrics`], failing closed on
/// missing, non-finite, or physically invalid telemetry.
pub fn parse_spice_measurements(
    bench: &SignoffBenchmark,
    candidate: &ScheduleCandidate,
    emitted: &EmittedDeck,
    raw_output: &str,
) -> Result<SpiceMetrics, SignoffError> {
    bench.validate()?;
    bench.validate_candidate(candidate)?;
    let vals = ngspice::values(raw_output);
    let cname = &candidate.name;

    let e_sup = require_meas(&vals, cname, "e_sup")?;
    let e_mid = require_meas(&vals, cname, "e_mid")?;
    let i_avg = require_meas(&vals, cname, "i_sup_avg")?;
    let i_peak = require_meas(&vals, cname, "i_sup_peak")?;
    let i_rms = require_meas(&vals, cname, "i_sup_rms")?;
    if i_avg <= 0.0
        || i_peak <= 0.0
        || i_rms <= 0.0
        || i_peak < 0.999 * i_avg
        || i_rms < 0.999 * i_avg
    {
        return Err(SignoffError::NonFiniteMeasurement {
            candidate: cname.clone(),
            metric: "i_sup_avg/peak/rms".into(),
        });
    }

    let mut cycle_supply_energy_fj = Vec::with_capacity(emitted.window_cycles);
    for c in 0..emitted.window_cycles {
        let metric = format!("e_cyc_{c}");
        let e_c = require_meas(&vals, cname, &metric)?;
        if e_c <= 0.0 {
            return Err(SignoffError::NonFiniteMeasurement {
                candidate: cname.clone(),
                metric,
            });
        }
        cycle_supply_energy_fj.push(e_c * 1e15);
    }

    let mut acc = SpiceAccumulator::new();
    acc.accumulate(
        &vals,
        &IslandParseCtx {
            candidate_name: cname,
            prefix: "a",
            tank: &bench.tank,
            c_wire_f: bench.htree.c_wire_f,
            loads: &candidate.c_phase_f,
            sim_cycles: bench.sim_cycles,
        },
    )?;

    let mut hybrid_bridge_loss_fj = None;
    if let Some(hb) = &bench.hybrid_bridge {
        acc.accumulate(
            &vals,
            &IslandParseCtx {
                candidate_name: cname,
                prefix: "b",
                tank: &hb.secondary_tank,
                c_wire_f: hb.secondary_htree.c_wire_f,
                loads: &candidate.secondary_c_phase_f,
                sim_cycles: bench.sim_cycles,
            },
        )?;
        let mut hb_sum_j = 0.0_f64;
        for k in 0..emitted.hybrid_bridge_links {
            let metric = format!("e_hb_{k}");
            let e_hb = require_meas(&vals, cname, &metric)?;
            if e_hb < 0.0 {
                return Err(SignoffError::NonFiniteMeasurement {
                    candidate: cname.clone(),
                    metric,
                });
            }
            hb_sum_j += e_hb;
        }
        acc.e_cmos += emitted.hybrid_bridge_links as f64
            * hb.c_bridge_f
            * bench.tank.vdd_v
            * bench.tank.vdd_v;
        hybrid_bridge_loss_fj = Some((hb_sum_j / emitted.window_cycles as f64) * 1e15);
    }

    let e_in = e_sup + e_mid;
    let delta_stored = acc.e_end - acc.e_start;
    let e_diss_cyc = (e_in - delta_stored) / emitted.window_cycles as f64;
    if !e_diss_cyc.is_finite() || e_diss_cyc <= 0.0 || !e_in.is_finite() || e_in <= 0.0 {
        return Err(SignoffError::NonFiniteMeasurement {
            candidate: cname.clone(),
            metric: "e_diss_cyc".into(),
        });
    }

    let drift_ratio = delta_stored.abs() / e_in.abs();
    if !drift_ratio.is_finite() || drift_ratio > MAX_STORED_ENERGY_DRIFT_RATIO {
        return Err(SignoffError::NonFiniteMeasurement {
            candidate: cname.clone(),
            metric: "stored_energy_drift_ratio".into(),
        });
    }
    let eta_recovery = 1.0 - e_diss_cyc / acc.e_cmos;
    if !eta_recovery.is_finite() || !(0.0..1.0).contains(&eta_recovery) {
        return Err(SignoffError::NonFiniteMeasurement {
            candidate: cname.clone(),
            metric: "eta_recovery".into(),
        });
    }

    let min_delta = acc.deltas_ps.iter().copied().fold(f64::INFINITY, f64::min);
    let max_delta = acc
        .deltas_ps
        .iter()
        .copied()
        .fold(f64::NEG_INFINITY, f64::max);
    let skew_ps = (max_delta - min_delta).max(0.0);
    let papr = i_peak / i_avg;

    if !papr.is_finite() || !skew_ps.is_finite() {
        return Err(SignoffError::NonFiniteMeasurement {
            candidate: cname.clone(),
            metric: "aggregate_metrics".into(),
        });
    }

    Ok(SpiceMetrics {
        provenance: SPICE_PROVENANCE,
        eta_recovery,
        i_sup_avg_ua: i_avg * 1e6,
        i_sup_peak_ua: i_peak * 1e6,
        i_sup_rms_ua: i_rms * 1e6,
        i_ripple_papr: papr,
        skew_ps,
        e_diss_fj: e_diss_cyc * 1e15,
        e_cmos_ref_fj: acc.e_cmos * 1e15,
        stored_energy_start_fj: acc.e_start * 1e15,
        stored_energy_end_fj: acc.e_end * 1e15,
        stored_energy_drift_ratio: drift_ratio,
        cycle_supply_energy_fj,
        min_rail_swing_v: acc.min_swing,
        max_rail_swing_v: acc.max_swing,
        hybrid_bridge_loss_fj,
    })
}
