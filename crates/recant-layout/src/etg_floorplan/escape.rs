#![doc = "Analytical/geometric 3D TSV and photonic WDM escape vs local WIN-S10/WIN-S02 reversible copy-gate trade-offs with equal receiver sink loads."]

use crate::drc_budget::ParasiticModel;
use crate::rules::Rules;
use crate::spatial_links::SpatialLinkRules;

use super::hull::{Point2D, hull_perimeter};
use super::{EtgError, Result, SiliconBenchmarks};

#[doc = "Reversible copy-gate technology corner parameterized from Recant silicon PEX benchmarks."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyGateTech {
    #[doc = "WIN-S10 negative-trough (-150 mV) reversible XOR/copy handoff."]
    NegativeTroughWinS10,
    #[doc = "WIN-S02 standard 0 V-trough PEX XOR2 copy gate."]
    ZeroVoltTroughWinS02,
}

impl CopyGateTech {
    #[doc = "Configured energy dissipation per copy operation in femtojoules."]
    pub const fn energy_fj_per_op(self, si: &SiliconBenchmarks) -> f64 {
        match self {
            Self::NegativeTroughWinS10 => si.win_s10_copy_fj_per_op,
            Self::ZeroVoltTroughWinS02 => si.win_s02_copy_fj_per_op,
        }
    }

    #[doc = "Configured adiabatic charge-recovery fraction."]
    pub const fn recovery_fraction(self, si: &SiliconBenchmarks) -> f64 {
        match self {
            Self::NegativeTroughWinS10 => si.win_s10_recovery,
            Self::ZeroVoltTroughWinS02 => 0.983,
        }
    }
}

#[doc = "Routing realization option evaluated for a k >= 3 multi-way hyperedge."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EscapeMode {
    #[doc = "Direct planar M5/M6 synchronous electrical fan-out."]
    PlanarSyncWire,
    #[doc = "Local reversible copy-gate fan-out tree at net centroid (0% ETG planar wire savings)."]
    LocalCopyGate,
    #[doc = "Analytical 2-tier 3D Cu-Cu hybrid-bond TSV folding bound."]
    HybridBond3dTsv,
    #[doc = "Analytical shared silicon-photonic WDM bus waveguide bound."]
    PhotonicWdmEscape,
}

impl EscapeMode {
    #[doc = "Short canonical identifier."]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PlanarSyncWire => "planar_sync_wire",
            Self::LocalCopyGate => "local_copy_gate",
            Self::HybridBond3dTsv => "hybrid_bond_3d_tsv",
            Self::PhotonicWdmEscape => "photonic_wdm_escape",
        }
    }
}

#[doc = "Electrical context passed into the analytical escape trade-off model using actual spec Vdd and wire RC."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EscapeContext {
    #[doc = "Operating supply rail Vdd in volts."]
    pub vdd_v: f64,
    #[doc = "Interconnect capacitance per micrometre in fF/um."]
    pub wire_cap_ff_per_um: f64,
    #[doc = "Interconnect resistance per micrometre in ohm/um."]
    pub wire_r_ohm_per_um: f64,
    #[doc = "Spatial link design rules (TSV, WDM, equal sink load)."]
    pub link_rules: SpatialLinkRules,
    #[doc = "Configurable measured silicon benchmark parameters."]
    pub silicon: SiliconBenchmarks,
}

impl EscapeContext {
    #[doc = "Construct an electrical context directly from `SpatialLinkRules` and default silicon benchmarks."]
    pub fn from_rules(link_rules: SpatialLinkRules) -> Self {
        Self {
            vdd_v: link_rules.wire_vdd_v,
            wire_cap_ff_per_um: link_rules.wire_cap_ff_per_um,
            wire_r_ohm_per_um: link_rules.wire_sheet_r_ohm_per_sq / link_rules.wire_width_um,
            link_rules,
            silicon: SiliconBenchmarks::default(),
        }
    }
}

#[doc = "Analytical/geometric metrics for one routing or escape option on a k >= 3 hyperedge."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EscapeMetrics {
    #[doc = "Realization mode."]
    pub mode: EscapeMode,
    #[doc = "Remaining planar electrical ETG wire capacity bound in bit-um."]
    pub planar_wire_bit_um: f64,
    #[doc = "Analytical/geometric planar wire-capacity bound reduction relative to unescaped planar routing, %."]
    pub geometric_planar_savings_pct: f64,
    #[doc = "Total capacitance (wire + equal sink loads + copy gates / TSV / modulator) in fF."]
    pub capacitance_ff: f64,
    #[doc = "Worst-case stage Elmore / optical flight latency in ps."]
    pub delay_ps: f64,
    #[doc = "Analytical energy per logical word transfer in fJ."]
    pub energy_fj_per_word: f64,
    #[doc = "Additional silicon/keepout area overhead in um^2."]
    pub area_overhead_um2: f64,
}

#[doc = "Complete analytical escape vs local reversible copy-gate comparison for one k >= 3 net."]
#[derive(Clone, Debug, PartialEq)]
pub struct EscapeTradeoff {
    #[doc = "Hyperedge identifier."]
    pub net_id: String,
    #[doc = "Number of distinct terminal sites k."]
    pub terminal_count: usize,
    #[doc = "Logical bit width log2(d)."]
    pub bit_width: u16,
    #[doc = "2D convex-hull perimeter in um."]
    pub hull_perimeter_um: f64,
    #[doc = "Baseline planar ETG wire capacity 0.5 * Perim * bit_width in bit-um."]
    pub etg_wire_capacity_bit_um: f64,
    #[doc = "Single-net analytical 2-tier folded convex-hull perimeter upper bound in um."]
    pub folded_3d_perimeter_um: f64,
    #[doc = "Metrics for direct planar routing."]
    pub planar: EscapeMetrics,
    #[doc = "Metrics for WIN-S10 negative-trough local reversible copy-gate tree."]
    pub copy_gate_win_s10: EscapeMetrics,
    #[doc = "Metrics for WIN-S02 0V-trough local reversible copy-gate tree."]
    pub copy_gate_win_s02: EscapeMetrics,
    #[doc = "Metrics for analytical 2-tier 3D hybrid-bond TSV escape (equal receiver sink load)."]
    pub hybrid_3d_tsv: EscapeMetrics,
    #[doc = "Metrics for analytical photonic WDM escape."]
    pub photonic_wdm: EscapeMetrics,
    #[doc = "Recommended mode minimizing composite wire-capacity, delay, and energy cost."]
    pub recommended: EscapeMode,
}

#[doc = "Range summary (min, median, max) across all k >= 3 nets in one benchmark."]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EscapeSuiteSummary {
    #[doc = "Number of k >= 3 nets summarized."]
    pub count: usize,
    #[doc = "Min/median/max analytical 3D TSV geometric planar savings in percent."]
    pub tsv_savings_pct_min_med_max: (f64, f64, f64),
    #[doc = "Min/median/max planar energy in fJ/word."]
    pub planar_fj_min_med_max: (f64, f64, f64),
    #[doc = "Min/median/max WIN-S10 copy-gate energy in fJ/word."]
    pub copy_s10_fj_min_med_max: (f64, f64, f64),
    #[doc = "Min/median/max 3D TSV energy in fJ/word."]
    pub tsv_fj_min_med_max: (f64, f64, f64),
    #[doc = "Min/median/max photonic WDM energy in fJ/word."]
    pub wdm_fj_min_med_max: (f64, f64, f64),
}

fn min_med_max(mut vals: Vec<f64>) -> (f64, f64, f64) {
    if vals.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    vals.sort_by(f64::total_cmp);
    let n = vals.len();
    let med = if n % 2 == 1 {
        vals[n / 2]
    } else {
        0.5 * (vals[n / 2 - 1] + vals[n / 2])
    };
    (vals[0], med, vals[n - 1])
}

#[doc = "Compute full min-median-max summary across all k >= 3 escape trade-offs."]
pub fn summarize_escape_tradeoffs(tradeoffs: &[EscapeTradeoff]) -> EscapeSuiteSummary {
    EscapeSuiteSummary {
        count: tradeoffs.len(),
        tsv_savings_pct_min_med_max: min_med_max(
            tradeoffs
                .iter()
                .map(|t| t.hybrid_3d_tsv.geometric_planar_savings_pct)
                .collect(),
        ),
        planar_fj_min_med_max: min_med_max(
            tradeoffs
                .iter()
                .map(|t| t.planar.energy_fj_per_word)
                .collect(),
        ),
        copy_s10_fj_min_med_max: min_med_max(
            tradeoffs
                .iter()
                .map(|t| t.copy_gate_win_s10.energy_fj_per_word)
                .collect(),
        ),
        tsv_fj_min_med_max: min_med_max(
            tradeoffs
                .iter()
                .map(|t| t.hybrid_3d_tsv.energy_fj_per_word)
                .collect(),
        ),
        wdm_fj_min_med_max: min_med_max(
            tradeoffs
                .iter()
                .map(|t| t.photonic_wdm.energy_fj_per_word)
                .collect(),
        ),
    }
}

fn folded_two_tier_perimeter(points: &[Point2D]) -> Result<f64> {
    if points.len() <= 2 {
        return Ok(0.0);
    }
    let mut xs: Vec<f64> = points.iter().map(|p| p.x_um).collect();
    let mut ys: Vec<f64> = points.iter().map(|p| p.y_um).collect();
    xs.sort_by(f64::total_cmp);
    ys.sort_by(f64::total_cmp);
    let span_x = xs[xs.len() - 1] - xs[0];
    let span_y = ys[ys.len() - 1] - ys[0];
    let mut folded = Vec::with_capacity(points.len());
    if span_x >= span_y {
        let mid_x = 0.5 * (xs[0] + xs[xs.len() - 1]);
        for &p in points {
            let fx = if p.x_um > mid_x {
                2.0 * mid_x - p.x_um
            } else {
                p.x_um
            };
            folded.push(Point2D::new(fx, p.y_um));
        }
    } else {
        let mid_y = 0.5 * (ys[0] + ys[ys.len() - 1]);
        for &p in points {
            let fy = if p.y_um > mid_y {
                2.0 * mid_y - p.y_um
            } else {
                p.y_um
            };
            folded.push(Point2D::new(p.x_um, fy));
        }
    }
    hull_perimeter(&folded)
}

#[doc = "Quantify analytical/geometric 3D TSV and photonic WDM escape vs WIN-S10/WIN-S02 copy-gate trade-offs with equal receiver loads."]
pub fn analyze_escape_tradeoff(
    net_id: &str,
    points: &[Point2D],
    bit_width: u16,
    ctx: &EscapeContext,
) -> Result<EscapeTradeoff> {
    if bit_width == 0
        || points.len() < 3
        || !ctx.vdd_v.is_finite()
        || ctx.vdd_v <= 0.0
        || !ctx.wire_cap_ff_per_um.is_finite()
        || ctx.wire_cap_ff_per_um <= 0.0
        || !ctx.wire_r_ohm_per_um.is_finite()
        || ctx.wire_r_ohm_per_um <= 0.0
    {
        return Err(EtgError::Invalid("escape_tradeoff_input"));
    }
    let link_rules = &ctx.link_rules;
    let si = &ctx.silicon;
    let p_2d = hull_perimeter(points)?;
    let etg_cap = 0.5 * p_2d * f64::from(bit_width);
    let k = points.len();
    let bits = f64::from(bit_width);
    let dual_lanes = 2.0 * bits;
    let r_per_um = ctx.wire_r_ohm_per_um;
    let c_per_um = ctx.wire_cap_ff_per_um;
    let vdd2 = ctx.vdd_v * ctx.vdd_v;
    let equal_sink_load_ff = link_rules.wire_load_cap_ff;

    let half_p = 0.5 * p_2d;
    let t_ramp_ps = 10_000.0;
    let adiab_wire_fj = |cap_ff: f64, delay_ps: f64, recovery: f64| -> f64 {
        let cv2 = 0.5 * cap_ff * vdd2;
        let ramp_loss = (std::f64::consts::PI.powi(2) / 8.0) * (delay_ps / t_ramp_ps) * (2.0 * cv2);
        let floor_loss = cv2 * (1.0 - recovery);
        (ramp_loss + floor_loss).min(cv2)
    };
    let planar_c_per_lane = half_p * c_per_um + (k - 1) as f64 * equal_sink_load_ff;
    let planar_cap = planar_c_per_lane * dual_lanes;
    let planar_r = half_p * r_per_um + 2.0 * link_rules.wire_via_r_ohm;
    let planar_delay =
        planar_r * (0.5 * half_p * c_per_um + (k - 1) as f64 * equal_sink_load_ff) * 1e-3;
    let planar_energy = adiab_wire_fj(planar_cap, planar_delay, si.win_s10_recovery);
    let planar = EscapeMetrics {
        mode: EscapeMode::PlanarSyncWire,
        planar_wire_bit_um: etg_cap,
        geometric_planar_savings_pct: 0.0,
        capacitance_ff: planar_cap,
        delay_ps: planar_delay,
        energy_fj_per_word: planar_energy,
        area_overhead_um2: 0.0,
    };

    let cx = points.iter().map(|p| p.x_um).sum::<f64>() / k as f64;
    let cy = points.iter().map(|p| p.y_um).sum::<f64>() / k as f64;
    let centroid = Point2D::new(cx, cy);
    let max_hop = points
        .iter()
        .map(|p| p.dist(centroid))
        .fold(0.0_f64, f64::max);
    let r_asap7 = Rules::asap7();
    let pmodel = ParasiticModel::from_rules(&r_asap7);
    let copy_stages = (k - 2) as f64;
    let cell_w_um = r_asap7.dbu.nm(12 * r_asap7.cpp) * 1e-3;
    let cell_h_um = r_asap7.dbu.nm(4 * r_asap7.row_height) * 1e-3;
    let copy_area = copy_stages * bits * cell_w_um * cell_h_um;
    let copy_gate_cap = copy_stages * bits * 24.0 * pmodel.gate_cap_per_fin_ff
        + copy_stages * si.win_s11_abutment_cap_ff.min(half_p * c_per_um);
    let hop_r = max_hop * r_per_um + 2.0 * link_rules.wire_via_r_ohm;
    let copy_delay = hop_r * (0.5 * max_hop * c_per_um + equal_sink_load_ff) * 1e-3;
    let build_copy = |tech: CopyGateTech| {
        let energy = copy_stages * bits * tech.energy_fj_per_op(si)
            + adiab_wire_fj(
                half_p * c_per_um * dual_lanes,
                copy_delay,
                tech.recovery_fraction(si),
            );
        EscapeMetrics {
            mode: EscapeMode::LocalCopyGate,
            planar_wire_bit_um: etg_cap,
            geometric_planar_savings_pct: 0.0,
            capacitance_ff: half_p * c_per_um * dual_lanes + copy_gate_cap,
            delay_ps: copy_delay,
            energy_fj_per_word: energy,
            area_overhead_um2: copy_area,
        }
    };
    let copy_gate_win_s10 = build_copy(CopyGateTech::NegativeTroughWinS10);
    let copy_gate_win_s02 = build_copy(CopyGateTech::ZeroVoltTroughWinS02);

    let p_folded = folded_two_tier_perimeter(points)?.min(p_2d);
    let folded_cap_bit_um = 0.5 * p_folded * bits;
    let savings_3d_pct = if etg_cap > 0.0 {
        100.0 * (1.0 - folded_cap_bit_um / etg_cap)
    } else {
        0.0
    };
    let tsv_c_lane = link_rules.hybrid_bump_c_ff
        + link_rules.tier_thickness_um * link_rules.hybrid_tsv_c_ff_per_um;
    let tsv_r_lane = link_rules.hybrid_bump_r_ohm
        + link_rules.tier_thickness_um * link_rules.hybrid_tsv_r_ohm_per_um;
    let half_pf = 0.5 * p_folded;
    let c_3d_lane = half_pf * c_per_um + tsv_c_lane + (k - 1) as f64 * equal_sink_load_ff;
    let r_3d = half_pf * r_per_um + tsv_r_lane + 2.0 * link_rules.wire_via_r_ohm;
    let delay_3d = r_3d
        * (0.5 * (half_pf * c_per_um + tsv_c_lane) + (k - 1) as f64 * equal_sink_load_ff)
        * 1e-3;
    let cap_3d = c_3d_lane * dual_lanes;
    let energy_3d = adiab_wire_fj(cap_3d, delay_3d, si.win_s10_recovery);
    let pitch = link_rules.hybrid_min_pitch_um;
    let koz = link_rules.hybrid_koz_um;
    let side = (dual_lanes.sqrt().ceil() * pitch) + 2.0 * koz;
    let hybrid_3d_tsv = EscapeMetrics {
        mode: EscapeMode::HybridBond3dTsv,
        planar_wire_bit_um: folded_cap_bit_um,
        geometric_planar_savings_pct: savings_3d_pct,
        capacitance_ff: cap_3d,
        delay_ps: delay_3d,
        energy_fj_per_word: energy_3d,
        area_overhead_um2: side * side,
    };

    let guide_len_um = half_p.max(20.0);
    let guides = (bits / 64.0).ceil().max(1.0);
    let il_db = guide_len_um * 1e-4 * link_rules.wdm_loss_db_per_cm
        + (k as f64) * link_rules.wdm_coupler_loss_db
        + 2.0 * link_rules.wdm_bend_loss_db;
    let wdm_energy_fj = link_rules.wdm_tx_rx_pj_per_bit * 1e3 * 10.0_f64.powf(il_db / 10.0) * bits;
    let wdm_cap = 1.5 * link_rules.wdm_modulator_c_ff * bits;
    let wdm_delay = link_rules.wdm_modulator_r_ohm * link_rules.wdm_modulator_c_ff * 1e-3
        + guide_len_um * 1e-3 * link_rules.wdm_group_delay_ps_per_mm;
    let wdm_area = guides * guide_len_um * link_rules.wdm_min_waveguide_spacing_um
        + (k as f64) * std::f64::consts::PI * link_rules.wdm_mrr_keepout_um.powi(2) * 0.25;
    let photonic_wdm = EscapeMetrics {
        mode: EscapeMode::PhotonicWdmEscape,
        planar_wire_bit_um: 0.0,
        geometric_planar_savings_pct: 100.0,
        capacitance_ff: wdm_cap,
        delay_ps: wdm_delay,
        energy_fj_per_word: wdm_energy_fj,
        area_overhead_um2: wdm_area,
    };

    let score =
        |m: &EscapeMetrics| m.planar_wire_bit_um * 0.05 + m.energy_fj_per_word + 0.25 * m.delay_ps;
    let candidates = [&planar, &copy_gate_win_s10, &hybrid_3d_tsv, &photonic_wdm];
    let recommended = candidates
        .iter()
        .min_by(|a, b| score(a).total_cmp(&score(b)))
        .map_or(EscapeMode::PlanarSyncWire, |m| m.mode);

    Ok(EscapeTradeoff {
        net_id: net_id.to_string(),
        terminal_count: k,
        bit_width,
        hull_perimeter_um: p_2d,
        etg_wire_capacity_bit_um: etg_cap,
        folded_3d_perimeter_um: p_folded,
        planar,
        copy_gate_win_s10,
        copy_gate_win_s02,
        hybrid_3d_tsv,
        photonic_wdm,
        recommended,
    })
}
