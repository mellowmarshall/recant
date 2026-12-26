//! Continuous DVFS optimization (`f_opt`, `f_edp_opt`), exact breakeven root-finding,
//! and multi-corner sweep orchestration.
//!
//! Because resonant tank loss clamps to `1.0` above `tank_loss_clamp_freq_hz(Q)`, adiabatic
//! energy `E(f)` and `E(f) - E_cmos(f)` are strictly unimodal on `(0, f_clamp]` and strictly
//! decreasing on `[f_clamp, +inf)`. Optimization and breakeven root-finding split the domain
//! at `f_clamp(Q)` so wide sweeps above `f_clamp` never discard the adiabatic valley. At fixed
//! `Vdd`, `E(f)` grows sublinearly in `f`, so `EDP(f) = E(f) / f` is strictly decreasing and
//! pins `f_edp_opt_hz` to `f_max_hz`.

use crate::dvfs::model::{
    CornerTerms, Stage2Anchor, corner_terms, evaluate_point_with_anchor, load_stage2_anchor,
    tank_loss_clamp_freq_hz, total_energy_j,
};
use crate::dvfs::{
    BreakevenWindow, DVFS_SCHEMA_VERSION, DvfsArch, DvfsCorner, DvfsCornerSummary,
    DvfsCurveSummary, DvfsError, DvfsPoint, DvfsSweepConfig, DvfsSweepReport,
};

const GOLDEN_ITERS: usize = 84;
const BISECT_ITERS: usize = 84;
const GOLDEN_INV_PHI: f64 = 0.618_033_988_749_894_9;

/// Standard set of calibrated-anchor and thermal/voltage corners for envelope sweeps.
pub fn default_corners() -> Vec<DvfsCorner> {
    vec![
        DvfsCorner::stage2_anchor(),
        DvfsCorner::cryo_77k(),
        DvfsCorner::cold_240k(),
        DvfsCorner::room_300k_tt(),
        DvfsCorner::low_v_300k_tt(),
        DvfsCorner::hot_358k_ff(),
        DvfsCorner::hot_398k_ss(),
    ]
}

/// Evaluate a single DVFS operating point for one architecture and corner.
pub fn evaluate_point(
    corner: &DvfsCorner,
    arch: DvfsArch,
    frequency_hz: f64,
) -> Result<DvfsPoint, DvfsError> {
    let anchor = load_stage2_anchor()?;
    let terms = corner_terms(corner, &anchor)?;
    evaluate_point_with_anchor(corner, &terms, &anchor, arch, frequency_hz)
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

fn solve_breakeven_window(
    arch: DvfsArch,
    terms: &CornerTerms,
    anchor: &Stage2Anchor,
    config: &DvfsSweepConfig,
    f_clamp_hz: f64,
    grid_seed_i1: Option<(f64, f64)>,
) -> BreakevenWindow {
    if arch == DvfsArch::Rv32iCmos {
        return BreakevenWindow::Always;
    }
    let diff = |f: f64| {
        total_energy_j(arch, terms, anchor, f)
            - total_energy_j(DvfsArch::Rv32iCmos, terms, anchor, f)
    };
    let lo_f = config.f_min_hz;
    let hi_f = config.f_max_hz;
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

fn summarize_curve(
    corner: &DvfsCorner,
    terms: &CornerTerms,
    anchor: &Stage2Anchor,
    arch: DvfsArch,
    config: &DvfsSweepConfig,
    freqs: &[f64],
) -> Result<DvfsCurveSummary, DvfsError> {
    let f_clamp_hz = match arch {
        DvfsArch::Rv32iCmos => f64::INFINITY,
        DvfsArch::Adiabatic2Lal | DvfsArch::AdiabaticS2lal => {
            tank_loss_clamp_freq_hz(terms.tank_q, anchor)
        }
    };
    let mut points = Vec::with_capacity(freqs.len());
    let mut calibrated_points = 0usize;
    let mut grid_best_e = (freqs[0], f64::INFINITY);
    let mut grid_best_edp = (freqs[0], f64::INFINITY);
    let mut grid_best_diff_i1: Option<(f64, f64)> = None;
    for &f in freqs {
        let pt = evaluate_point_with_anchor(corner, terms, anchor, arch, f)?;
        if pt.calibrated {
            calibrated_points += 1;
        }
        if pt.total_energy_j < grid_best_e.1 {
            grid_best_e = (f, pt.total_energy_j);
        }
        if pt.edp_js < grid_best_edp.1 {
            grid_best_edp = (f, pt.edp_js);
        }
        if arch != DvfsArch::Rv32iCmos && f <= f_clamp_hz {
            let d = pt.total_energy_j - total_energy_j(DvfsArch::Rv32iCmos, terms, anchor, f);
            if grid_best_diff_i1.is_none_or(|(_, best)| d < best) {
                grid_best_diff_i1 = Some((f, d));
            }
        }
        points.push(pt);
    }
    let (f_opt_hz, min_energy_j) = minimize_split_log_freq(
        config.f_min_hz,
        config.f_max_hz,
        f_clamp_hz,
        grid_best_e.0,
        grid_best_e.1,
        |f| total_energy_j(arch, terms, anchor, f),
    );
    let cmos_at_opt = total_energy_j(DvfsArch::Rv32iCmos, terms, anchor, f_opt_hz);
    let savings_vs_cmos_at_f_opt = cmos_at_opt / min_energy_j;

    let edp_seed_f = grid_best_edp.0.max(f_opt_hz);
    let (raw_f_edp_hz, raw_min_edp_js) = minimize_split_log_freq(
        f_opt_hz,
        config.f_max_hz,
        f_clamp_hz,
        edp_seed_f,
        total_energy_j(arch, terms, anchor, edp_seed_f) / edp_seed_f,
        |f| total_energy_j(arch, terms, anchor, f) / f,
    );
    let (f_edp_opt_hz, min_edp_js) =
        if grid_best_edp.1 < raw_min_edp_js && grid_best_edp.0 >= f_opt_hz {
            grid_best_edp
        } else {
            (raw_f_edp_hz.max(f_opt_hz), raw_min_edp_js)
        };
    let breakeven_vs_cmos =
        solve_breakeven_window(arch, terms, anchor, config, f_clamp_hz, grid_best_diff_i1);
    Ok(DvfsCurveSummary {
        arch,
        grid_best_f_opt_hz: grid_best_e.0,
        grid_best_energy_j: grid_best_e.1,
        f_opt_hz,
        min_energy_j,
        savings_vs_cmos_at_f_opt,
        grid_best_f_edp_opt_hz: grid_best_edp.0,
        grid_best_edp_js: grid_best_edp.1,
        f_edp_opt_hz,
        min_edp_js,
        breakeven_vs_cmos,
        calibrated_points,
        points,
    })
}

/// Evaluate all three architectures (`2LAL`, `S2LAL`, `RV32I CMOS`) at a single corner.
pub fn evaluate_corner(
    corner: &DvfsCorner,
    config: &DvfsSweepConfig,
) -> Result<DvfsCornerSummary, DvfsError> {
    let freqs = config.frequencies()?;
    let anchor = load_stage2_anchor()?;
    let terms = corner_terms(corner, &anchor)?;
    let lal2 = summarize_curve(
        corner,
        &terms,
        &anchor,
        DvfsArch::Adiabatic2Lal,
        config,
        &freqs,
    )?;
    let s2lal = summarize_curve(
        corner,
        &terms,
        &anchor,
        DvfsArch::AdiabaticS2lal,
        config,
        &freqs,
    )?;
    let cmos = summarize_curve(corner, &terms, &anchor, DvfsArch::Rv32iCmos, config, &freqs)?;
    Ok(DvfsCornerSummary {
        corner: corner.clone(),
        effective_rc_time_const_s: terms.effective_rc_s,
        is_stage2_anchor_corner: terms.is_anchor_corner,
        lal2,
        s2lal,
        cmos,
    })
}

/// Evaluate a deterministic DVFS and thermal-corner sweep across a non-empty corner list.
pub fn evaluate_sweep(
    corners: &[DvfsCorner],
    config: &DvfsSweepConfig,
) -> Result<DvfsSweepReport, DvfsError> {
    if corners.is_empty() {
        return Err(DvfsError::EmptyCorners);
    }
    let freqs = config.frequencies()?;
    let anchor = load_stage2_anchor()?;
    let mut evaluated = Vec::with_capacity(corners.len());
    for corner in corners {
        let terms = corner_terms(corner, &anchor)?;
        let lal2 = summarize_curve(
            corner,
            &terms,
            &anchor,
            DvfsArch::Adiabatic2Lal,
            config,
            &freqs,
        )?;
        let s2lal = summarize_curve(
            corner,
            &terms,
            &anchor,
            DvfsArch::AdiabaticS2lal,
            config,
            &freqs,
        )?;
        let cmos = summarize_curve(corner, &terms, &anchor, DvfsArch::Rv32iCmos, config, &freqs)?;
        evaluated.push(DvfsCornerSummary {
            corner: corner.clone(),
            effective_rc_time_const_s: terms.effective_rc_s,
            is_stage2_anchor_corner: terms.is_anchor_corner,
            lal2,
            s2lal,
            cmos,
        });
    }
    Ok(DvfsSweepReport {
        schema_version: DVFS_SCHEMA_VERSION,
        provenance_banner: "DVFS and thermal-corner energy-envelope report: CALIBRATED [S] ONLY at the exact stage-2 2LAL anchor (10 MHz, 0.70 V, TT 298.15 K, Q=120, gate closed; [I] composition assumptions apply). ALL off-pick frequencies, voltages, process corners (SS/FF), temperatures (77 K, 240 K, 300 K, 358 K, 398 K), S2LAL curves, and scaled RV32I CMOS projections are UNCALIBRATED analytical projections [I]. No measured silicon claims.".into(),
        config: *config,
        corners: evaluated,
    })
}

/// Evaluate the default multi-corner DVFS envelope report across [`default_corners`].
pub fn default_sweep_report() -> Result<DvfsSweepReport, DvfsError> {
    let corners = default_corners();
    let cfg = DvfsSweepConfig::default_envelope();
    evaluate_sweep(&corners, &cfg)
}
