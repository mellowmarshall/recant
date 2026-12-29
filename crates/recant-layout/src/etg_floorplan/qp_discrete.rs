#![doc = "Genuine QP-guided iterative rounding, single-group exact trim QP, and 2^4 = 16-corner worst-case INL verification."]

use std::collections::BTreeMap;

use crate::spatial_links::TierCoord;

use super::clock_extract::{
    ClockEqualizationMethod, IslandClockMetrics, IslandGeom, assemble_method,
    evaluate_island_physical,
};
use super::qp_kkt::{MimTrimBank, TRIM_REG, quantize_trim_codes, solve_trim_qp_exact};
use super::{EtgError, HypergraphSpec, Result};

pub(super) fn validate_electrical_and_locks(spec: &HypergraphSpec) -> Result<Vec<Vec<usize>>> {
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
    let mut lock_groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (i, m) in spec.macros.iter().enumerate() {
        if m.intrinsic_phase_cap_ff
            .iter()
            .any(|&c| !c.is_finite() || c < 0.0)
        {
            return Err(EtgError::Invalid("intrinsic_phase_cap_ff"));
        }
        if m.fixed_phase_rotation.is_some_and(|r| r >= 4) {
            return Err(EtgError::Invalid("fixed_phase_rotation"));
        }
        lock_groups.entry(m.phase_lock_group).or_default().push(i);
    }
    let groups: Vec<Vec<usize>> = lock_groups.into_values().collect();
    for grp in &groups {
        let mut pinned: Option<u8> = None;
        for &i in grp {
            if let Some(r) = spec.macros[i].fixed_phase_rotation {
                if let Some(prev) = pinned
                    && prev != r
                {
                    return Err(EtgError::Invalid("conflicting_fixed_phase_rotation"));
                }
                pinned = Some(r);
            }
        }
    }
    Ok(groups)
}

pub(super) fn group_fixed_rotation(spec: &HypergraphSpec, grp: &[usize]) -> Option<u8> {
    grp.iter()
        .find_map(|&i| spec.macros[i].fixed_phase_rotation)
}

pub(super) fn greedy_phase_search(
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
        if group_fixed_rotation(spec, grp).is_some() {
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

pub(super) fn one_hot(rots: &[u8]) -> Vec<[f64; 4]> {
    rots.iter()
        .map(|&r| {
            let mut w = [0.0; 4];
            w[usize::from(r % 4)] = 1.0;
            w
        })
        .collect()
}

pub(super) struct DiscreteContext<'a> {
    pub spec: &'a HypergraphSpec,
    pub origins: &'a BTreeMap<String, TierCoord>,
    pub islands: &'a [IslandGeom],
    pub l_nom_h: &'a [f64],
    pub groups: &'a [Vec<usize>],
    pub macro_to_island: &'a [usize],
    pub load_table: &'a [[[f64; 4]; 4]],
    pub naive_energy_fj: f64,
}

pub(super) struct DiscreteBankResult {
    pub method: ClockEqualizationMethod,
    pub rots: Vec<u8>,
    pub codes: Vec<[u16; 4]>,
    pub trim_ff: Vec<[f64; 4]>,
}

fn eval_cont_w(ctx: &DiscreteContext<'_>, grp_w: &[[f64; 4]], bank: MimTrimBank) -> f64 {
    let mut b_isl = vec![[0.0_f64; 4]; ctx.islands.len()];
    for (gi, grp) in ctx.groups.iter().enumerate() {
        for &i in grp {
            let g = ctx.macro_to_island[i];
            for r in 0..4 {
                let wr = grp_w[gi][r];
                if wr != 0.0 {
                    for p in 0..4 {
                        b_isl[g][p] += wr * ctx.load_table[i][r][p];
                    }
                }
            }
        }
    }
    let mut total_obj = 0.0;
    for (idx, isl) in ctx.islands.iter().enumerate() {
        let (u_opt, _) =
            solve_trim_qp_exact(b_isl[idx], bank.max_cap_ff(), isl.u_budget_ff, TRIM_REG);
        let tot = [
            b_isl[idx][0] + u_opt[0],
            b_isl[idx][1] + u_opt[1],
            b_isl[idx][2] + u_opt[2],
            b_isl[idx][3] + u_opt[3],
        ];
        let mean = 0.25 * tot.iter().sum::<f64>();
        total_obj += 0.5 * tot.iter().map(|c| (c - mean).powi(2)).sum::<f64>()
            + 0.5 * TRIM_REG * u_opt.iter().map(|u| u * u).sum::<f64>();
    }
    total_obj
}

fn eval_disc_rot(
    ctx: &DiscreteContext<'_>,
    rots: &[u8],
    bank: MimTrimBank,
) -> (f64, Vec<[u16; 4]>, Vec<[f64; 4]>) {
    let mut b_isl = vec![[0.0_f64; 4]; ctx.islands.len()];
    for (i, &r_u8) in rots.iter().enumerate() {
        let g = ctx.macro_to_island[i];
        let r = usize::from(r_u8);
        for p in 0..4 {
            b_isl[g][p] += ctx.load_table[i][r][p];
        }
    }
    let mut total_obj = 0.0;
    let mut all_codes = Vec::with_capacity(ctx.islands.len());
    let mut all_trim = Vec::with_capacity(ctx.islands.len());
    for (idx, isl) in ctx.islands.iter().enumerate() {
        let (u_exact, _) =
            solve_trim_qp_exact(b_isl[idx], bank.max_cap_ff(), isl.u_budget_ff, TRIM_REG);
        let (codes, trim_ff) = quantize_trim_codes(b_isl[idx], u_exact, bank, isl.u_budget_ff);
        let tot = [
            b_isl[idx][0] + trim_ff[0],
            b_isl[idx][1] + trim_ff[1],
            b_isl[idx][2] + trim_ff[2],
            b_isl[idx][3] + trim_ff[3],
        ];
        let mean = 0.25 * tot.iter().sum::<f64>();
        let mean_b = 0.25 * b_isl[idx].iter().sum::<f64>();
        let shift = mean - mean_b;
        total_obj += 0.25 * tot.iter().map(|c| (c - mean).powi(2)).sum::<f64>()
            + 0.05 * shift * shift
            + TRIM_REG * trim_ff.iter().map(|u| u * u).sum::<f64>();
        all_codes.push(codes);
        all_trim.push(trim_ff);
    }
    (total_obj, all_codes, all_trim)
}

pub(super) fn realize_qp_discrete_bank(
    ctx: &DiscreteContext<'_>,
    label: &str,
    qp_simplex_w: &[[f64; 4]],
    bank: MimTrimBank,
) -> DiscreteBankResult {
    let n_m = ctx.spec.macros.len();
    let mut rots = vec![0_u8; n_m];
    let mut order: Vec<usize> = (0..ctx.groups.len()).collect();
    order.sort_by(|&a, &b| {
        let ma = qp_simplex_w[a].iter().copied().fold(0.0_f64, f64::max);
        let mb = qp_simplex_w[b].iter().copied().fold(0.0_f64, f64::max);
        mb.total_cmp(&ma).then(a.cmp(&b))
    });

    let mut work_w = qp_simplex_w.to_vec();
    for &gi in &order {
        let grp = &ctx.groups[gi];
        let chosen = if let Some(fixed) = group_fixed_rotation(ctx.spec, grp) {
            fixed
        } else {
            let mut ranked = [0_u8, 1, 2, 3];
            ranked.sort_by(|&a, &b| {
                qp_simplex_w[gi][usize::from(b)]
                    .total_cmp(&qp_simplex_w[gi][usize::from(a)])
                    .then(a.cmp(&b))
            });
            let mut best_r = ranked[0];
            let mut best_val = f64::INFINITY;
            for cand in ranked {
                let mut e = [0.0; 4];
                e[usize::from(cand)] = 1.0;
                work_w[gi] = e;
                let val = eval_cont_w(ctx, &work_w, bank);
                if val + 1e-12 < best_val {
                    best_val = val;
                    best_r = cand;
                }
            }
            best_r
        };
        let mut e = [0.0; 4];
        e[usize::from(chosen)] = 1.0;
        work_w[gi] = e;
        for &i in grp {
            rots[i] = chosen;
        }
    }

    let (mut best_obj, mut best_codes, mut best_trim) = eval_disc_rot(ctx, &rots, bank);
    for _pass in 0..3 {
        let mut improved = false;
        for &gi in &order {
            let grp = &ctx.groups[gi];
            if grp
                .iter()
                .any(|&i| ctx.spec.macros[i].fixed_phase_rotation.is_some())
            {
                continue;
            }
            let orig = rots[grp[0]];
            let mut ranked = [0_u8, 1, 2, 3];
            ranked.sort_by(|&a, &b| {
                qp_simplex_w[gi][usize::from(b)]
                    .total_cmp(&qp_simplex_w[gi][usize::from(a)])
                    .then(a.cmp(&b))
            });
            let mut winner = orig;
            for cand in ranked {
                if cand == orig {
                    continue;
                }
                for &i in grp {
                    rots[i] = cand;
                }
                let (obj, codes, trim) = eval_disc_rot(ctx, &rots, bank);
                if obj + 1e-12 < best_obj {
                    best_obj = obj;
                    best_codes = codes;
                    best_trim = trim;
                    winner = cand;
                    improved = true;
                }
            }
            for &i in grp {
                rots[i] = winner;
            }
        }
        if !improved {
            break;
        }
    }

    let w = one_hot(&rots);
    let isl_metrics: Vec<IslandClockMetrics> = ctx
        .islands
        .iter()
        .enumerate()
        .map(|(idx, isl)| {
            evaluate_island_physical(
                ctx.spec,
                isl,
                ctx.origins,
                &w,
                best_trim[idx],
                best_codes[idx],
                bank.q_mim,
                ctx.l_nom_h[idx],
            )
        })
        .collect();
    let method = assemble_method(
        label,
        ctx.spec,
        isl_metrics,
        &rots,
        Some(ctx.naive_energy_fj),
    );
    DiscreteBankResult {
        method,
        rots,
        codes: best_codes,
        trim_ff: best_trim,
    }
}

#[doc = "Exact 2^4 = 16 sign-corner worst-case INL detuning enumeration (interphase spread, fixed-L abs) in ppm."]
pub(super) fn evaluate_inl_16_corners_ppm(
    ctx: &DiscreteContext<'_>,
    rots: &[u8],
    codes: &[[u16; 4]],
    trim_ff: &[[f64; 4]],
    bank: MimTrimBank,
) -> (f64, f64) {
    let w = one_hot(rots);
    let inl_ff = bank.inl_lsb * bank.lsb_ff;
    let mut worst_interphase = 0.0_f64;
    let mut worst_fixed_l = 0.0_f64;
    for (idx, isl) in ctx.islands.iter().enumerate() {
        for mask in 0_u8..16 {
            let mut pert_trim = trim_ff[idx];
            for p in 0..4 {
                if codes[idx][p] > 0 {
                    let sign = if (mask >> p) & 1 == 1 { 1.0 } else { -1.0 };
                    pert_trim[p] = (pert_trim[p] + sign * inl_ff).max(0.0);
                }
            }
            let pm = evaluate_island_physical(
                ctx.spec,
                isl,
                ctx.origins,
                &w,
                pert_trim,
                codes[idx],
                bank.q_mim,
                ctx.l_nom_h[idx],
            );
            worst_interphase = worst_interphase.max(pm.interphase_detuning_ppm);
            worst_fixed_l = worst_fixed_l.max(pm.fixed_l_abs_detuning_ppm);
        }
    }
    (worst_interphase, worst_fixed_l)
}
