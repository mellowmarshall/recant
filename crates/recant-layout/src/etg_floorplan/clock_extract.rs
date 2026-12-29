#![doc = "Coordinate-coupled 4-phase clock wire RC extraction, resonant tank physics, and DEAD-008 verification audit."]

use std::collections::BTreeMap;
use std::f64::consts::PI;

use crate::spatial_links::TierCoord;

use super::qp_kkt::MimTrimBank;
use super::{EtgError, HypergraphSpec, Result};

const SPINE_PITCH_UM: f64 = 2.0;

#[doc = "Per-island physical capacitance breakdown and resonant tank metrics for one equalization scheme."]
#[derive(Clone, Debug, PartialEq)]
pub struct IslandClockMetrics {
    #[doc = "Island group identifier."]
    pub island_group: usize,
    #[doc = "Summed macro intrinsic device capacitance on phi0..phi3 in fF."]
    pub c_dev_ff: [f64; 4],
    #[doc = "Coordinate-extracted physical clock wire capacitance on phi0..phi3 in fF."]
    pub c_wire_ff: [f64; 4],
    #[doc = "Allocated MIM trim capacitance on phi0..phi3 in fF."]
    pub c_trim_ff: [f64; 4],
    #[doc = "Discrete MIM trim codes (0 when continuous or untrimmed)."]
    pub trim_codes: [u16; 4],
    #[doc = "Total effective phase capacitance (ballast + dev + wire + trim) on phi0..phi3 in fF."]
    pub c_total_ff: [f64; 4],
    #[doc = "Active logic+wire+trim capacitance (excluding fixed ballast) on phi0..phi3 in fF."]
    pub c_active_ff: [f64; 4],
    #[doc = "Population variance of total phase capacitance in fF^2."]
    pub variance_ff2: f64,
    #[doc = "Worst-case peak-to-peak active phase imbalance 100*(max-min)/mean in percent."]
    pub active_imbalance_pct: f64,
    #[doc = "Total tank phase imbalance 100*(max-min)/mean in percent."]
    pub total_imbalance_pct: f64,
    #[doc = "Worst-case resonant frequency detuning max |f_p - f_clk| / f_clk in ppm."]
    pub detuning_ppm: f64,
    #[doc = "Inter-phase distributed wire Elmore skew across phi0..phi3 in ps."]
    pub elmore_skew_ps: f64,
    #[doc = "Total adiabatic resonant cycle energy dissipation (coil + wire + detuning + MIM) in fJ."]
    pub energy_fj: f64,
    #[doc = "MIM trim area consumed in um^2."]
    pub trim_area_um2: f64,
    #[doc = "MIM trim reactive power dissipated in uW."]
    pub trim_power_uw: f64,
}

#[doc = "Aggregate multi-island physical equalization metrics for one candidate method."]
#[derive(Clone, Debug, PartialEq)]
pub struct ClockEqualizationMethod {
    #[doc = "Method identifier."]
    pub method: String,
    #[doc = "Per-island physical metrics extracted from placed coordinates."]
    pub islands: Vec<IslandClockMetrics>,
    #[doc = "Summed phase capacitance variance across all islands in fF^2."]
    pub total_variance_ff2: f64,
    #[doc = "Worst active phase imbalance across islands in percent."]
    pub worst_active_imbalance_pct: f64,
    #[doc = "Worst total tank phase imbalance across islands in percent."]
    pub worst_total_imbalance_pct: f64,
    #[doc = "Worst resonant frequency detuning across islands in ppm."]
    pub worst_detuning_ppm: f64,
    #[doc = "Worst inter-phase Elmore skew across islands in ps."]
    pub worst_elmore_skew_ps: f64,
    #[doc = "Total resonant power-clock dissipation across islands in fJ/cycle."]
    pub total_energy_fj: f64,
    #[doc = "Energy penalty relative to naive unrotated placement in percent (negative means net energy savings)."]
    pub energy_penalty_vs_naive_pct: f64,
    #[doc = "Per-macro physical phase rotation assignments (0..=3)."]
    pub macro_rotations: BTreeMap<String, u8>,
}

#[doc = "DEAD-008 physical coordinate verification audit proof."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dead008Audit {
    #[doc = "True iff all reported phase caps match fresh extraction from placed coordinates."]
    pub reextraction_exact: bool,
    #[doc = "Measured change in wire capacitance (fF) under a 10 um coordinate perturbation."]
    pub coord_sensitivity_ff: f64,
    #[doc = "True iff coordinate perturbation strictly alters extracted wire capacitance."]
    pub coordinate_coupled: bool,
    #[doc = "True iff all per-island area and reactive power budgets hold strictly."]
    pub budgets_satisfied: bool,
}

pub(super) struct IslandGeom {
    pub island_group: usize,
    pub macro_indices: Vec<usize>,
    pub x_max: f64,
    pub y_root: f64,
    pub u_budget_ff: f64,
}

pub(super) fn build_island_geoms(
    spec: &HypergraphSpec,
    origins: &BTreeMap<String, TierCoord>,
    q_mim: f64,
) -> Result<Vec<IslandGeom>> {
    let mut grouped: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (i, m) in spec.macros.iter().enumerate() {
        grouped.entry(m.island_group).or_default().push(i);
    }
    let area_cap_ff = spec.max_trim_area_um2_per_island * spec.mim_cap_density_ff_per_um2;
    let reactive_w_per_ff =
        (PI / (4.0 * q_mim)) * spec.clock_freq_hz * spec.vdd_v * spec.vdd_v * 1e-15;
    let power_cap_ff = if reactive_w_per_ff > 0.0 {
        (spec.max_trim_power_uw_per_island * 1e-6) / reactive_w_per_ff
    } else {
        area_cap_ff
    };
    let u_budget_ff = area_cap_ff.min(power_cap_ff);
    let mut out = Vec::with_capacity(grouped.len());
    for (island_group, macro_indices) in grouped {
        let mut x_max = 0.0_f64;
        let mut y_min = f64::INFINITY;
        let mut y_max = f64::NEG_INFINITY;
        for &i in &macro_indices {
            let o = origins
                .get(&spec.macros[i].id)
                .ok_or(EtgError::InvalidPlacement)?;
            x_max = x_max.max(o.x_um + spec.macros[i].width_um);
            y_min = y_min.min(o.y_um);
            y_max = y_max.max(o.y_um + spec.macros[i].height_um);
        }
        out.push(IslandGeom {
            island_group,
            macro_indices,
            x_max,
            y_root: 0.5 * (y_min + y_max),
            u_budget_ff,
        });
    }
    Ok(out)
}

pub(super) fn macro_port_wire_rc(
    spec: &HypergraphSpec,
    island: &IslandGeom,
    macro_idx: usize,
    origin: TierCoord,
    rotation: usize,
) -> ([f64; 4], [f64; 4], [f64; 4]) {
    let m = &spec.macros[macro_idx];
    let n_isl = island.macro_indices.len().max(1) as f64;
    let (mut dev, mut wire_c, mut wire_r) = ([0.0; 4], [0.0; 4], [0.0; 4]);
    for local_p in 0..4 {
        let phi = (local_p + rotation) % 4;
        let px = origin.x_um + ((local_p as f64 + 0.5) / 4.0) * m.width_um;
        let py = origin.y_um + ((local_p as f64 + 0.5) / 4.0) * m.height_um;
        let spine_x = island.x_max + ((phi + 1) as f64) * SPINE_PITCH_UM;
        let len_um = (spine_x - px).abs() + (py - island.y_root).abs() / n_isl;
        dev[phi] += m.intrinsic_phase_cap_ff[local_p];
        wire_c[phi] += len_um * spec.wire_cap_ff_per_um;
        wire_r[phi] += len_um * spec.wire_r_ohm_per_um;
    }
    (dev, wire_c, wire_r)
}

pub(super) fn evaluate_island_physical(
    spec: &HypergraphSpec,
    island: &IslandGeom,
    origins: &BTreeMap<String, TierCoord>,
    weights: &[[f64; 4]],
    trim_ff: [f64; 4],
    trim_codes: [u16; 4],
    q_mim: f64,
) -> IslandClockMetrics {
    let (mut c_dev, mut c_wire, mut max_elmore_ps) = ([0.0; 4], [0.0; 4], [0.0_f64; 4]);
    for &i in &island.macro_indices {
        let o = origins[&spec.macros[i].id];
        let (mut dev_i, mut wc_i, mut wr_i) = ([0.0; 4], [0.0; 4], [0.0; 4]);
        for (r, &wr) in weights[i].iter().enumerate() {
            if wr <= 0.0 {
                continue;
            }
            let (d, wc, res) = macro_port_wire_rc(spec, island, i, o, r);
            for p in 0..4 {
                dev_i[p] += wr * d[p];
                wc_i[p] += wr * wc[p];
                wr_i[p] += wr * res[p];
            }
        }
        for p in 0..4 {
            c_dev[p] += dev_i[p];
            c_wire[p] += wc_i[p];
            let tau_ps = wr_i[p] * (0.5 * wc_i[p] + dev_i[p]) * 1e-3;
            max_elmore_ps[p] = max_elmore_ps[p].max(tau_ps);
        }
    }
    let (mut c_active, mut c_total) = ([0.0; 4], [0.0; 4]);
    for p in 0..4 {
        c_active[p] = c_dev[p] + c_wire[p] + trim_ff[p];
        c_total[p] = spec.c_ballast_per_phase_ff + c_active[p];
    }
    let mean_tot = 0.25 * c_total.iter().sum::<f64>();
    let mean_act = 0.25 * c_active.iter().sum::<f64>();
    let var = 0.25 * c_total.iter().map(|c| (c - mean_tot).powi(2)).sum::<f64>();
    let min_act = c_active.iter().copied().fold(f64::INFINITY, f64::min);
    let max_act = c_active.iter().copied().fold(0.0_f64, f64::max);
    let min_tot = c_total.iter().copied().fold(f64::INFINITY, f64::min);
    let max_tot = c_total.iter().copied().fold(0.0_f64, f64::max);
    let active_imbalance_pct = if mean_act > 1e-12 {
        100.0 * (max_act - min_act) / mean_act
    } else {
        0.0
    };
    let total_imbalance_pct = if mean_tot > 1e-12 {
        100.0 * (max_tot - min_tot) / mean_tot
    } else {
        0.0
    };

    let c_nom_f = mean_tot * 1e-15;
    let omega = 2.0 * PI * spec.clock_freq_hz;
    let l_tank = 1.0 / (omega * omega * c_nom_f);
    let r_coil = (l_tank / c_nom_f).sqrt() / spec.tank_q;
    let vdd2 = spec.vdd_v * spec.vdd_v;
    let mut max_detune = 0.0_f64;
    let mut energy_j = 0.0_f64;
    for p in 0..4 {
        let ct = c_total[p] * 1e-15;
        let f_p = 1.0 / (2.0 * PI * (l_tank * ct).sqrt());
        let df = (f_p - spec.clock_freq_hz).abs() / spec.clock_freq_hz;
        max_detune = max_detune.max(df);
        let e_coil = 0.5 * PI * PI * spec.clock_freq_hz * r_coil * ct * ct * vdd2;
        let e_wire = 0.5
            * PI
            * PI
            * spec.clock_freq_hz
            * (spec.r_switch_ohm * 0.25)
            * ((0.5 * c_wire[p] + c_dev[p]) * 1e-15).powi(2)
            * vdd2;
        let dv = 0.5 * spec.vdd_v * (PI * df).min(0.5 * PI).sin();
        let e_det = ct * dv * dv;
        let e_mim = (PI / (4.0 * q_mim)) * (trim_ff[p] * 1e-15) * vdd2;
        energy_j += e_coil + e_wire + e_det + e_mim;
    }
    let min_tau = max_elmore_ps.iter().copied().fold(f64::INFINITY, f64::min);
    let max_tau = max_elmore_ps.iter().copied().fold(0.0_f64, f64::max);
    let trim_sum: f64 = trim_ff.iter().sum();

    IslandClockMetrics {
        island_group: island.island_group,
        c_dev_ff: c_dev,
        c_wire_ff: c_wire,
        c_trim_ff: trim_ff,
        trim_codes,
        c_total_ff: c_total,
        c_active_ff: c_active,
        variance_ff2: var,
        active_imbalance_pct,
        total_imbalance_pct,
        detuning_ppm: max_detune * 1e6,
        elmore_skew_ps: (max_tau - min_tau).max(0.0),
        energy_fj: energy_j * 1e15,
        trim_area_um2: trim_sum / spec.mim_cap_density_ff_per_um2,
        trim_power_uw: (PI / (4.0 * q_mim)) * spec.clock_freq_hz * vdd2 * (trim_sum * 1e-15) * 1e6,
    }
}

pub(super) fn assemble_method(
    method: &str,
    spec: &HypergraphSpec,
    islands: Vec<IslandClockMetrics>,
    rotations: &[u8],
    naive_energy_fj: Option<f64>,
) -> ClockEqualizationMethod {
    let total_energy_fj: f64 = islands.iter().map(|x| x.energy_fj).sum();
    ClockEqualizationMethod {
        method: method.to_string(),
        total_variance_ff2: islands.iter().map(|x| x.variance_ff2).sum(),
        worst_active_imbalance_pct: islands
            .iter()
            .map(|x| x.active_imbalance_pct)
            .fold(0.0_f64, f64::max),
        worst_total_imbalance_pct: islands
            .iter()
            .map(|x| x.total_imbalance_pct)
            .fold(0.0_f64, f64::max),
        worst_detuning_ppm: islands
            .iter()
            .map(|x| x.detuning_ppm)
            .fold(0.0_f64, f64::max),
        worst_elmore_skew_ps: islands
            .iter()
            .map(|x| x.elmore_skew_ps)
            .fold(0.0_f64, f64::max),
        total_energy_fj,
        energy_penalty_vs_naive_pct: match naive_energy_fj {
            Some(base) if base > 1e-12 => 100.0 * (total_energy_fj / base - 1.0),
            _ => 0.0,
        },
        macro_rotations: spec
            .macros
            .iter()
            .enumerate()
            .map(|(i, m)| (m.id.clone(), rotations[i]))
            .collect(),
        islands,
    }
}

#[doc = "DEAD-008 audit: re-extract phase loads from placed coordinates and verify strict coordinate-wire RC coupling."]
pub fn verify_dead008(
    spec: &HypergraphSpec,
    origins: &BTreeMap<String, TierCoord>,
    method: &ClockEqualizationMethod,
    bank: MimTrimBank,
) -> Result<Dead008Audit> {
    let islands = build_island_geoms(spec, origins, bank.q_mim)?;
    let weights: Vec<[f64; 4]> = spec
        .macros
        .iter()
        .map(|m| {
            let mut w = [0.0; 4];
            let r = method.macro_rotations.get(&m.id).copied().unwrap_or(0);
            w[usize::from(r % 4)] = 1.0;
            w
        })
        .collect();
    let mut reextraction_exact = islands.len() == method.islands.len();
    let mut budgets_satisfied = true;
    for (isl, reported) in islands.iter().zip(&method.islands) {
        let trim_ff = [
            f64::from(reported.trim_codes[0]) * bank.lsb_ff,
            f64::from(reported.trim_codes[1]) * bank.lsb_ff,
            f64::from(reported.trim_codes[2]) * bank.lsb_ff,
            f64::from(reported.trim_codes[3]) * bank.lsb_ff,
        ];
        let fresh = evaluate_island_physical(
            spec,
            isl,
            origins,
            &weights,
            trim_ff,
            reported.trim_codes,
            bank.q_mim,
        );
        for p in 0..4 {
            if (fresh.c_total_ff[p] - reported.c_total_ff[p]).abs() > 1e-6
                || (fresh.c_wire_ff[p] - reported.c_wire_ff[p]).abs() > 1e-6
            {
                reextraction_exact = false;
            }
        }
        if fresh.trim_area_um2 > spec.max_trim_area_um2_per_island + 1e-6
            || fresh.trim_power_uw > spec.max_trim_power_uw_per_island + 1e-6
        {
            budgets_satisfied = false;
        }
    }

    let mut perturbed = origins.clone();
    if let Some(first) = spec.macros.first()
        && let Some(coord) = perturbed.get_mut(&first.id)
    {
        coord.x_um += 10.0;
    }
    let pert_islands = build_island_geoms(spec, &perturbed, bank.q_mim)?;
    let pert_fresh = evaluate_island_physical(
        spec,
        &pert_islands[0],
        &perturbed,
        &weights,
        [0.0; 4],
        [0; 4],
        bank.q_mim,
    );
    let orig_wire_sum: f64 = method.islands[0].c_wire_ff.iter().sum();
    let pert_wire_sum: f64 = pert_fresh.c_wire_ff.iter().sum();
    let coord_sensitivity_ff = (pert_wire_sum - orig_wire_sum).abs();
    let coordinate_coupled = coord_sensitivity_ff > 1e-6 && orig_wire_sum > 1e-6;
    if !reextraction_exact || !coordinate_coupled || !budgets_satisfied {
        return Err(EtgError::Dead008Violation(
            "physical coordinate extraction or budget invariant failed",
        ));
    }
    Ok(Dead008Audit {
        reextraction_exact,
        coord_sensitivity_ff,
        coordinate_coupled,
        budgets_satisfied,
    })
}
