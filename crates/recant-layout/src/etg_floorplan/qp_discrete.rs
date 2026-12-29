#![doc = "QP-guided discrete phase-rotation refinement, 5-bit and WIN-S12 8-bit MIM trim realization, and INL corner verification."]

use std::collections::BTreeMap;

use crate::spatial_links::TierCoord;

use super::HypergraphSpec;
use super::clock_extract::{
    ClockEqualizationMethod, IslandClockMetrics, IslandGeom, assemble_method,
    evaluate_island_physical,
};
use super::qp_kkt::{MimTrimBank, TRIM_REG, quantize_trim_codes, solve_trim_qp_exact};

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
    pub groups: &'a [Vec<usize>],
    pub macro_to_island: &'a [usize],
    pub load_table: &'a [[[f64; 4]; 4]],
    pub greedy_rots: &'a [u8],
    pub naive_energy_fj: f64,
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
        total_obj += 0.25 * tot.iter().map(|c| (c - mean).powi(2)).sum::<f64>()
            + TRIM_REG * trim_ff.iter().map(|u| u * u).sum::<f64>();
        all_codes.push(codes);
        all_trim.push(trim_ff);
    }
    (total_obj, all_codes, all_trim)
}

pub(super) struct DiscreteBankResult {
    pub method: ClockEqualizationMethod,
    pub rots: Vec<u8>,
    pub codes: Vec<[u16; 4]>,
    pub trim_ff: Vec<[f64; 4]>,
}

pub(super) fn realize_discrete_bank(
    ctx: &DiscreteContext<'_>,
    label: &str,
    seed_rots: &[u8],
    bank: MimTrimBank,
) -> DiscreteBankResult {
    let mut rots = seed_rots.to_vec();
    let (mut best_obj, mut best_codes, mut best_trim) = eval_disc_rot(ctx, &rots, bank);
    let greedy_eval = eval_disc_rot(ctx, ctx.greedy_rots, bank);
    if greedy_eval.0 < best_obj {
        rots = ctx.greedy_rots.to_vec();
        best_obj = greedy_eval.0;
        best_codes = greedy_eval.1;
        best_trim = greedy_eval.2;
    }
    for _ in 0..3 {
        let mut improved = false;
        for grp in ctx.groups {
            if grp
                .iter()
                .any(|&i| ctx.spec.macros[i].fixed_phase_rotation.is_some())
            {
                continue;
            }
            let orig = rots[grp[0]];
            let mut winner = orig;
            for cand in 0..4_u8 {
                if cand == orig {
                    continue;
                }
                for &i in grp {
                    rots[i] = cand;
                }
                let (obj, codes, trim) = eval_disc_rot(ctx, &rots, bank);
                if obj + 1e-9 < best_obj {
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

pub(super) fn evaluate_inl_worst_detuning_ppm(
    ctx: &DiscreteContext<'_>,
    method: &ClockEqualizationMethod,
    rots: &[u8],
    codes: &[[u16; 4]],
    trim_ff: &[[f64; 4]],
    bank: MimTrimBank,
) -> f64 {
    let w = one_hot(rots);
    let inl_ff = bank.inl_lsb * bank.lsb_ff;
    let mut worst_ppm = 0.0_f64;
    for (idx, isl) in ctx.islands.iter().enumerate() {
        let m = &method.islands[idx];
        let max_p = (0..4)
            .max_by(|&a, &b| m.c_total_ff[a].total_cmp(&m.c_total_ff[b]))
            .unwrap();
        let min_p = (0..4)
            .min_by(|&a, &b| m.c_total_ff[a].total_cmp(&m.c_total_ff[b]))
            .unwrap();
        let mut pert_trim = trim_ff[idx];
        if codes[idx][max_p] > 0 {
            pert_trim[max_p] += inl_ff;
        }
        if codes[idx][min_p] > 0 {
            pert_trim[min_p] = (pert_trim[min_p] - inl_ff).max(0.0);
        }
        let pm = evaluate_island_physical(
            ctx.spec,
            isl,
            ctx.origins,
            &w,
            pert_trim,
            codes[idx],
            bank.q_mim,
        );
        worst_ppm = worst_ppm.max(pm.detuning_ppm);
    }
    worst_ppm
}
