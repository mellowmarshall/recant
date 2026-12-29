#![doc = "Joint convex QP resonant power-clock capacitance equalization solver comparing naive, greedy, 5-bit, and WIN-S12 8-bit discrete MIM realizations."]

use std::collections::BTreeMap;

use crate::spatial_links::TierCoord;

use super::clock_extract::{
    ClockEqualizationMethod, Dead008Audit, IslandClockMetrics, assemble_method, build_island_geoms,
    evaluate_island_physical, macro_port_wire_rc, verify_dead008,
};
use super::grid_eval::verify_placement;
use super::qp_discrete::{
    DiscreteContext, evaluate_inl_worst_detuning_ppm, one_hot, realize_discrete_bank,
};
use super::qp_kkt::{MimTrimBank, TRIM_REG, project_simplex_4, solve_trim_qp_exact};
use super::{EtgError, HypergraphSpec, Result};

const SIMPLEX_REL_REG: f64 = 1e-4;

#[doc = "Full Convex QP power-clock equalization benchmark report."]
#[derive(Clone, Debug, PartialEq)]
pub struct ClockEqualizationReport {
    #[doc = "Benchmark name."]
    pub name: String,
    #[doc = "Number of resonant clock islands."]
    pub island_count: usize,
    #[doc = "Exact joint (w, u) KKT stationarity/feasibility residual of the continuous convex QP."]
    pub qp_kkt_residual: f64,
    #[doc = "Baseline naive unrotated placement with zero trim."]
    pub naive: ClockEqualizationMethod,
    #[doc = "Classical greedy sequential phase rotation baseline."]
    pub greedy_rotation: ClockEqualizationMethod,
    #[doc = "Continuous strongly-polynomial convex QP optimum."]
    pub qp_continuous: ClockEqualizationMethod,
    #[doc = "Discrete QP-guided phase rotation + 5-bit MIM trim bank."]
    pub qp_discrete_5bit: ClockEqualizationMethod,
    #[doc = "Discrete QP-guided phase rotation + real-PEX WIN-S12 8-bit MIM trim bank (0.10007 pF LSB)."]
    pub qp_discrete_win_s12_8bit: ClockEqualizationMethod,
    #[doc = "Worst-case resonant detuning (ppm) of WIN-S12 8-bit trim under measured 0.230 LSB INL."]
    pub win_s12_inl_worst_detuning_ppm: f64,
    #[doc = "DEAD-008 physical coordinate coupling and budget verification proof."]
    pub dead008_audit: Dead008Audit,
}

fn validate_electrical(spec: &HypergraphSpec) -> Result<()> {
    let electrical = [
        spec.clock_freq_hz,
        spec.vdd_v,
        spec.tank_q,
        spec.c_ballast_per_phase_ff,
        spec.r_switch_ohm,
        spec.wire_r_ohm_per_um,
        spec.max_trim_area_um2_per_island,
        spec.mim_cap_density_ff_per_um2,
        spec.max_trim_power_uw_per_island,
    ];
    if electrical.iter().any(|v| !v.is_finite() || *v <= 0.0)
        || !spec.wire_cap_ff_per_um.is_finite()
        || spec.wire_cap_ff_per_um < 0.0
    {
        return Err(EtgError::Invalid("clock_electrical_spec"));
    }
    if spec.wire_cap_ff_per_um <= 0.0 {
        return Err(EtgError::Dead008Violation(
            "zero wire_cap_ff_per_um disables physical coordinate RC coupling",
        ));
    }
    Ok(())
}

fn greedy_phase_search(
    spec: &HypergraphSpec,
    groups: &[Vec<usize>],
    macro_to_island: &[usize],
    load_table: &[[[f64; 4]; 4]],
    island_count: usize,
    naive_rots: &[u8],
) -> Vec<u8> {
    let mut greedy_rots = naive_rots.to_vec();
    let mut cur_isl_load = vec![[0.0_f64; 4]; island_count];
    for (i, &r_u8) in greedy_rots.iter().enumerate() {
        let g = macro_to_island[i];
        let r = usize::from(r_u8);
        for p in 0..4 {
            cur_isl_load[g][p] += load_table[i][r][p];
        }
    }
    for grp in groups {
        if grp
            .iter()
            .any(|&i| spec.macros[i].fixed_phase_rotation.is_some())
        {
            continue;
        }
        let mut best_r = greedy_rots[grp[0]];
        let mut best_v = f64::INFINITY;
        for cand_r in 0..4_u8 {
            let mut trial = cur_isl_load.clone();
            for &i in grp {
                let g = macro_to_island[i];
                let old_r = usize::from(greedy_rots[i]);
                for p in 0..4 {
                    trial[g][p] += load_table[i][usize::from(cand_r)][p] - load_table[i][old_r][p];
                }
            }
            let v: f64 = trial
                .iter()
                .map(|c| {
                    let mean = 0.25 * c.iter().sum::<f64>();
                    0.25 * c.iter().map(|x| (x - mean).powi(2)).sum::<f64>()
                })
                .sum();
            if v < best_v {
                best_v = v;
                best_r = cand_r;
            }
        }
        for &i in grp {
            let g = macro_to_island[i];
            let old_r = usize::from(greedy_rots[i]);
            for p in 0..4 {
                cur_isl_load[g][p] +=
                    load_table[i][usize::from(best_r)][p] - load_table[i][old_r][p];
            }
            greedy_rots[i] = best_r;
        }
    }
    greedy_rots
}

#[doc = "Solve exact continuous convex QP + discrete 5-bit and WIN-S12 8-bit MIM equalization and run DEAD-008 verification."]
pub fn solve_resonant_clock_qp(
    spec: &HypergraphSpec,
    origins: &BTreeMap<String, TierCoord>,
) -> Result<ClockEqualizationReport> {
    verify_placement(spec, origins)?;
    validate_electrical(spec)?;
    let bank8 = MimTrimBank::win_s12_8bit();
    let islands = build_island_geoms(spec, origins, bank8.q_mim)?;
    let n_m = spec.macros.len();

    let naive_rots: Vec<u8> = spec
        .macros
        .iter()
        .map(|m| m.fixed_phase_rotation.unwrap_or(0) % 4)
        .collect();
    let naive_w = one_hot(&naive_rots);
    let naive_islands: Vec<IslandClockMetrics> = islands
        .iter()
        .map(|isl| {
            evaluate_island_physical(spec, isl, origins, &naive_w, [0.0; 4], [0; 4], bank8.q_mim)
        })
        .collect();
    let naive = assemble_method("naive_unrotated", spec, naive_islands, &naive_rots, None);
    let naive_e = naive.total_energy_fj;

    let mut lock_groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (i, m) in spec.macros.iter().enumerate() {
        lock_groups.entry(m.phase_lock_group).or_default().push(i);
    }
    let groups: Vec<Vec<usize>> = lock_groups.into_values().collect();
    let mut macro_to_island = vec![0_usize; n_m];
    for (g_idx, isl) in islands.iter().enumerate() {
        for &m_idx in &isl.macro_indices {
            macro_to_island[m_idx] = g_idx;
        }
    }

    let mut load_table = vec![[[0.0_f64; 4]; 4]; n_m];
    for (i, m) in spec.macros.iter().enumerate() {
        let isl = &islands[macro_to_island[i]];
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
        islands.len(),
        &naive_rots,
    );
    let greedy_w = one_hot(&greedy_rots);
    let greedy_islands: Vec<IslandClockMetrics> = islands
        .iter()
        .map(|isl| {
            evaluate_island_physical(spec, isl, origins, &greedy_w, [0.0; 4], [0; 4], bank8.q_mim)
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
    let u_cap_cont = bank8.max_cap_ff();

    let mut grp_w: Vec<[f64; 4]> = groups
        .iter()
        .map(|grp| {
            if let Some(fixed) = spec.macros[grp[0]].fixed_phase_rotation {
                let mut w = [0.0; 4];
                w[usize::from(fixed % 4)] = 1.0;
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
    let group_regs = vec![uniform_reg; groups.len()];
    let phi_and_grad = |w_vec: &[[f64; 4]]| -> (f64, Vec<[f64; 4]>, Vec<[f64; 4]>, f64) {
        let mut b = vec![[0.0_f64; 4]; islands.len()];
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
        let mut u_vec = vec![[0.0_f64; 4]; islands.len()];
        let mut obj = 0.0_f64;
        let mut u_kkt = 0.0_f64;
        for (isl_idx, isl) in islands.iter().enumerate() {
            let (u_opt, res) =
                solve_trim_qp_exact(b[isl_idx], u_cap_cont, isl.u_budget_ff, TRIM_REG);
            u_vec[isl_idx] = u_opt;
            u_kkt = u_kkt.max(res);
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
            let reg_g = group_regs[gi];
            obj += 0.5 * reg_g * w_vec[gi].iter().map(|x| x * x).sum::<f64>();
            if grp
                .iter()
                .any(|&i| spec.macros[i].fixed_phase_rotation.is_some())
            {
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
                g_vec[gi][r] += reg_g * w_vec[gi][r];
            }
        }
        (obj, g_vec, u_vec, u_kkt)
    };

    let (mut cur_obj, mut cur_g, mut u_cont, mut u_kkt_res) = phi_and_grad(&grp_w);
    let step_safe = 1.0 / (total_f_sq + uniform_reg).max(1.0);
    let mut alpha_bb = step_safe;
    let mut history = [cur_obj; 8];
    for iter in 0..800 {
        let mut w_kkt = 0.0_f64;
        for (gi, grp) in groups.iter().enumerate() {
            if grp
                .iter()
                .any(|&i| spec.macros[i].fixed_phase_rotation.is_some())
            {
                continue;
            }
            let min_g = cur_g[gi].iter().copied().fold(f64::INFINITY, f64::min);
            let scale_g = cur_g[gi].iter().map(|x| x.abs()).fold(1.0_f64, f64::max);
            let gap: f64 = (0..4).map(|r| grp_w[gi][r] * (cur_g[gi][r] - min_g)).sum();
            w_kkt = w_kkt.max(gap / scale_g);
        }
        if w_kkt < 1e-11 {
            break;
        }
        let ref_obj = history.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let mut step = alpha_bb;
        let mut accepted = None;
        for _ in 0..60 {
            let mut trial_w = grp_w.clone();
            let mut dir_dot = 0.0_f64;
            for (gi, grp) in groups.iter().enumerate() {
                if grp
                    .iter()
                    .any(|&i| spec.macros[i].fixed_phase_rotation.is_some())
                {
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
            let (next_obj, next_g, next_u, next_ukkt) = phi_and_grad(&trial_w);
            if next_obj <= ref_obj + 1e-4 * dir_dot + 1e-14 * ref_obj.abs().max(1.0) {
                accepted = Some((trial_w, next_obj, next_g, next_u, next_ukkt));
                break;
            }
            step *= 0.5;
        }
        let Some((next_w, next_obj, next_g, next_u, next_ukkt)) = accepted else {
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
        u_kkt_res = next_ukkt;
        history[(iter + 1) % history.len()] = cur_obj;
    }

    let mut cont_w = vec![[0.0_f64; 4]; n_m];
    let mut qp_rots = naive_rots.clone();
    for (gi, grp) in groups.iter().enumerate() {
        let best_r = (0..4)
            .max_by(|&a, &b| grp_w[gi][a].total_cmp(&grp_w[gi][b]))
            .unwrap() as u8;
        for &i in grp {
            cont_w[i] = grp_w[gi];
            qp_rots[i] = spec.macros[i].fixed_phase_rotation.unwrap_or(best_r) % 4;
        }
    }
    let mut max_kkt_res = u_kkt_res;
    for (gi, grp) in groups.iter().enumerate() {
        if grp
            .iter()
            .any(|&i| spec.macros[i].fixed_phase_rotation.is_some())
        {
            continue;
        }
        let min_g = cur_g[gi].iter().copied().fold(f64::INFINITY, f64::min);
        let scale_g = cur_g[gi].iter().map(|x| x.abs()).fold(1.0_f64, f64::max);
        let gap: f64 = (0..4).map(|r| grp_w[gi][r] * (cur_g[gi][r] - min_g)).sum();
        max_kkt_res = max_kkt_res.max(gap / scale_g);
    }

    let cont_islands: Vec<IslandClockMetrics> = islands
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

    let ctx = DiscreteContext {
        spec,
        origins,
        islands: &islands,
        groups: &groups,
        macro_to_island: &macro_to_island,
        load_table: &load_table,
        greedy_rots: &greedy_rots,
        naive_energy_fj: naive_e,
    };
    let res_5b = realize_discrete_bank(&ctx, "qp_discrete_5bit_mim", &qp_rots, bank5);
    let res_8b = realize_discrete_bank(&ctx, "qp_discrete_win_s12_8bit_mim", &qp_rots, bank8);
    let win_s12_inl_worst_detuning_ppm = evaluate_inl_worst_detuning_ppm(
        &ctx,
        &res_8b.method,
        &res_8b.rots,
        &res_8b.codes,
        &res_8b.trim_ff,
        bank8,
    );
    let dead008_audit = verify_dead008(spec, origins, &res_8b.method, bank8)?;

    Ok(ClockEqualizationReport {
        name: spec.name.clone(),
        island_count: islands.len(),
        qp_kkt_residual: max_kkt_res,
        naive,
        greedy_rotation,
        qp_continuous,
        qp_discrete_5bit: res_5b.method,
        qp_discrete_win_s12_8bit: res_8b.method,
        win_s12_inl_worst_detuning_ppm,
        dead008_audit,
    })
}
