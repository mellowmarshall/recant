#![doc = "Fail-closed RC network validation, LC resonance/Q signoff, and GALS CDC boundary checks."]

use std::f64::consts::PI;

use crate::asta_ingest::validate_resonator_entry;
use crate::asta_types::{
    AstaCheckKind, AstaConfig, AstaViolation, ExtractedRcNetwork, GalsCdcLink, GalsCdcMetrics,
    NetRc, ResonantQMetrics,
};
use crate::r4lal::R4lalNetlist;

const MIN_SRF_RATIO: f64 = 3.5;

fn check_non_neg_finite(name: &str, v: f64) -> Result<(), String> {
    if !v.is_finite() || v < 0.0 {
        return Err(format!("invalid non-finite or negative {name}={v}"));
    }
    Ok(())
}

fn check_pos_finite(name: &str, v: f64) -> Result<(), String> {
    if !v.is_finite() || v <= 0.0 {
        return Err(format!("invalid non-finite or non-positive {name}={v}"));
    }
    Ok(())
}

pub(crate) fn validate_rc_network(
    net: &R4lalNetlist,
    rc: &ExtractedRcNetwork,
) -> Result<(), String> {
    if rc.array_copies == 0 {
        return Err("array_copies must be >= 1".into());
    }
    for (p, clk) in rc.clock_phases.iter().enumerate() {
        if clk.phase != p {
            return Err(format!("clock_phases[{p}].phase mismatch ({})", clk.phase));
        }
        check_pos_finite("clock.r_clk_ohm", clk.r_clk_ohm)?;
        check_pos_finite("clock.c_clk_f", clk.c_clk_f)?;
        check_non_neg_finite("clock.tau_elmore_s", clk.tau_elmore_s)?;
        check_non_neg_finite("clock.c_anti_f", clk.c_anti_f)?;
    }
    for (&wid, wrc) in &rc.net_rc {
        check_pos_finite(&format!("net_rc[{wid}].r_wire_ohm"), wrc.r_wire_ohm)?;
        check_pos_finite(&format!("net_rc[{wid}].c_wire_f"), wrc.c_wire_f)?;
        check_non_neg_finite(&format!("net_rc[{wid}].c_anti_f"), wrc.c_anti_f)?;
    }
    for &w in net.inputs.iter().chain(&net.scratch_inputs) {
        if !rc.net_rc.contains_key(&w) {
            return Err(format!(
                "missing extracted NetRc for stage-0 input wire {w}"
            ));
        }
    }
    for cell in &net.cells {
        for &w in &cell.outputs {
            if !rc.net_rc.contains_key(&w) {
                return Err(format!(
                    "missing extracted NetRc for cell {} output wire {w}",
                    cell.id
                ));
            }
        }
    }
    if let Some(mim) = rc.mim_trim {
        if mim.bits == 0 || mim.bits > 12 {
            return Err(format!("invalid MIM trim bits {}", mim.bits));
        }
        if !mim.step_cap_f.is_finite() || mim.step_cap_f <= 0.0 {
            return Err(format!("invalid MIM step_cap_f {}", mim.step_cap_f));
        }
        check_non_neg_finite("mim.base_cap_f", mim.base_cap_f)?;
    }
    for link in &rc.gals_links {
        if !link.src_freq_hz.is_finite()
            || link.src_freq_hz <= 0.0
            || !link.dst_freq_hz.is_finite()
            || link.dst_freq_hz <= 0.0
        {
            return Err(format!("GALS link {} has invalid frequencies", link.name));
        }
        check_non_neg_finite("gals.max_freq_drift_ppm", link.max_freq_drift_ppm)?;
        if link.max_freq_drift_ppm >= 1_000_000.0 {
            return Err(format!(
                "GALS link {} drift {:.1} ppm >= 1e6",
                link.name, link.max_freq_drift_ppm
            ));
        }
        check_non_neg_finite("gals.link_delay_s", link.link_delay_s)?;
    }
    if let Some(res) = &rc.resonator {
        for (k, v) in [
            ("res.f_hz", res.f_hz),
            ("res.l_h", res.l_h),
            ("res.r_ac_ohm", res.r_ac_ohm),
            ("res.q_eff", res.q_eff),
            ("res.f_srf_hz", res.f_srf_hz),
            ("res.q_thermal_derated", res.q_thermal_derated),
        ] {
            if !v.is_finite() || v <= 0.0 {
                return Err(format!("invalid resonator {k}={v}"));
            }
        }
        check_non_neg_finite("res.r_dc_ohm", res.r_dc_ohm)?;
        check_non_neg_finite("res.c_p_f", res.c_p_f)?;
        check_non_neg_finite("res.delta_t_k", res.delta_t_k)?;
        check_non_neg_finite("res.solver_err_pct", res.solver_err_pct)?;
    }
    Ok(())
}

pub(crate) fn require_wire_rc(rc: &ExtractedRcNetwork, wire_id: usize) -> Result<NetRc, String> {
    rc.net_rc
        .get(&wire_id)
        .copied()
        .ok_or_else(|| format!("missing extracted NetRc for wire {wire_id}"))
}

pub(crate) fn resolve_effective_q(
    rc: &ExtractedRcNetwork,
    cfg: &AstaConfig,
    violations: &mut Vec<AstaViolation>,
) -> f64 {
    match &rc.resonator {
        Some(res) => {
            if let Err(msg) = validate_resonator_entry(res) {
                violations.push(AstaViolation {
                    kind: AstaCheckKind::ResonantQBreakeven,
                    detail: msg,
                });
            }
            let min_srf = MIN_SRF_RATIO * cfg.freq_hz;
            if res.f_srf_hz < min_srf {
                violations.push(AstaViolation {
                    kind: AstaCheckKind::ResonantQBreakeven,
                    detail: format!(
                        "resonator {} f_srf_hz {:.3e} Hz < {:.1}x f_clk ({:.3e} Hz)",
                        res.id, res.f_srf_hz, MIN_SRF_RATIO, min_srf
                    ),
                });
            }
            if res.c_p_f > 0.0 {
                let f_srf_lc = 1.0 / (2.0 * PI * (res.l_h * res.c_p_f).sqrt());
                if !f_srf_lc.is_finite() || f_srf_lc < min_srf {
                    violations.push(AstaViolation {
                        kind: AstaCheckKind::ResonantQBreakeven,
                        detail: format!(
                            "resonator {} LC-derived SRF {:.3e} Hz < {:.1}x f_clk ({:.3e} Hz)",
                            res.id, f_srf_lc, MIN_SRF_RATIO, min_srf
                        ),
                    });
                }
            }
            let f_rel = ((res.f_hz - cfg.freq_hz) / cfg.freq_hz).abs();
            if f_rel > 0.05 {
                violations.push(AstaViolation {
                    kind: AstaCheckKind::ResonantQBreakeven,
                    detail: format!(
                        "resonator {} characterized at {:.3e} Hz != f_clk {:.3e} Hz",
                        res.id, res.f_hz, cfg.freq_hz
                    ),
                });
            }
            res.q_thermal_derated.min(res.q_eff)
        }
        None => cfg.tank_q,
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn evaluate_resonance_and_q(
    net: &R4lalNetlist,
    rc: &ExtractedRcNetwork,
    cfg: &AstaConfig,
    trimmed_cap_f: [f64; 4],
    effective_q: f64,
    tt_dyn_e_cycle: f64,
    worst_leak_e_cycle: f64,
    violations: &mut Vec<AstaViolation>,
) -> ResonantQMetrics {
    let loaded_resonance_hz = if let Some(res) = &rc.resonator {
        let mut f_res = [0.0_f64; 4];
        for (p, slot) in f_res.iter_mut().enumerate() {
            let c_tot_p = trimmed_cap_f[p] + res.c_p_f;
            let f = if c_tot_p > 0.0 {
                1.0 / (2.0 * PI * (res.l_h * c_tot_p).sqrt())
            } else {
                f64::INFINITY
            };
            *slot = f;
            let detune = ((f - cfg.freq_hz) / cfg.freq_hz).abs();
            if !detune.is_finite() || detune > cfg.max_resonance_detune_frac {
                violations.push(AstaViolation {
                    kind: AstaCheckKind::ResonantQBreakeven,
                    detail: format!(
                        "phase {p} loaded LC resonance {:.3e} Hz detuned {:.2}% from f_clk {:.3e} Hz (limit {:.2}%)",
                        f,
                        detune * 100.0,
                        cfg.freq_hz,
                        cfg.max_resonance_detune_frac * 100.0
                    ),
                });
            }
        }
        Some(f_res)
    } else {
        None
    };

    let copies = rc.array_copies as f64;
    let useful_ops = (net.metrics.useful_logic_ops as f64) * copies;
    let extra_res_cap_f = rc.resonator.as_ref().map_or(0.0, |r| 4.0 * r.c_p_f);
    let total_tank_cap_f: f64 = trimmed_cap_f.iter().sum::<f64>() + extra_res_cap_f;

    if useful_ops <= 0.0 {
        violations.push(AstaViolation {
            kind: AstaCheckKind::ResonantQBreakeven,
            detail: "netlist has 0 useful logical operations; cannot claim CMOS advantage".into(),
        });
        return ResonantQMetrics {
            total_tank_cap_f,
            logic_energy_j_per_op: f64::INFINITY,
            worst_corner_leakage_j_per_op: f64::INFINITY,
            tank_loss_j_per_op: f64::INFINITY,
            sustainer_overhead_j_per_op: f64::INFINITY,
            total_energy_j_per_op: f64::INFINITY,
            q_breakeven: f64::INFINITY,
            cmos_advantage_x: 0.0,
            loaded_resonance_hz,
        };
    }

    let dyn_per_op = (tt_dyn_e_cycle * copies) / useful_ops;
    let leak_per_op = (worst_leak_e_cycle * copies) / useful_ops;
    let logic_per_op = dyn_per_op + leak_per_op;
    let reactive_per_op = (PI / 2.0) * total_tank_cap_f * cfg.vdd_v * cfg.vdd_v / useful_ops;
    let passive_tank_loss = reactive_per_op / effective_q;
    let sustainer_loss = passive_tank_loss * cfg.sustainer_overhead_frac;
    let total_per_op = logic_per_op + passive_tank_loss + sustainer_loss;
    let q_min = if logic_per_op >= cfg.cmos_ref_energy_j_per_op {
        f64::INFINITY
    } else {
        reactive_per_op * (1.0 + cfg.sustainer_overhead_frac)
            / (cfg.cmos_ref_energy_j_per_op - logic_per_op)
    };
    let adv = cfg.cmos_ref_energy_j_per_op / total_per_op.max(1e-30);
    let q_required = q_min * (1.0 + cfg.min_q_breakeven_margin);
    if !q_min.is_finite() || effective_q < q_required {
        violations.push(AstaViolation {
            kind: AstaCheckKind::ResonantQBreakeven,
            detail: format!(
                "effective tank Q {:.1} below required {:.1} (Q_breakeven {:.1})",
                effective_q, q_required, q_min
            ),
        });
    }
    ResonantQMetrics {
        total_tank_cap_f,
        logic_energy_j_per_op: logic_per_op,
        worst_corner_leakage_j_per_op: leak_per_op,
        tank_loss_j_per_op: passive_tank_loss,
        sustainer_overhead_j_per_op: sustainer_loss,
        total_energy_j_per_op: total_per_op,
        q_breakeven: q_min,
        cmos_advantage_x: adv,
        loaded_resonance_hz,
    }
}

pub(crate) fn evaluate_gals_links(
    links: &[GalsCdcLink],
    worst_tau_ss: f64,
    violations: &mut Vec<AstaViolation>,
) -> Vec<GalsCdcMetrics> {
    let mut out = Vec::with_capacity(links.len());
    for link in links {
        let drift = link.max_freq_drift_ppm * 1e-6;
        let f_src_max = link.src_freq_hz * (1.0 + drift);
        let f_dst_min = (link.dst_freq_hz * (1.0 - drift)).max(1e-9);
        let f_dst_max = link.dst_freq_hz * (1.0 + drift);
        let dst_period_min = 1.0 / f_dst_max;
        let sync_slack_s = dst_period_min - link.link_delay_s - worst_tau_ss;
        let mismatch_frac = (1.0 - f_dst_min / f_src_max).max(0.0);
        let rate_mismatch_words = (link.burst_words as f64 * mismatch_frac).ceil() as usize;
        let sync_inflight_words =
            (link.sync_stages as f64 * (f_src_max / f_dst_min)).ceil() as usize;
        let required_fifo_depth = rate_mismatch_words
            .saturating_add(sync_inflight_words)
            .saturating_add(2);
        let passed =
            link.sync_stages >= 2 && sync_slack_s > 0.0 && link.fifo_depth >= required_fifo_depth;
        if !passed {
            violations.push(AstaViolation {
                kind: AstaCheckKind::GalsCdc,
                detail: format!(
                    "GALS link {} failed CDC (f_src={:.3e}, f_dst={:.3e}, sync={}, slack={:.3e}s, fifo={} < req={})",
                    link.name,
                    link.src_freq_hz,
                    link.dst_freq_hz,
                    link.sync_stages,
                    sync_slack_s,
                    link.fifo_depth,
                    required_fifo_depth
                ),
            });
        }
        out.push(GalsCdcMetrics {
            name: link.name.clone(),
            sync_slack_s,
            required_fifo_depth,
            configured_fifo_depth: link.fifo_depth,
            passed,
        });
    }
    out
}
