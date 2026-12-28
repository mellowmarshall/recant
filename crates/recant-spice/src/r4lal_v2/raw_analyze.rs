#![doc = "Quadrature edge analyzer, bit verifier, and signed energy conservation ledger over ngspice .raw waveforms."]

use super::R4lalV2Error;
use super::cells::{SymbolKey, SymbolNode};
use super::deck::BuiltV2Deck;
use super::orbit::{
    advance_word, expected_q2_stage, expected_xor2_stage, is_maj_symbol_active,
    is_q2_or_xor2_active, unpack3,
};
use super::raw_format::{RawTable, col, crossings, integrate, interp};
use super::report::V2Metrics;
use super::spec::{AluCell, ClockArchitecture, V2Spec};

#[doc = "Analyze a live transient `.raw` waveform against `spec` and `deck`."]
pub fn analyze_v2_raw(
    spec: &V2Spec,
    deck: &BuiltV2Deck,
    raw: &RawTable,
) -> Result<V2Metrics, R4lalV2Error> {
    spec.validate()?;
    raw.validate_invariants()?;
    if !raw.title_matches(&spec.deck_title()) {
        return Err(R4lalV2Error::InvalidRaw("raw title mismatch"));
    }
    let t = col(raw, "time")?;
    let tper = 1.0 / spec.freq_hz;
    let stop = spec.total_cycles as f64 * tper;
    if t[t.len() - 1] < stop * (1.0 - 1.0e-6) {
        return Err(R4lalV2Error::InvalidMeasurement("early_stop"));
    }

    match spec.clock {
        ClockArchitecture::IdealPureSine => analyze_ideal(spec, deck, raw, t),
        ClockArchitecture::AutonomousStar { .. } => analyze_autonomous(spec, deck, raw, t),
    }
}

fn analyze_ideal(
    spec: &V2Spec,
    deck: &BuiltV2Deck,
    raw: &RawTable,
    t: &[f64],
) -> Result<V2Metrics, R4lalV2Error> {
    let tper = 1.0 / spec.freq_hz;
    let t_last = t[t.len() - 1];
    let a = spec.measure_start_cycle as f64 * tper;
    let b = spec.measure_end_cycle as f64 * tper;
    let n_cyc = spec.measure_end_cycle - spec.measure_start_cycle;
    let ops = n_cyc as f64 * spec.cell.ops_per_cycle() * spec.copies as f64;

    let vdd = col(raw, "vdd")?;
    let ivdd = col(raw, "@vvdd")?;
    let p_vdd: Vec<f64> = vdd.iter().zip(ivdd).map(|(&v, &i)| -v * i).collect();
    let e_vdd = integrate(t, &p_vdd, a, b);

    let mut e_clk = 0.0;
    for k in 0..4usize {
        let p_name = ["p0", "p1", "p2", "p3"][k];
        let i_name = ["@vp0", "@vp1", "@vp2", "@vp3"][k];
        let vp = col(raw, p_name)?;
        let ip = col(raw, i_name)?;
        let pp: Vec<f64> = vp.iter().zip(ip).map(|(&v, &i)| v * i).collect();
        e_clk += integrate(t, &pp, a, b);
    }

    let mut worst_mv = 0.0f64;
    let mut bad = 0usize;
    let mut checks = 0usize;
    for cyc in spec.measure_start_cycle..spec.measure_end_cycle {
        for j in 0..4usize {
            let ts = (cyc as f64 + 0.25 + 0.25 * j as f64) * tper;
            if ts > t_last {
                return Err(R4lalV2Error::InvalidMeasurement(
                    "incomplete_measurement_window",
                ));
            }
            check_stage_symbols(
                spec,
                &deck.symbols,
                raw,
                t,
                j,
                cyc,
                true,
                ts,
                &mut worst_mv,
                &mut bad,
                &mut checks,
            )?;
            let opp = (j + 2) % 4;
            let opp_cyc = cyc.saturating_sub(usize::from(j < 2));
            check_stage_symbols(
                spec,
                &deck.symbols,
                raw,
                t,
                opp,
                opp_cyc,
                false,
                ts,
                &mut worst_mv,
                &mut bad,
                &mut checks,
            )?;
        }
    }

    let e_total_fj = (e_vdd + e_clk) / ops * 1.0e15;
    Ok(V2Metrics {
        measured_freq_hz: spec.freq_hz,
        battery_fj_per_op: e_total_fj,
        active_fj_per_op: e_total_fj,
        rf_loss_fj_per_op: 0.0,
        divider_fj_per_op: 0.0,
        delta_star_fj_per_op: 0.0,
        delta_lc_fj_per_op: 0.0,
        energy_residual_pct: 0.0,
        phase_slips: 0,
        all_min_gap_deg: 90.0,
        all_max_gap_deg: 90.0,
        settled_min_gap_deg: 90.0,
        settled_max_gap_deg: 90.0,
        clk_min_v: 0.0,
        clk_max_v: spec.vdd_v,
        worst_rail_err_mv: worst_mv,
        bad_checks: bad,
        total_checks: checks,
        mos_instances: deck.mos_instances,
    })
}

fn analyze_autonomous(
    spec: &V2Spec,
    deck: &BuiltV2Deck,
    raw: &RawTable,
    t: &[f64],
) -> Result<V2Metrics, R4lalV2Error> {
    let tanks = deck
        .tanks
        .ok_or(R4lalV2Error::InvalidMeasurement("missing_tanks"))?;
    let tper = 1.0 / spec.freq_hz;
    let t_last = t[t.len() - 1];
    let v_mid = 0.5 * spec.vdd_v;

    let init_v = col(raw, "init")?;
    let init_falls = crossings(t, init_v, v_mid, false, 0.0);
    let release = init_falls
        .last()
        .copied()
        .ok_or(R4lalV2Error::InvalidMeasurement("init_never_fell"))?
        - 0.005 * tper;

    let ph = [
        col(raw, "p0")?,
        col(raw, "p1")?,
        col(raw, "p2")?,
        col(raw, "p3")?,
    ];
    let up: [Vec<f64>; 4] = std::array::from_fn(|k| crossings(t, ph[k], v_mid, true, release));
    let dn: [Vec<f64>; 4] = std::array::from_fn(|k| crossings(t, ph[k], v_mid, false, release));
    let ref_edges = &up[0];
    let first = spec.measure_start_cycle;
    let end = spec.measure_end_cycle;
    if ref_edges.len() <= end {
        return Err(R4lalV2Error::InvalidMeasurement("insufficient_cycles"));
    }

    let mut slips = 0usize;
    let mut all_min_gap = f64::INFINITY;
    let mut all_max_gap = 0.0f64;
    let mut settled_min_gap = f64::INFINITY;
    let mut settled_max_gap = 0.0f64;
    let mut stages: Vec<(usize, usize, bool, f64)> = Vec::new();

    for c in 0..ref_edges.len() - 1 {
        let a = ref_edges[c];
        let b = ref_edges[c + 1];
        let period = b - a;
        let in_window = c >= first && c < end;
        let mut marks = [0.0f64; 5];
        marks[0] = a;
        marks[4] = b;
        let mut count_ok = true;
        for idx in 1..4usize {
            let u = &up[idx];
            let lo = u.partition_point(|&x| x < a);
            let hi = lo + u[lo..].partition_point(|&x| x < b);
            let count = hi - lo;
            if in_window && count == 0 {
                return Err(R4lalV2Error::InvalidMeasurement(
                    "incomplete_measurement_window",
                ));
            }
            if count == 1 {
                marks[idx] = u[lo];
            } else {
                count_ok = false;
            }
        }
        let mono_ok = marks.windows(2).all(|w| w[1] > w[0]);
        let period_ok = period > 0.70 * tper && period < 1.35 * tper;
        if !count_ok || !mono_ok || !period_ok {
            slips += 1;
            continue;
        }
        for w in marks.windows(2) {
            let deg = (w[1] - w[0]) * 360.0 / period;
            all_min_gap = all_min_gap.min(deg);
            all_max_gap = all_max_gap.max(deg);
            if in_window {
                settled_min_gap = settled_min_gap.min(deg);
                settled_max_gap = settled_max_gap.max(deg);
            }
        }
        let mut one = Vec::with_capacity(8);
        let mut trailing_cutoff = false;
        for (j, &zt) in marks[..4].iter().enumerate() {
            let lim = zt + 0.85 * period;
            let d = &dn[j];
            let lo = d.partition_point(|&x| x <= zt);
            let hi = lo + d[lo..].partition_point(|&x| x < lim);
            let count = hi - lo;
            if count != 1 {
                if in_window && count == 0 {
                    return Err(R4lalV2Error::InvalidMeasurement(
                        "incomplete_measurement_window",
                    ));
                }
                if !in_window && c >= end && count == 0 && lim > t_last {
                    trailing_cutoff = true;
                }
                break;
            }
            let mid = 0.5 * (zt + d[lo]);
            one.push((j, c, true, mid));
            let opp = (j + 2) % 4;
            let opp_c = c.wrapping_sub(usize::from(j < 2));
            one.push((opp, opp_c, false, mid));
        }
        if one.len() == 8 {
            stages.extend(one);
        } else if !trailing_cutoff {
            slips += 1;
        }
    }

    let a = ref_edges[first];
    let b = ref_edges[end];
    let n_cyc = end - first;
    let measured_freq_hz = n_cyc as f64 / (b - a);

    let mut worst_mv = 0.0f64;
    let mut bad = 0usize;
    let mut checks = 0usize;
    for &(j, cyc, peak, ts) in &stages {
        let obs_c = if !peak && j >= 2 {
            cyc.wrapping_add(1)
        } else {
            cyc
        };
        if obs_c < first || obs_c >= end {
            continue;
        }
        check_stage_symbols(
            spec,
            &deck.symbols,
            raw,
            t,
            j,
            cyc,
            peak,
            ts,
            &mut worst_mv,
            &mut bad,
            &mut checks,
        )?;
    }

    let norm = 1.0e15 / (n_cyc as f64 * spec.cell.ops_per_cycle() * spec.copies as f64);
    let v_bat = col(raw, "bat")?;
    let v_star = col(raw, "star")?;
    let p_bat: Vec<f64> = v_bat
        .iter()
        .zip(col(raw, "@vbat")?)
        .map(|(&v, &i)| -v * i)
        .collect();
    let e_bat = integrate(t, &p_bat, a, b) * norm;

    let branch_e = |iname: &'static str| -> Result<f64, R4lalV2Error> {
        let iv = col(raw, iname)?;
        let p: Vec<f64> = v_bat.iter().zip(iv).map(|(&v, &i)| v * i).collect();
        Ok(integrate(t, &p, a, b) * norm)
    };
    let e_am = branch_e("@vam")?;
    let e_bu = branch_e("@vbu")?;
    let e_os = branch_e("@vos")?;
    let p_div: Vec<f64> = v_bat
        .iter()
        .zip(v_star)
        .map(|(&vb, &vs)| ((vb - vs).powi(2) + vs * vs) / deck.r_star_ohm)
        .collect();
    let e_div = integrate(t, &p_div, a, b) * norm;

    let p_port: Vec<f64> = v_star
        .iter()
        .zip(col(raw, "@vport")?)
        .map(|(&v, &i)| v * i)
        .collect();
    let mut e_aux = integrate(t, &p_port, a, b) * norm;

    let delta_store = |sig: &[f64], c: f64| -> f64 {
        let u0 = interp(t, sig, a);
        let u1 = interp(t, sig, b);
        norm * 0.5 * c * (u1 - u0) * (u1 + u0)
    };
    let v_diff: Vec<f64> = v_bat.iter().zip(v_star).map(|(&vb, &vs)| vb - vs).collect();
    let d_star = delta_store(&v_diff, deck.c_star_f) + delta_store(v_star, deck.c_star_f);

    let mut d_lc = 0.0;
    let mut e_rf = 0.0;
    let mut e_clk = 0.0;
    for (k, tk) in tanks.iter().enumerate() {
        let il = col(raw, ["@l0", "@l1", "@l2", "@l3"][k])?;
        let iclk = col(raw, ["@vclk0", "@vclk1", "@vclk2", "@vclk3"][k])?;
        let iact = col(raw, ["@vact0", "@vact1", "@vact2", "@vact3"][k])?;
        let zk = ph[k];
        let z_minus_s: Vec<f64> = zk.iter().zip(v_star).map(|(&z, &s)| z - s).collect();
        d_lc += delta_store(il, tk.l_h);
        if let Some(cp) = tk.cp_f {
            d_lc += delta_store(&z_minus_s, cp);
        }
        if tk.c_pad_f > 0.0 {
            d_lc += delta_store(zk, tk.c_pad_f);
        }
        let p_rf: Vec<f64> = il
            .iter()
            .zip(&z_minus_s)
            .map(|(&i, &dv)| i * i * tk.rs_ohm + (dv * dv) / tk.rp_ohm)
            .collect();
        e_rf += integrate(t, &p_rf, a, b) * norm;
        let p_clk: Vec<f64> = zk.iter().zip(iclk).map(|(&z, &i)| z * i).collect();
        e_clk += integrate(t, &p_clk, a, b) * norm;
        let p_act: Vec<f64> = zk.iter().zip(iact).map(|(&z, &i)| z * i).collect();
        e_aux += integrate(t, &p_act, a, b) * norm;
    }

    let active = (e_clk + e_am) + e_aux + e_bu + e_os;
    let ledger_sum = active + e_rf + e_div + d_star + d_lc;
    let res_pct = 100.0 * (e_bat - ledger_sum).abs() / e_bat.abs().max(1.0e-12);

    let mut clk_min = f64::INFINITY;
    let mut clk_max = f64::NEG_INFINITY;
    for pk in &ph {
        for endpoint in [interp(t, pk, a), interp(t, pk, b)] {
            clk_min = clk_min.min(endpoint);
            clk_max = clk_max.max(endpoint);
        }
    }
    for (idx, &tv) in t.iter().enumerate() {
        if tv >= a && tv <= b {
            for pk in &ph {
                clk_min = clk_min.min(pk[idx]);
                clk_max = clk_max.max(pk[idx]);
            }
        }
    }

    Ok(V2Metrics {
        measured_freq_hz,
        battery_fj_per_op: e_bat,
        active_fj_per_op: active,
        rf_loss_fj_per_op: e_rf,
        divider_fj_per_op: e_div,
        delta_star_fj_per_op: d_star,
        delta_lc_fj_per_op: d_lc,
        energy_residual_pct: res_pct,
        phase_slips: slips,
        all_min_gap_deg: if all_min_gap.is_finite() {
            all_min_gap
        } else {
            0.0
        },
        all_max_gap_deg: all_max_gap,
        settled_min_gap_deg: if settled_min_gap.is_finite() {
            settled_min_gap
        } else {
            0.0
        },
        settled_max_gap_deg: settled_max_gap,
        clk_min_v: clk_min,
        clk_max_v: clk_max,
        worst_rail_err_mv: worst_mv,
        bad_checks: bad,
        total_checks: checks,
        mos_instances: deck.mos_instances,
    })
}

#[allow(clippy::too_many_arguments)]
fn check_stage_symbols(
    spec: &V2Spec,
    symbols: &[SymbolNode],
    raw: &RawTable,
    t: &[f64],
    stage: usize,
    cyc: usize,
    peak: bool,
    ts: f64,
    worst_mv: &mut f64,
    bad: &mut usize,
    checks: &mut usize,
) -> Result<(), R4lalV2Error> {
    let tol = spec.vdd_v * 0.12;
    let q2_w = if spec.cell == AluCell::Q2Fredkin {
        expected_q2_stage(spec.init_word, cyc, stage)
    } else {
        [0; 3]
    };
    let xor_w = if spec.cell == AluCell::Xor2Cnot {
        expected_xor2_stage(spec.init_word, cyc, stage)
    } else {
        [0; 2]
    };
    let maj_w = if spec.cell == AluCell::CuccaroMaj {
        unpack3(advance_word(AluCell::CuccaroMaj, spec.init_word, cyc))
    } else {
        [0; 3]
    };

    for sym in symbols {
        if sym.stage != stage {
            continue;
        }
        let act = match sym.key {
            SymbolKey::Indexed { bit, ctrl, val } => {
                if spec.cell == AluCell::Q2Fredkin {
                    is_q2_or_xor2_active(stage, bit, ctrl, val, &q2_w)
                } else {
                    is_q2_or_xor2_active(stage, bit, ctrl, val, &xor_w)
                }
            }
            SymbolKey::Maj { kind, k0, k1 } => is_maj_symbol_active(stage, kind, k0, k1, maj_w),
        };
        let hi_col = raw
            .col(&sym.hi)
            .ok_or(R4lalV2Error::MissingMeasurement("symbol_hi"))?;
        let lo_col = raw
            .col(&sym.lo)
            .ok_or(R4lalV2Error::MissingMeasurement("symbol_lo"))?;
        let hi_tgt = if peak && act { spec.vdd_v } else { 0.0 };
        let lo_tgt = if peak && act { 0.0 } else { spec.vdd_v };
        let err_hi = (interp(t, hi_col, ts) - hi_tgt).abs();
        let err_lo = (interp(t, lo_col, ts) - lo_tgt).abs();
        *checks += 2;
        if err_hi >= tol {
            *bad += 1;
        }
        if err_lo >= tol {
            *bad += 1;
        }
        *worst_mv = worst_mv.max(err_hi * 1.0e3).max(err_lo * 1.0e3);
    }
    Ok(())
}
