#![doc = "Projected-gradient / active-set convex QP resonant power-clock equalization solver with independent 5-bit (Q=400) and WIN-S12 8-bit (Q=496.5) budgets."]

use std::collections::BTreeMap;

use crate::spatial_links::TierCoord;

use super::clock_extract::{
    ClockEqualizationMethod, Dead008Audit, IslandClockMetrics, assemble_method, build_island_geoms,
    evaluate_island_physical, macro_port_wire_rc, nominal_island_inductance_h, verify_dead008,
};
use super::grid_eval::verify_placement;
use super::qp_discrete::{
    DiscreteContext, evaluate_inl_16_corners_ppm, greedy_phase_search, group_fixed_rotation,
    one_hot, realize_qp_discrete_bank, validate_electrical_and_locks,
};
use super::qp_kkt::{
    KktCertificate, MimTrimBank, TRIM_REG, project_simplex_4, solve_trim_qp_exact,
};
use super::{HypergraphSpec, Result};

const SIMPLEX_REL_REG: f64 = 1e-4;
const SPG_MAX_ITERS: usize = 2_000;

#[doc = "Full Convex QP power-clock equalization benchmark report."]
#[derive(Clone, Debug, PartialEq)]
pub struct ClockEqualizationReport {
    #[doc = "Benchmark name."]
    pub name: String,
    #[doc = "Number of resonant clock islands."]
    pub island_count: usize,
    #[doc = "Structured joint KKT optimality certificate for the continuous convex QP."]
    pub qp_kkt: KktCertificate,
    #[doc = "Baseline naive unrotated placement with zero trim."]
    pub naive: ClockEqualizationMethod,
    #[doc = "Classical greedy sequential phase rotation baseline."]
    pub greedy_rotation: ClockEqualizationMethod,
    #[doc = "Continuous projected-gradient / active-set convex QP optimum."]
    pub qp_continuous: ClockEqualizationMethod,
    #[doc = "QP-guided discrete phase rotation + 5-bit MIM trim bank (Q=400 power budget)."]
    pub qp_discrete_5bit: ClockEqualizationMethod,
    #[doc = "QP-guided discrete phase rotation + real-PEX WIN-S12 8-bit MIM trim bank (Q=496.5 power budget)."]
    pub qp_discrete_win_s12_8bit: ClockEqualizationMethod,
    #[doc = "Worst-case 2^4=16 corner INL interphase detuning (ppm) for 5-bit trim (±0.35 LSB)."]
    pub five_bit_inl_interphase_ppm: f64,
    #[doc = "Worst-case 2^4=16 corner INL fixed-L abs detuning (ppm) for 5-bit trim (±0.35 LSB)."]
    pub five_bit_inl_fixed_l_ppm: f64,
    #[doc = "Worst-case 2^4=16 corner INL interphase detuning (ppm) for WIN-S12 8-bit trim (±0.230 LSB)."]
    pub win_s12_inl_interphase_ppm: f64,
    #[doc = "Worst-case 2^4=16 corner INL fixed-L abs detuning (ppm) for WIN-S12 8-bit trim (±0.230 LSB)."]
    pub win_s12_inl_fixed_l_ppm: f64,
    #[doc = "DEAD-008 verification proof for 5-bit discrete trim output."]
    pub dead008_audit_5bit: Dead008Audit,
    #[doc = "DEAD-008 verification proof for WIN-S12 8-bit discrete trim output."]
    pub dead008_audit_8bit: Dead008Audit,
}

#[doc = "Solve continuous projected-gradient / active-set convex QP plus discrete 5-bit and WIN-S12 8-bit MIM equalization with DEAD-008 verification."]
pub fn solve_resonant_clock_qp(
    spec: &HypergraphSpec,
    origins: &BTreeMap<String, TierCoord>,
) -> Result<ClockEqualizationReport> {
    verify_placement(spec, origins)?;
    let groups = validate_electrical_and_locks(spec)?;
    let bank8 = MimTrimBank::win_s12_8bit(&spec.silicon);
    let islands_8b = build_island_geoms(spec, origins, bank8.q_mim)?;
    let n_m = spec.macros.len();

    let mut naive_rots = vec![0_u8; n_m];
    for grp in &groups {
        let r0 = group_fixed_rotation(spec, grp).unwrap_or(0);
        for &i in grp {
            naive_rots[i] = r0;
        }
    }
    let naive_w = one_hot(&naive_rots);
    let l_nom_h: Vec<f64> = islands_8b
        .iter()
        .map(|isl| nominal_island_inductance_h(spec, isl, origins, &naive_w))
        .collect();
    let naive_islands: Vec<IslandClockMetrics> = islands_8b
        .iter()
        .enumerate()
        .map(|(idx, isl)| {
            evaluate_island_physical(
                spec,
                isl,
                origins,
                &naive_w,
                [0.0; 4],
                [0; 4],
                bank8.q_mim,
                l_nom_h[idx],
            )
        })
        .collect();
    let naive = assemble_method("naive_unrotated", spec, naive_islands, &naive_rots, None);
    let naive_e = naive.total_energy_fj;

    let mut macro_to_island = vec![0_usize; n_m];
    for (g_idx, isl) in islands_8b.iter().enumerate() {
        for &m_idx in &isl.macro_indices {
            macro_to_island[m_idx] = g_idx;
        }
    }
    let mut load_table = vec![[[0.0_f64; 4]; 4]; n_m];
    for (i, m) in spec.macros.iter().enumerate() {
        let isl = &islands_8b[macro_to_island[i]];
        let o = origins[&m.id];
        for (r, slot) in load_table[i].iter_mut().enumerate() {
            let (d, wc, _) = macro_port_wire_rc(spec, isl, i, o, r);
            for p in 0..4 {
                slot[p] = d[p] + wc[p];
            }
        }
    }

    let greedy_rots = greedy_phase_search(
        spec,
        &groups,
        &macro_to_island,
        &load_table,
        islands_8b.len(),
        &naive_rots,
    );
    let greedy_w = one_hot(&greedy_rots);
    let greedy_islands: Vec<IslandClockMetrics> = islands_8b
        .iter()
        .enumerate()
        .map(|(idx, isl)| {
            evaluate_island_physical(
                spec,
                isl,
                origins,
                &greedy_w,
                [0.0; 4],
                [0; 4],
                bank8.q_mim,
                l_nom_h[idx],
            )
        })
        .collect();
    let greedy_rotation = assemble_method(
        "greedy_phase_rotation",
        spec,
        greedy_islands,
        &greedy_rots,
        Some(naive_e),
    );

    let max_span = naive
        .islands
        .iter()
        .map(|isl| {
            let mx = isl.c_active_ff.iter().copied().fold(0.0_f64, f64::max);
            let mn = isl
                .c_active_ff
                .iter()
                .copied()
                .fold(f64::INFINITY, f64::min);
            mx - mn
        })
        .fold(0.0_f64, f64::max);
    let bank5 = MimTrimBank::five_bit(max_span.max(310.0));
    let islands_5b = build_island_geoms(spec, origins, bank5.q_mim)?;
    let u_cap_cont = bank8.max_cap_ff();

    let mut grp_w: Vec<[f64; 4]> = groups
        .iter()
        .map(|grp| {
            if let Some(fixed) = group_fixed_rotation(spec, grp) {
                let mut w = [0.0; 4];
                w[usize::from(fixed)] = 1.0;
                w
            } else {
                [0.25; 4]
            }
        })
        .collect();
    let total_f_sq: f64 = groups
        .iter()
        .map(|grp| {
            let mut s = 0.0_f64;
            for &i in grp {
                for row in &load_table[i] {
                    s += row.iter().map(|v| v * v).sum::<f64>();
                }
            }
            s
        })
        .sum();
    let uniform_reg = SIMPLEX_REL_REG * (total_f_sq / groups.len().max(1) as f64).max(1.0);

    let phi_and_grad = |w_vec: &[[f64; 4]]| -> (f64, Vec<[f64; 4]>, Vec<[f64; 4]>, KktCertificate) {
        let mut b = vec![[0.0_f64; 4]; islands_8b.len()];
        for (gi, grp) in groups.iter().enumerate() {
            for &i in grp {
                let isl_idx = macro_to_island[i];
                for r in 0..4 {
                    let wr = w_vec[gi][r];
                    if wr != 0.0 {
                        for p in 0..4 {
                            b[isl_idx][p] += wr * load_table[i][r][p];
                        }
                    }
                }
            }
        }
        let mut u_vec = vec![[0.0_f64; 4]; islands_8b.len()];
        let mut obj = 0.0_f64;
        let mut u_cert = KktCertificate {
            converged: true,
            ..KktCertificate::default()
        };
        for (isl_idx, isl) in islands_8b.iter().enumerate() {
            let (u_opt, cert) =
                solve_trim_qp_exact(b[isl_idx], u_cap_cont, isl.u_budget_ff, TRIM_REG);
            u_vec[isl_idx] = u_opt;
            u_cert.primal_err = u_cert.primal_err.max(cert.primal_err);
            u_cert.dual_err = u_cert.dual_err.max(cert.dual_err);
            u_cert.stationarity_err = u_cert.stationarity_err.max(cert.stationarity_err);
            u_cert.complementarity_err = u_cert.complementarity_err.max(cert.complementarity_err);
            let tot = [
                b[isl_idx][0] + u_opt[0],
                b[isl_idx][1] + u_opt[1],
                b[isl_idx][2] + u_opt[2],
                b[isl_idx][3] + u_opt[3],
            ];
            let mean = 0.25 * tot.iter().sum::<f64>();
            obj += 0.5 * tot.iter().map(|c| (c - mean).powi(2)).sum::<f64>()
                + 0.5 * TRIM_REG * u_opt.iter().map(|u| u * u).sum::<f64>();
        }
        let mut g_vec = vec![[0.0_f64; 4]; groups.len()];
        for (gi, grp) in groups.iter().enumerate() {
            obj += 0.5 * uniform_reg * w_vec[gi].iter().map(|x| x * x).sum::<f64>();
            if group_fixed_rotation(spec, grp).is_some() {
                continue;
            }
            for &i in grp {
                let isl_idx = macro_to_island[i];
                let tot = [
                    b[isl_idx][0] + u_vec[isl_idx][0],
                    b[isl_idx][1] + u_vec[isl_idx][1],
                    b[isl_idx][2] + u_vec[isl_idx][2],
                    b[isl_idx][3] + u_vec[isl_idx][3],
                ];
                let mean = 0.25 * tot.iter().sum::<f64>();
                for r in 0..4 {
                    for p in 0..4 {
                        g_vec[gi][r] += (tot[p] - mean) * load_table[i][r][p];
                    }
                }
            }
            for r in 0..4 {
                g_vec[gi][r] += uniform_reg * w_vec[gi][r];
            }
        }
        (obj, g_vec, u_vec, u_cert)
    };

    let (mut cur_obj, mut cur_g, mut u_cont, mut u_cert) = phi_and_grad(&grp_w);
    let step_safe = 1.0 / (total_f_sq + uniform_reg).max(1.0);
    let mut alpha_bb = step_safe;
    let mut history = [cur_obj; 8];
    let mut spg_iters = 0_usize;

    for iter in 0..SPG_MAX_ITERS {
        spg_iters = iter + 1;
        let mut w_gap = 0.0_f64;
        for (gi, grp) in groups.iter().enumerate() {
            if group_fixed_rotation(spec, grp).is_some() {
                continue;
            }
            let min_g = cur_g[gi].iter().copied().fold(f64::INFINITY, f64::min);
            let scale_g = cur_g[gi].iter().map(|x| x.abs()).fold(1.0_f64, f64::max);
            let gap: f64 = (0..4).map(|r| grp_w[gi][r] * (cur_g[gi][r] - min_g)).sum();
            w_gap = w_gap.max(gap / scale_g);
        }
        if w_gap < 1e-12 {
            break;
        }
        let ref_obj = history.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let mut step = alpha_bb;
        let mut accepted = None;
        for _ in 0..60 {
            let mut trial_w = grp_w.clone();
            let mut dir_dot = 0.0_f64;
            for (gi, grp) in groups.iter().enumerate() {
                if group_fixed_rotation(spec, grp).is_some() {
                    continue;
                }
                let nw = project_simplex_4([
                    grp_w[gi][0] - step * cur_g[gi][0],
                    grp_w[gi][1] - step * cur_g[gi][1],
                    grp_w[gi][2] - step * cur_g[gi][2],
                    grp_w[gi][3] - step * cur_g[gi][3],
                ]);
                for r in 0..4 {
                    dir_dot += cur_g[gi][r] * (nw[r] - grp_w[gi][r]);
                }
                trial_w[gi] = nw;
            }
            let (next_obj, next_g, next_u, next_cert) = phi_and_grad(&trial_w);
            if next_obj <= ref_obj + 1e-4 * dir_dot + 1e-14 * ref_obj.abs().max(1.0) {
                accepted = Some((trial_w, next_obj, next_g, next_u, next_cert));
                break;
            }
            step *= 0.5;
        }
        let Some((next_w, next_obj, next_g, next_u, next_cert)) = accepted else {
            break;
        };
        let (mut ss, mut sy, mut yy) = (0.0_f64, 0.0_f64, 0.0_f64);
        for gi in 0..groups.len() {
            for r in 0..4 {
                let s = next_w[gi][r] - grp_w[gi][r];
                let y = next_g[gi][r] - cur_g[gi][r];
                ss += s * s;
                sy += s * y;
                yy += y * y;
            }
        }
        if sy > 1e-30 && yy > 1e-30 && ss > 1e-30 {
            let bb = if iter % 2 == 0 { ss / sy } else { sy / yy };
            alpha_bb = bb.clamp(step_safe * 1e-2, 1.0 / uniform_reg.max(1e-12));
        } else {
            alpha_bb = (alpha_bb * 2.0).min(1.0 / uniform_reg.max(1e-12));
        }
        grp_w = next_w;
        cur_obj = next_obj;
        cur_g = next_g;
        u_cont = next_u;
        u_cert = next_cert;
        history[(iter + 1) % history.len()] = cur_obj;
    }

    let mut cont_w = vec![[0.0_f64; 4]; n_m];
    let mut qp_rots = naive_rots.clone();
    let mut w_primal = 0.0_f64;
    let mut w_comp = 0.0_f64;
    for (gi, grp) in groups.iter().enumerate() {
        let sum_w: f64 = grp_w[gi].iter().sum();
        w_primal = w_primal.max((sum_w - 1.0).abs());
        for &wr in &grp_w[gi] {
            w_primal = w_primal.max((-wr).max(0.0));
        }
        if group_fixed_rotation(spec, grp).is_none() {
            let min_g = cur_g[gi].iter().copied().fold(f64::INFINITY, f64::min);
            let scale_g = cur_g[gi].iter().map(|x| x.abs()).fold(1.0_f64, f64::max);
            let gap: f64 = (0..4).map(|r| grp_w[gi][r] * (cur_g[gi][r] - min_g)).sum();
            w_comp = w_comp.max(gap / scale_g);
        }
        let best_r = group_fixed_rotation(spec, grp).unwrap_or_else(|| {
            (0..4)
                .max_by(|&a, &b| grp_w[gi][a].total_cmp(&grp_w[gi][b]).then(b.cmp(&a)))
                .unwrap() as u8
        });
        for &i in grp {
            cont_w[i] = grp_w[gi];
            qp_rots[i] = best_r;
        }
    }
    let primal_err = u_cert.primal_err.max(w_primal);
    let dual_err = u_cert.dual_err;
    let stationarity_err = u_cert.stationarity_err.max(w_comp);
    let complementarity_err = u_cert.complementarity_err.max(w_comp);
    let max_residual = primal_err
        .max(dual_err)
        .max(stationarity_err)
        .max(complementarity_err);
    let qp_kkt = KktCertificate {
        converged: max_residual < 1e-9,
        iterations: spg_iters,
        primal_err,
        dual_err,
        stationarity_err,
        complementarity_err,
        max_residual,
    };

    let cont_islands: Vec<IslandClockMetrics> = islands_8b
        .iter()
        .enumerate()
        .map(|(idx, isl)| {
            evaluate_island_physical(
                spec,
                isl,
                origins,
                &cont_w,
                u_cont[idx],
                [0; 4],
                bank8.q_mim,
                l_nom_h[idx],
            )
        })
        .collect();
    let qp_continuous = assemble_method(
        "convex_qp_continuous",
        spec,
        cont_islands,
        &qp_rots,
        Some(naive_e),
    );

    let ctx_5b = DiscreteContext {
        spec,
        origins,
        islands: &islands_5b,
        l_nom_h: &l_nom_h,
        groups: &groups,
        macro_to_island: &macro_to_island,
        load_table: &load_table,
        naive_energy_fj: naive_e,
    };
    let res_5b = realize_qp_discrete_bank(&ctx_5b, "qp_discrete_5bit_mim", &grp_w, bank5);
    let (five_bit_inl_interphase_ppm, five_bit_inl_fixed_l_ppm) =
        evaluate_inl_16_corners_ppm(&ctx_5b, &res_5b.rots, &res_5b.codes, &res_5b.trim_ff, bank5);

    let ctx_8b = DiscreteContext {
        islands: &islands_8b,
        ..ctx_5b
    };
    let res_8b = realize_qp_discrete_bank(&ctx_8b, "qp_discrete_win_s12_8bit_mim", &grp_w, bank8);
    let (win_s12_inl_interphase_ppm, win_s12_inl_fixed_l_ppm) =
        evaluate_inl_16_corners_ppm(&ctx_8b, &res_8b.rots, &res_8b.codes, &res_8b.trim_ff, bank8);

    let dead008_audit_5bit = verify_dead008(spec, origins, &res_5b.method, bank5)?;
    let dead008_audit_8bit = verify_dead008(spec, origins, &res_8b.method, bank8)?;

    Ok(ClockEqualizationReport {
        name: spec.name.clone(),
        island_count: islands_8b.len(),
        qp_kkt,
        naive,
        greedy_rotation,
        qp_continuous,
        qp_discrete_5bit: res_5b.method,
        qp_discrete_win_s12_8bit: res_8b.method,
        five_bit_inl_interphase_ppm,
        five_bit_inl_fixed_l_ppm,
        win_s12_inl_interphase_ppm,
        win_s12_inl_fixed_l_ppm,
        dead008_audit_5bit,
        dead008_audit_8bit,
    })
}
