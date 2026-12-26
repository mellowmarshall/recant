//! Stage-2 calibrated anchor equations, continuous optimization, and breakeven root-finding
//! for verified-kernel DVFS sweeps, mirroring `recant_energy::dvfs`.
//!
//! Modeling conventions:
//! - In `stage2_10mhz.params`, roughly `77%` of `d_ref_j` (`~33.41 pJ`) comes from per-cycle
//!   register-file hold clock swing rather than adder datapath swing. Multiplying full `d_eff`
//!   by `se_steps = lal2_stages / ADDER_SE` scales register-hold clock swing proportionally to
//!   `se_steps / lal2_cycles`.
//! - Kernel adiabatic curves are compared against a fixed-corner RV32I CMOS reference clock
//!   `cmos_clock_hz = 500 MHz / rc_s` (unlike `recant_energy::dvfs`, which compares adiabatic
//!   and CMOS at the same swept frequency `f`).
//! - Because `loss_tank` clamps at `1.0` above `tank_loss_clamp_freq_hz(Q)`, adiabatic energy
//!   is strictly unimodal on `(0, f_clamp]` and strictly decreasing on `[f_clamp, +inf)`;
//!   optimization and breakeven root-finding split at `f_clamp(Q)`.
//! - Per-op EDP includes the latency factor `T_per_op = (lal2_cycles / batch_logical_ops) / f`;
//!   at fixed `Vdd`, `E(f)` grows sublinearly in `f`, so `EDP(f)` is strictly decreasing and
//!   pins `f_edp_opt_hz` to `f_max_hz`.

use std::f64::consts::{FRAC_PI_4, PI};

use recant_spice::tank_schema::ADDER_SE;

use crate::dvfs_report::{
    BreakevenWindow, DvfsReportConfig, DvfsReportError, KernelCornerDvfs, ProcessCorner,
    ThermalCorner,
};

const STAGE2_ANCHOR_FREQ_HZ: f64 = 10.0e6;
const STAGE2_ANCHOR_VDD_V: f64 = 0.7;
const STAGE2_ANCHOR_TEMP_K: f64 = 298.15;
const STAGE2_ANCHOR_TANK_Q: f64 = 120.0;
const BASELINE_A_CLOCK_HZ: f64 = 500.0e6;

const BASELINE_A_MEDIAN_ENERGY_NJ: f64 = 18_703.764;
const BASELINE_A_MEDIAN_RETIRED: f64 = 973_249.0;
const STAGE2_E_CELL_LO: f64 = 2.3144e-3;
const STAGE2_E_CELL_HI: f64 = 1.1746e-2;
const STAGE2_D_LO: f64 = 5.7379e-1;
const STAGE2_D_HI: f64 = 2.9037e0;
const STAGE2_ETA_MID: f64 = 0.977;

const INVX1_LEAKAGE_W: f64 = 520.424e-12;
const RF_10M_OWN_J: f64 = 7.733_614_828_596_937e-17;
const RF_1M_OWN_J: f64 = 1.379_035_725_995_612_5e-16;
const WORD_BITS_F: f64 = 32.0;
const REGISTERS_F: f64 = 31.0;
const BASELINE_A_FLOPS_F: f64 = 1953.0;
const LAL2_AREA_TO_CMOS_RATIO: f64 = 2.5;

const STAGE_LOAD_F: f64 = 3.21589e-16 + 4.353_582e-17 + 4.412_629e-16;
const TAU_STAGE_LOW_S: f64 = 5291.582 * STAGE_LOAD_F + 8.351_809_691_625_309e-13;
const TAU_STAGE_HIGH_S: f64 = 9507.809 * STAGE_LOAD_F + 8.100_466_414_205_364e-12;

const TANK_LOAD_F: f64 = 50.0e-12;
const TANK_TOTAL_F: f64 = 60.0e-12;
const TANK_PATH_OHM: f64 = 0.05;

const VT_EFFECTIVE_V: f64 = 0.22;
const ALPHA_POWER_EXP: f64 = 1.3;
const TEMP_MOBILITY_EXP: f64 = 0.26;
const DIBL_COEFF_PER_V: f64 = 3.5;
const LEAK_RATIO_PER_100K: f64 = 30.0;

const GOLDEN_ITERS: usize = 84;
const BISECT_ITERS: usize = 84;
const GOLDEN_INV_PHI: f64 = 0.618_033_988_749_894_9;

struct Anchor {
    cmos_j_per_op: f64,
    d_ref_j: f64,
    tau_ref_s: f64,
    p_leak_2lal_ref_w: f64,
    p_leak_cmos_ref_w: f64,
    x_ref: f64,
    loss_tank_ref_norm: f64,
    tank_frac_ref: f64,
}

fn tank_loss_fraction(tank_q: f64, freq_hz: f64) -> f64 {
    let q_r = 1.0 / (2.0 * PI * freq_hz * TANK_PATH_OHM * TANK_LOAD_F);
    let q_eff = 1.0 / (1.0 / tank_q + 1.0 / q_r);
    (TANK_TOTAL_F / TANK_LOAD_F) * PI / (4.0 * q_eff)
}

fn tank_loss_clamp_freq_hz(tank_q: f64, anchor: &Anchor) -> f64 {
    let cap_ratio = TANK_TOTAL_F / TANK_LOAD_F;
    let inv_q_limit = anchor.tank_frac_ref / (anchor.loss_tank_ref_norm * cap_ratio * FRAC_PI_4);
    let inv_q_r_limit = inv_q_limit - 1.0 / tank_q;
    inv_q_r_limit / (2.0 * PI * TANK_PATH_OHM * TANK_LOAD_F)
}

fn stage2_anchor() -> Anchor {
    let cmos_j_per_op = (BASELINE_A_MEDIAN_ENERGY_NJ * 1.0e-9) / BASELINE_A_MEDIAN_RETIRED;
    let e_cell_ref_j = 0.5 * (STAGE2_E_CELL_LO + STAGE2_E_CELL_HI) * cmos_j_per_op;
    let d_ref_j = 0.5 * (STAGE2_D_LO + STAGE2_D_HI) * cmos_j_per_op;
    let hold_leak_per_bit_w = ((RF_1M_OWN_J - RF_10M_OWN_J) / (1.0e-6 - 1.0e-7)).max(0.0);
    let held_bits_mid = 0.5 * (REGISTERS_F * WORD_BITS_F + BASELINE_A_FLOPS_F);
    let datapath_leak_w = 2.0 * WORD_BITS_F * INVX1_LEAKAGE_W;
    let p_leak_2lal_ref_w = datapath_leak_w + held_bits_mid * hold_leak_per_bit_w;
    let p_leak_cmos_ref_w = p_leak_2lal_ref_w / LAL2_AREA_TO_CMOS_RATIO;
    let e_leak_ref_j = p_leak_2lal_ref_w / STAGE2_ANCHOR_FREQ_HZ;
    let e_ramp_ref_j = e_cell_ref_j - e_leak_ref_j;
    let x_ref = e_ramp_ref_j / (d_ref_j - e_ramp_ref_j);
    let s_ref = x_ref / (1.0 + x_ref);
    let loss_tank_ref_norm = (1.0 - STAGE2_ETA_MID) / (1.0 - s_ref);
    let tau_ref_s = 0.5 * (TAU_STAGE_LOW_S + TAU_STAGE_HIGH_S);
    let tank_frac_ref = tank_loss_fraction(STAGE2_ANCHOR_TANK_Q, STAGE2_ANCHOR_FREQ_HZ);
    Anchor {
        cmos_j_per_op,
        d_ref_j,
        tau_ref_s,
        p_leak_2lal_ref_w,
        p_leak_cmos_ref_w,
        x_ref,
        loss_tank_ref_norm,
        tank_frac_ref,
    }
}

fn process_rc_scale(process: ProcessCorner) -> f64 {
    match process {
        ProcessCorner::Ss => 1.30,
        ProcessCorner::Tt => 1.00,
        ProcessCorner::Ff => 0.80,
    }
}

fn process_leak_scale(process: ProcessCorner) -> f64 {
    match process {
        ProcessCorner::Ss => 0.45,
        ProcessCorner::Tt => 1.00,
        ProcessCorner::Ff => 2.60,
    }
}

fn rc_scale(process: ProcessCorner, vdd_v: f64, temperature_k: f64) -> f64 {
    let v_ov_ref = STAGE2_ANCHOR_VDD_V - VT_EFFECTIVE_V;
    let v_ov = (vdd_v - VT_EFFECTIVE_V).max(0.05);
    let vdd_scale = (vdd_v / STAGE2_ANCHOR_VDD_V) * (v_ov_ref / v_ov).powf(ALPHA_POWER_EXP);
    let temp_scale = (temperature_k / STAGE2_ANCHOR_TEMP_K).powf(TEMP_MOBILITY_EXP);
    process_rc_scale(process) * vdd_scale * temp_scale
}

fn leak_scale(process: ProcessCorner, vdd_v: f64, temperature_k: f64) -> f64 {
    let vdd_scale =
        (vdd_v / STAGE2_ANCHOR_VDD_V) * (DIBL_COEFF_PER_V * (vdd_v - STAGE2_ANCHOR_VDD_V)).exp();
    let alpha_t = LEAK_RATIO_PER_100K.ln() / 100.0;
    let temp_scale = (alpha_t * (temperature_k - STAGE2_ANCHOR_TEMP_K)).exp();
    process_leak_scale(process) * vdd_scale * temp_scale
}

fn minimize_log_freq<F: Fn(f64) -> f64>(
    f_min_hz: f64,
    f_max_hz: f64,
    seed_f_hz: f64,
    seed_val: f64,
    eval: F,
) -> (f64, f64) {
    let mut a = f_min_hz.ln();
    let mut b = f_max_hz.ln();
    let mut c = b - GOLDEN_INV_PHI * (b - a);
    let mut d = a + GOLDEN_INV_PHI * (b - a);
    let mut fc = eval(c.exp());
    let mut fd = eval(d.exp());
    for _ in 0..GOLDEN_ITERS {
        if fc < fd {
            b = d;
            d = c;
            fd = fc;
            c = b - GOLDEN_INV_PHI * (b - a);
            fc = eval(c.exp());
        } else {
            a = c;
            c = d;
            fc = fd;
            d = a + GOLDEN_INV_PHI * (b - a);
            fd = eval(d.exp());
        }
    }
    let mid_f = (0.5 * (a + b)).exp().clamp(f_min_hz, f_max_hz);
    let candidates = [
        (seed_f_hz, seed_val),
        (f_min_hz, eval(f_min_hz)),
        (f_max_hz, eval(f_max_hz)),
        (mid_f, eval(mid_f)),
    ];
    let mut best = candidates[0];
    for &(f, v) in &candidates[1..] {
        if v < best.1 || (v == best.1 && f < best.0) {
            best = (f, v);
        }
    }
    best
}

fn minimize_split_log_freq<F: Fn(f64) -> f64>(
    f_min_hz: f64,
    f_max_hz: f64,
    f_clamp_hz: f64,
    seed_f_hz: f64,
    seed_val: f64,
    eval: F,
) -> (f64, f64) {
    let mut best = (seed_f_hz, seed_val);
    let mut consider = |f: f64, v: f64| {
        if v < best.1 || (v == best.1 && f < best.0) {
            best = (f, v);
        }
    };
    consider(f_min_hz, eval(f_min_hz));
    consider(f_max_hz, eval(f_max_hz));
    if f_min_hz < f_clamp_hz {
        let upper = f_max_hz.min(f_clamp_hz);
        let v_lo = eval(f_min_hz);
        let (f1, v1) = minimize_log_freq(f_min_hz, upper, f_min_hz, v_lo, eval);
        consider(f1, v1);
    }
    best
}

fn bisect_root_log<F: Fn(f64) -> f64>(
    lo_f: f64,
    hi_f: f64,
    keep_upper_when_le_zero: bool,
    diff: F,
) -> f64 {
    let mut lo = lo_f.ln();
    let mut hi = hi_f.ln();
    for _ in 0..BISECT_ITERS {
        let mid = 0.5 * (lo + hi);
        let v = diff(mid.exp());
        if keep_upper_when_le_zero {
            if v <= 0.0 {
                hi = mid;
            } else {
                lo = mid;
            }
        } else if v <= 0.0 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let chosen = if keep_upper_when_le_zero { hi } else { lo };
    chosen.exp().clamp(lo_f, hi_f)
}

fn solve_breakeven_window<F: Fn(f64) -> f64>(
    lo_f: f64,
    hi_f: f64,
    f_clamp_hz: f64,
    grid_seed_i1: Option<(f64, f64)>,
    diff: &F,
) -> BreakevenWindow {
    let d_lo = diff(lo_f);
    let d_hi = diff(hi_f);
    if f_clamp_hz <= lo_f {
        if d_hi > 0.0 {
            return BreakevenWindow::Never;
        }
        if d_lo <= 0.0 {
            return BreakevenWindow::Always;
        }
        return BreakevenWindow::Window {
            f_min_hz: bisect_root_log(lo_f, hi_f, true, diff),
            f_max_hz: hi_f,
        };
    }
    let upper_1 = hi_f.min(f_clamp_hz);
    let (seed_f, seed_d) = grid_seed_i1.unwrap_or((lo_f, d_lo));
    let (f_star_1, d_star_1) = minimize_log_freq(lo_f, upper_1, seed_f, seed_d, diff);
    let d_upper_1 = diff(upper_1);
    if upper_1 >= hi_f {
        if d_star_1 > 0.0 {
            return BreakevenWindow::Never;
        }
        if d_lo <= 0.0 && d_hi <= 0.0 {
            return BreakevenWindow::Always;
        }
        let win_lo = if d_lo <= 0.0 {
            lo_f
        } else {
            bisect_root_log(lo_f, f_star_1, true, diff)
        };
        let win_hi = if d_hi <= 0.0 {
            hi_f
        } else {
            bisect_root_log(f_star_1, hi_f, false, diff)
        };
        return BreakevenWindow::Window {
            f_min_hz: win_lo,
            f_max_hz: win_hi,
        };
    }
    if d_star_1 > 0.0 && d_hi > 0.0 {
        return BreakevenWindow::Never;
    }
    if d_lo <= 0.0 && d_upper_1 <= 0.0 {
        return BreakevenWindow::Always;
    }
    if d_star_1 <= 0.0 && (d_upper_1 <= 0.0 || d_star_1 <= d_hi) {
        let win_lo = if d_lo <= 0.0 {
            lo_f
        } else {
            bisect_root_log(lo_f, f_star_1, true, diff)
        };
        let win_hi = if d_upper_1 <= 0.0 {
            hi_f
        } else {
            bisect_root_log(f_star_1, upper_1, false, diff)
        };
        return BreakevenWindow::Window {
            f_min_hz: win_lo,
            f_max_hz: win_hi,
        };
    }
    BreakevenWindow::Window {
        f_min_hz: bisect_root_log(upper_1, hi_f, true, diff),
        f_max_hz: hi_f,
    }
}

pub(super) fn evaluate_kernel_corner(
    corner: &ThermalCorner,
    cfg: &DvfsReportConfig,
    batch_logical_ops: u64,
    rv32i_cycles: u64,
    lal2_cycles: u64,
    lal2_stages: u64,
) -> Result<KernelCornerDvfs, DvfsReportError> {
    let anchor = stage2_anchor();
    let vdd_ratio = corner.vdd_v / STAGE2_ANCHOR_VDD_V;
    let v2 = vdd_ratio * vdd_ratio;
    let rc_s = rc_scale(corner.process, corner.vdd_v, corner.temperature_k);
    let effective_rc_time_const_s = anchor.tau_ref_s * rc_s;
    let lk_s = leak_scale(corner.process, corner.vdd_v, corner.temperature_k);

    let cmos_clock_hz = BASELINE_A_CLOCK_HZ / rc_s;
    let cmos_instr_j =
        anchor.cmos_j_per_op * v2 + (anchor.p_leak_cmos_ref_w * lk_s) / cmos_clock_hz;
    let ops_f = batch_logical_ops as f64;
    let cmos_energy_per_op_j = ((rv32i_cycles as f64) * cmos_instr_j) / ops_f;

    let d_eff = anchor.d_ref_j * v2;
    let se_steps = (lal2_stages as f64) / (ADDER_SE as f64);
    let cycles_f = lal2_cycles as f64;
    let cycles_per_op = cycles_f / ops_f;
    let p_leak_2lal_w = anchor.p_leak_2lal_ref_w * lk_s;
    let f_clamp_hz = tank_loss_clamp_freq_hz(corner.tank_q, &anchor);

    let adiabatic_e_per_op = |freq_hz: f64| -> f64 {
        let x = anchor.x_ref * (freq_hz / STAGE2_ANCHOR_FREQ_HZ) * rc_s;
        let sat = x / (1.0 + x);
        let raw_tank = tank_loss_fraction(corner.tank_q, freq_hz);
        let loss_tank =
            (anchor.loss_tank_ref_norm * (raw_tank / anchor.tank_frac_ref)).clamp(0.0, 1.0);
        let dyn_step_j = d_eff * (sat + (1.0 - sat) * loss_tank);
        let leak_cycle_j = p_leak_2lal_w / freq_hz;
        (se_steps * dyn_step_j + cycles_f * leak_cycle_j) / ops_f
    };
    let edp_per_op =
        |freq_hz: f64| -> f64 { adiabatic_e_per_op(freq_hz) * (cycles_per_op / freq_hz) };

    let log_lo = cfg.f_min_hz.log10();
    let log_hi = cfg.f_max_hz.log10();
    let denom = (cfg.num_points - 1) as f64;
    let mut seed_e = (cfg.f_min_hz, f64::INFINITY);
    let mut seed_edp = (cfg.f_min_hz, f64::INFINITY);
    let mut grid_seed_diff_i1: Option<(f64, f64)> = None;
    for idx in 0..cfg.num_points {
        let f = if idx == 0 {
            cfg.f_min_hz
        } else if idx + 1 == cfg.num_points {
            cfg.f_max_hz
        } else {
            10.0_f64.powf(log_lo + ((idx as f64) / denom) * (log_hi - log_lo))
        };
        let e = adiabatic_e_per_op(f);
        let edp = e * (cycles_per_op / f);
        if e < seed_e.1 {
            seed_e = (f, e);
        }
        if edp < seed_edp.1 {
            seed_edp = (f, edp);
        }
        if f <= f_clamp_hz {
            let d = e - cmos_energy_per_op_j;
            if grid_seed_diff_i1.is_none_or(|(_, best)| d < best) {
                grid_seed_diff_i1 = Some((f, d));
            }
        }
    }

    let (f_opt_hz, min_adiabatic_energy_per_op_j) = minimize_split_log_freq(
        cfg.f_min_hz,
        cfg.f_max_hz,
        f_clamp_hz,
        seed_e.0,
        seed_e.1,
        adiabatic_e_per_op,
    );
    let peak_savings_vs_cmos = cmos_energy_per_op_j / min_adiabatic_energy_per_op_j;

    let edp_seed_f = seed_edp.0.max(f_opt_hz);
    let (raw_f_edp, raw_min_edp) = minimize_split_log_freq(
        f_opt_hz,
        cfg.f_max_hz,
        f_clamp_hz,
        edp_seed_f,
        edp_per_op(edp_seed_f),
        edp_per_op,
    );
    let (f_edp_opt_hz, min_edp_per_op_js) = if seed_edp.1 < raw_min_edp && seed_edp.0 >= f_opt_hz {
        seed_edp
    } else {
        (raw_f_edp.max(f_opt_hz), raw_min_edp)
    };

    let diff = |f: f64| adiabatic_e_per_op(f) - cmos_energy_per_op_j;
    let breakeven_window = solve_breakeven_window(
        cfg.f_min_hz,
        cfg.f_max_hz,
        f_clamp_hz,
        grid_seed_diff_i1,
        &diff,
    );

    let metrics = [
        effective_rc_time_const_s,
        cmos_clock_hz,
        cmos_energy_per_op_j,
        f_opt_hz,
        min_adiabatic_energy_per_op_j,
        peak_savings_vs_cmos,
        f_edp_opt_hz,
        min_edp_per_op_js,
    ];
    if metrics.iter().any(|v| !v.is_finite() || *v <= 0.0) {
        return Err(DvfsReportError::InvalidParameter(
            "non-finite or non-positive verified-kernel DVFS metric".into(),
        ));
    }

    Ok(KernelCornerDvfs {
        corner_id: corner.id.clone(),
        corner_label: corner.label.clone(),
        process: corner.process,
        vdd_v: corner.vdd_v,
        temperature_k: corner.temperature_k,
        tank_q: corner.tank_q,
        effective_rc_time_const_s,
        cmos_clock_hz,
        cmos_energy_per_op_j,
        f_opt_hz,
        min_adiabatic_energy_per_op_j,
        peak_savings_vs_cmos,
        f_edp_opt_hz,
        min_edp_per_op_js,
        breakeven_window,
        calibrated: false,
        provenance_tag: "[I]",
    })
}

impl crate::system_envelope::DvfsTerms {
    pub(crate) fn at(temp_k: f64, q: f64) -> Result<Self, String> {
        let a = stage2_anchor();
        let loss =
            a.loss_tank_ref_norm * (TANK_TOTAL_F / TANK_LOAD_F) * FRAC_PI_4 / a.tank_frac_ref;
        let tt = ProcessCorner::Tt;
        let v = STAGE2_ANCHOR_VDD_V;
        Ok(Self {
            d_j: a.d_ref_j,
            leak_w: a.p_leak_2lal_ref_w,
            leak_scale: leak_scale(tt, v, temp_k),
            k: a.x_ref * rc_scale(tt, v, temp_k) / STAGE2_ANCHOR_FREQ_HZ,
            loss_zero: loss / q,
            loss_slope: loss * 2.0 * PI * TANK_PATH_OHM * TANK_LOAD_F,
            clamp_hz: tank_loss_clamp_freq_hz(q, &a),
            s2lal: 1.85,
        })
    }
}
