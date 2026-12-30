#![doc = "Fail-closed Adiabatic Static Timing, Capacitance-Balance & Phase-Lock Signoff (A-STA) evaluator."]

use crate::asta_char::{AdiabaticCharLib, ProcessCorner};
use crate::asta_types::{
    AstaCheckKind, AstaConfig, AstaReport, AstaViolation, CornerTimingMetrics, ExtractedRcNetwork,
    PhaseBalanceMetrics,
};
use crate::asta_validate::{
    evaluate_gals_links, evaluate_resonance_and_q, require_wire_rc, resolve_effective_q,
    validate_rc_network,
};
use crate::r4lal::R4lalNetlist;
use crate::r4lal_verify::verify_zero_garbage;

fn delta_c_over_c(caps: [f64; 4]) -> f64 {
    let mean = caps.iter().sum::<f64>() / 4.0;
    if mean <= 0.0 || !mean.is_finite() {
        return f64::INFINITY;
    }
    let min_c = caps.iter().copied().fold(f64::INFINITY, f64::min);
    let max_c = caps.iter().copied().fold(0.0_f64, f64::max);
    (max_c - min_c) / mean
}

fn eval_phase_caps(
    net: &R4lalNetlist,
    lib: &AdiabaticCharLib,
    rc: &ExtractedRcNetwork,
    cfg: &AstaConfig,
    pattern_idx: usize,
) -> Result<[f64; 4], String> {
    let period_s = 1.0 / cfg.freq_hz;
    let copies = rc.array_copies as f64;
    let mut caps = std::array::from_fn(|p| rc.clock_phases[p].c_clk_f);
    for &w in net.inputs.iter().chain(&net.scratch_inputs) {
        let wrc = require_wire_rc(rc, w)?;
        caps[0] += copies * wrc.c_wire_f;
    }
    for cell in &net.cells {
        let p = cell.phase.index();
        let bit = match pattern_idx {
            0 => false,
            1 => true,
            2 => (cell.bit_lane + cell.stage) % 2 == 0,
            _ => (cell.bit_lane + cell.stage) % 2 == 1,
        };
        let tbl = lib.table(cell.kind, ProcessCorner::Tt)?;
        let ev = tbl.evaluate(
            cfg.vdd_v,
            cfg.temp_tt_c,
            cfg.t_ramp_s,
            period_s,
            0.0,
            0.0,
            bit,
        )?;
        let mut wire_sum = 0.0_f64;
        for &out_w in &cell.outputs {
            wire_sum += require_wire_rc(rc, out_w)?.c_wire_f;
        }
        caps[p] += copies * (ev.c_eff_f + wire_sum);
    }
    Ok(caps)
}

#[doc = "Run fail-closed A-STA signoff across capacitive balance, `TT/SS/FF` timing, crosstalk, LC resonance, Q break-even, and GALS CDC."]
pub fn run_asta(
    net: &R4lalNetlist,
    lib: &AdiabaticCharLib,
    rc: &ExtractedRcNetwork,
    cfg: &AstaConfig,
) -> Result<AstaReport, String> {
    cfg.validate(lib.node)?;
    lib.validate()?;
    if cfg.waveform != lib.waveform {
        return Err(format!(
            "A-STA waveform mismatch: config uses {} while char library uses {}",
            cfg.waveform.as_str(),
            lib.waveform.as_str()
        ));
    }
    net.verify_invariants().map_err(|e| e.to_string())?;
    if !net.zero_garbage || net.dirty_scratch_bits != 0 {
        return Err(format!(
            "A-STA requires zero-garbage reversible netlist (zero_garbage={}, dirty_scratch_bits={})",
            net.zero_garbage, net.dirty_scratch_bits
        ));
    }
    if !net.scratch_outputs.is_empty() {
        let (clean, dirty) = verify_zero_garbage(net).map_err(|e| e.to_string())?;
        if !clean || dirty != 0 {
            return Err(format!(
                "A-STA rejected dirty scratch ancillas ({dirty} uncomputed scratch bits)"
            ));
        }
    }
    validate_rc_network(net, rc)?;
    let period_s = 1.0 / cfg.freq_hz;
    let mut violations = Vec::new();
    let effective_q = resolve_effective_q(rc, cfg, &mut violations);

    let mut pattern_caps = [[0.0_f64; 4]; 4];
    for (pat, slot) in pattern_caps.iter_mut().enumerate() {
        *slot = eval_phase_caps(net, lib, rc, cfg, pat)?;
    }
    let mut nominal_cap_f = [0.0_f64; 4];
    let mut phase_min_pat = [f64::INFINITY; 4];
    let mut phase_max_pat = [0.0_f64; 4];
    for p in 0..4 {
        nominal_cap_f[p] = (0..4).map(|pat| pattern_caps[pat][p]).sum::<f64>() / 4.0;
        for row in &pattern_caps {
            phase_min_pat[p] = phase_min_pat[p].min(row[p]);
            phase_max_pat[p] = phase_max_pat[p].max(row[p]);
        }
    }
    let raw_delta_c_over_c = pattern_caps
        .iter()
        .map(|&c| delta_c_over_c(c))
        .fold(0.0_f64, f64::max);
    let mean_nom = nominal_cap_f.iter().sum::<f64>() / 4.0;
    let data_modulation_frac = if mean_nom > 0.0 {
        (0..4)
            .map(|p| (phase_max_pat[p] - phase_min_pat[p]) / mean_nom)
            .fold(0.0_f64, f64::max)
    } else {
        f64::INFINITY
    };

    let mut trim_codes = [0u32; 4];
    let mut trimmed_cap_f = nominal_cap_f;
    let mut post_trim_delta_c_over_c = raw_delta_c_over_c;
    if let Some(mim) = rc.mim_trim {
        let target_c = nominal_cap_f.iter().copied().fold(0.0_f64, f64::max) + mim.base_cap_f;
        let max_code = mim.max_code();
        for p in 0..4 {
            let need = (target_c - (nominal_cap_f[p] + mim.base_cap_f)).max(0.0);
            let code = (need / mim.step_cap_f).round().clamp(0.0, max_code as f64) as u32;
            trim_codes[p] = code;
            trimmed_cap_f[p] = nominal_cap_f[p] + mim.cap_at_code(code);
        }
        post_trim_delta_c_over_c = pattern_caps
            .iter()
            .map(|&row| {
                let mut adj = row;
                for p in 0..4 {
                    adj[p] += mim.cap_at_code(trim_codes[p]);
                }
                delta_c_over_c(adj)
            })
            .fold(0.0_f64, f64::max);
    }

    let q_coupled_lock_margin_frac = cfg.tank_lock_margin_frac.min(2.0 / effective_q.max(1.0));
    if post_trim_delta_c_over_c > q_coupled_lock_margin_frac {
        violations.push(AstaViolation {
            kind: AstaCheckKind::CapacitiveBalance,
            detail: format!(
                "post-trim DeltaC/C {:.4}% exceeds Q-coupled lock limit {:.4}%",
                post_trim_delta_c_over_c * 100.0,
                q_coupled_lock_margin_frac * 100.0
            ),
        });
    }

    let mut tau_clk_min = f64::INFINITY;
    let mut tau_clk_max = 0.0_f64;
    let mut worst_crosstalk_ratio = 0.0_f64;
    for p in 0..4 {
        let clk = rc.clock_phases[p];
        let eff_tau = clk.tau_elmore_s + 0.5 * clk.r_clk_ohm * trimmed_cap_f[p];
        tau_clk_min = tau_clk_min.min(eff_tau);
        tau_clk_max = tau_clk_max.max(eff_tau);
        let c_tot = clk.c_clk_f + clk.c_anti_f;
        if c_tot > 0.0 {
            worst_crosstalk_ratio = worst_crosstalk_ratio.max(clk.c_anti_f / c_tot);
        }
    }
    for net_rc in rc.net_rc.values() {
        let c_tot = net_rc.c_wire_f + net_rc.c_anti_f;
        if c_tot > 0.0 {
            worst_crosstalk_ratio = worst_crosstalk_ratio.max(net_rc.c_anti_f / c_tot);
        }
    }
    let phase_skew_s = (tau_clk_max - tau_clk_min).max(0.0);
    let skew_limit_s = cfg.max_phase_skew_frac * cfg.t_ramp_s;
    if phase_skew_s > skew_limit_s {
        violations.push(AstaViolation {
            kind: AstaCheckKind::PhaseSkew,
            detail: format!(
                "phase skew {:.3e} s exceeds limit {:.3e} s",
                phase_skew_s, skew_limit_s
            ),
        });
    }
    if worst_crosstalk_ratio > cfg.max_crosstalk_ratio {
        violations.push(AstaViolation {
            kind: AstaCheckKind::Crosstalk,
            detail: format!(
                "anti-phase crosstalk C_anti/C_total {:.4} exceeds limit {:.4}",
                worst_crosstalk_ratio, cfg.max_crosstalk_ratio
            ),
        });
    }

    let mut fanout_by_wire = vec![0usize; net.wires.len()];
    let mut consumer_kind = vec![None; net.wires.len()];
    for cell in &net.cells {
        for &w in &cell.inputs {
            if w < fanout_by_wire.len() {
                fanout_by_wire[w] += 1;
                consumer_kind[w] = Some(cell.kind);
            }
        }
    }

    let corner_temps = [
        (ProcessCorner::Tt, cfg.temp_tt_c),
        (ProcessCorner::Ss, cfg.temp_ss_c),
        (ProcessCorner::Ff, cfg.temp_ff_c),
    ];
    let mut corners = Vec::with_capacity(3);
    let mut tt_dyn_e_cycle = 0.0_f64;
    let mut worst_leak_e_cycle = 0.0_f64;
    let mut worst_tau_ss = 0.0_f64;

    for (corner, temp_c) in corner_temps {
        let mut worst_tau = 0.0_f64;
        let mut worst_hold = f64::INFINITY;
        let mut worst_rec = f64::INFINITY;
        let mut crit_wire_id = 0usize;
        let mut dyn_e = 0.0_f64;
        let mut leak_e = 0.0_f64;

        for &in_w in net.inputs.iter().chain(&net.scratch_inputs) {
            let wrc = require_wire_rc(rc, in_w)?;
            let (rx_cap, t_su, t_hd) = match consumer_kind.get(in_w).copied().flatten() {
                Some(kind) => {
                    let tbl = lib.table(kind, corner)?;
                    let ev =
                        tbl.evaluate(cfg.vdd_v, temp_c, cfg.t_ramp_s, period_s, 0.0, 0.0, false)?;
                    (
                        ev.c_eff_f / kind.input_arity() as f64,
                        ev.t_setup_s,
                        ev.t_hold_s,
                    )
                }
                None => (0.0, 0.0, 0.0),
            };
            let tau_in = (rc.clock_phases[0].r_clk_ohm + wrc.r_wire_ohm) * (wrc.c_wire_f + rx_cap);
            if tau_in >= worst_tau {
                worst_tau = tau_in;
                crit_wire_id = in_w;
            }
            worst_rec = worst_rec.min(cfg.t_recover_s - 3.0 * tau_in - phase_skew_s);
            worst_hold = worst_hold.min(cfg.t_hold_s - phase_skew_s - t_su - t_hd);
        }

        for cell in &net.cells {
            let tbl = lib.table(cell.kind, corner)?;
            let base0 = tbl.evaluate(cfg.vdd_v, temp_c, cfg.t_ramp_s, period_s, 0.0, 0.0, false)?;
            let base1 = tbl.evaluate(cfg.vdd_v, temp_c, cfg.t_ramp_s, period_s, 0.0, 0.0, true)?;
            dyn_e += 0.5 * (base0.e_intrinsic_j + base1.e_intrinsic_j);
            leak_e += 0.5 * (base0.e_leak_j + base1.e_leak_j);

            for &out_w in &cell.outputs {
                let wire_rc = require_wire_rc(rc, out_w)?;
                let fo = fanout_by_wire.get(out_w).copied().unwrap_or(1).max(1);
                let c_load =
                    wire_rc.c_wire_f + (fo.saturating_sub(1)) as f64 * 0.5 * wire_rc.c_wire_f;
                let ev0 = tbl.evaluate(
                    cfg.vdd_v,
                    temp_c,
                    cfg.t_ramp_s,
                    period_s,
                    c_load,
                    wire_rc.r_wire_ohm,
                    false,
                )?;
                let ev1 = tbl.evaluate(
                    cfg.vdd_v,
                    temp_c,
                    cfg.t_ramp_s,
                    period_s,
                    c_load,
                    wire_rc.r_wire_ohm,
                    true,
                )?;
                let tau = ev0.tau_node_s.max(ev1.tau_node_s);
                if tau >= worst_tau {
                    worst_tau = tau;
                    crit_wire_id = out_w;
                }
                worst_hold =
                    worst_hold.min(cfg.t_hold_s - phase_skew_s - ev0.t_setup_s - ev0.t_hold_s);
                worst_rec = worst_rec.min(cfg.t_recover_s - 3.0 * tau - phase_skew_s);
                dyn_e += 0.5 * (ev0.e_load_j + ev1.e_load_j);
            }
        }

        if net.cells.is_empty() && net.inputs.is_empty() {
            worst_hold = cfg.t_hold_s;
            worst_rec = cfg.t_recover_s;
        }
        let ratio = worst_tau / cfg.t_ramp_s;
        let v_err_frac = if ratio <= 0.0 {
            0.0
        } else {
            ratio * (1.0 - (-1.0 / ratio).exp())
        };
        if ratio > cfg.max_rc_to_tramp_ratio {
            violations.push(AstaViolation {
                kind: AstaCheckKind::RampCompletion,
                detail: format!(
                    "{} tau_node/T_ramp {:.4} exceeds {:.4} at wire {}",
                    corner.as_str(),
                    ratio,
                    cfg.max_rc_to_tramp_ratio,
                    crit_wire_id
                ),
            });
        }
        if worst_hold < cfg.min_hold_margin_s {
            violations.push(AstaViolation {
                kind: AstaCheckKind::HoldTiming,
                detail: format!(
                    "{} hold slack {:.3e} s < min margin {:.3e} s",
                    corner.as_str(),
                    worst_hold,
                    cfg.min_hold_margin_s
                ),
            });
        }
        if worst_rec < cfg.min_recovery_margin_s {
            violations.push(AstaViolation {
                kind: AstaCheckKind::RecoveryTiming,
                detail: format!(
                    "{} recovery slack {:.3e} s < min margin {:.3e} s",
                    corner.as_str(),
                    worst_rec,
                    cfg.min_recovery_margin_s
                ),
            });
        }
        if corner == ProcessCorner::Tt {
            tt_dyn_e_cycle = dyn_e;
        }
        if corner == ProcessCorner::Ss {
            worst_tau_ss = worst_tau;
        }
        worst_leak_e_cycle = worst_leak_e_cycle.max(leak_e);
        corners.push(CornerTimingMetrics {
            corner,
            temp_c,
            worst_tau_node_s: worst_tau,
            worst_rc_to_tramp: ratio,
            worst_voltage_err_frac: v_err_frac,
            worst_hold_slack_s: worst_hold,
            worst_recovery_slack_s: worst_rec,
            critical_wire_id: crit_wire_id,
            dynamic_energy_j_per_cycle: dyn_e,
            leakage_energy_j_per_cycle: leak_e,
        });
    }

    let resonant_q = evaluate_resonance_and_q(
        net,
        rc,
        cfg,
        trimmed_cap_f,
        effective_q,
        tt_dyn_e_cycle,
        worst_leak_e_cycle,
        &mut violations,
    );
    let gals_cdc = evaluate_gals_links(&rc.gals_links, worst_tau_ss, &mut violations);
    let passed = violations.is_empty();

    Ok(AstaReport {
        name: net.name.clone(),
        node: lib.node,
        provenance: lib.provenance.clone(),
        balance: PhaseBalanceMetrics {
            nominal_cap_f,
            raw_delta_c_over_c,
            data_modulation_frac,
            trim_codes,
            trimmed_cap_f,
            post_trim_delta_c_over_c,
            q_coupled_lock_margin_frac,
        },
        corners,
        phase_skew_s,
        worst_crosstalk_ratio,
        resonant_q,
        gals_cdc,
        violations,
        passed,
        arithmetic: None,
    })
}
