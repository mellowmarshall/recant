#![doc = "Unified 4-link analytical parasitic extraction and distributed Pi-network builder ([I] UNCALIBRATED)."]

use super::geometry::{RoutedGeometry, polyline_length};
use super::{SpatialLinkError, SpatialLinkRules, SpatialLinkSpec};

/// One distributed RC Pi-segment between two sequential electrical nodes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LinkPiSegment {
    /// Upstream node index (`0` is the input pin).
    pub from: usize,
    /// Downstream node index.
    pub to: usize,
    /// Series segment resistance in Ω.
    pub r_ohm: f64,
    /// Half-segment shunt capacitance placed at both `from` and `to` in fF.
    pub half_c_ff: f64,
}

/// Unified physical parasitic extraction metrics for one routed spatial link.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkParasitics {
    /// Total physical path length in µm (vertical stack + RDL for `HybridBond`).
    pub total_length_um: f64,
    /// Total series resistance per lane in Ω.
    pub r_total_ohm: f64,
    /// Total electrical capacitance per lane (wire/TSV + load) in fF.
    pub c_total_ff: f64,
    /// Terminal load capacitance at the final node in fF.
    pub load_cap_ff: f64,
    /// Distributed Pi-model Elmore delay in ps.
    pub elmore_ps: f64,
    /// Total end-to-end physical flight latency in ps.
    pub flight_latency_ps: f64,
    /// Channel insertion loss in dB (`0.0` for `SyncWire` and `HybridBond`).
    pub insertion_loss_db: f64,
    /// Energy per logical word transfer in pJ/word.
    pub energy_pj_per_word: f64,
    /// Distributed RC Pi-ladder used for SPICE `.subckt` emission.
    pub pi_segments: Vec<LinkPiSegment>,
}

/// Compute exact Elmore delay in ps of a sequential Pi-ladder with `load_cap_ff` at the tail.
pub fn pi_elmore_ps(segments: &[LinkPiSegment], load_cap_ff: f64) -> Result<f64, SpatialLinkError> {
    if segments.is_empty() || !load_cap_ff.is_finite() || load_cap_ff <= 0.0 {
        return Err(SpatialLinkError::Invalid(
            "invalid Pi-ladder or terminal load capacitance".into(),
        ));
    }
    let mut c_down_ff = load_cap_ff;
    let mut tau_ohm_ff = 0.0_f64;
    for (idx, seg) in segments.iter().enumerate().rev() {
        if seg.from != idx || seg.to != idx + 1 {
            return Err(SpatialLinkError::Invalid(format!(
                "broken Pi-ladder at node {idx}"
            )));
        }
        if !seg.r_ohm.is_finite()
            || seg.r_ohm <= 0.0
            || !seg.half_c_ff.is_finite()
            || seg.half_c_ff < 0.0
        {
            return Err(SpatialLinkError::Invalid(
                "non-finite or non-positive Pi-segment parameter".into(),
            ));
        }
        let c_to_node = c_down_ff + seg.half_c_ff;
        tau_ohm_ff += seg.r_ohm * c_to_node;
        c_down_ff = c_to_node + seg.half_c_ff;
    }
    let elmore_ps = tau_ohm_ff * 1e-3;
    if !elmore_ps.is_finite() || elmore_ps <= 0.0 {
        return Err(SpatialLinkError::Invalid(
            "non-finite or non-positive Elmore delay".into(),
        ));
    }
    Ok(elmore_ps)
}

fn build_uniform_ladder(
    stages: usize,
    total_r_ohm: f64,
    total_c_ff: f64,
) -> Result<Vec<LinkPiSegment>, SpatialLinkError> {
    let n = stages.max(1);
    let r_seg = total_r_ohm / n as f64;
    let half_c = (total_c_ff / n as f64) / 2.0;
    if !r_seg.is_finite() || r_seg <= 0.0 || !half_c.is_finite() || half_c < 0.0 {
        return Err(SpatialLinkError::Invalid(
            "invalid distributed RC stage parameters".into(),
        ));
    }
    Ok((0..n)
        .map(|k| LinkPiSegment {
            from: k,
            to: k + 1,
            r_ohm: r_seg,
            half_c_ff: half_c,
        })
        .collect())
}

pub(crate) fn extract_link(
    link: &SpatialLinkSpec,
    geometry: &RoutedGeometry,
    rules: &SpatialLinkRules,
) -> Result<LinkParasitics, SpatialLinkError> {
    let bits = link.word_bits as f64;
    match geometry {
        RoutedGeometry::SyncWire(g) => {
            let len_um = polyline_length(&g.points_um);
            let r_per_um = rules.wire_sheet_r_ohm_per_sq / g.wire_width_um;
            let mut segments = Vec::new();
            let mut node = 0_usize;
            segments.push(LinkPiSegment {
                from: node,
                to: node + 1,
                r_ohm: rules.wire_via_r_ohm,
                half_c_ff: 0.0,
            });
            node += 1;
            let mut wire_c_ff = 0.0_f64;
            for (idx, pair) in g.points_um.windows(2).enumerate() {
                let seg_len = (pair[1].0 - pair[0].0).abs() + (pair[1].1 - pair[0].1).abs();
                let seg_r = seg_len * r_per_um;
                let seg_c = seg_len * rules.wire_cap_ff_per_um;
                wire_c_ff += seg_c;
                segments.push(LinkPiSegment {
                    from: node,
                    to: node + 1,
                    r_ohm: seg_r,
                    half_c_ff: seg_c / 2.0,
                });
                node += 1;
                if idx + 2 < g.points_um.len() {
                    segments.push(LinkPiSegment {
                        from: node,
                        to: node + 1,
                        r_ohm: rules.wire_via_r_ohm,
                        half_c_ff: 0.0,
                    });
                    node += 1;
                }
            }
            segments.push(LinkPiSegment {
                from: node,
                to: node + 1,
                r_ohm: rules.wire_via_r_ohm,
                half_c_ff: 0.0,
            });
            let r_total_ohm: f64 = segments.iter().map(|s| s.r_ohm).sum();
            let load_cap_ff = rules.wire_load_cap_ff;
            let c_total_ff = wire_c_ff + load_cap_ff;
            let elmore_ps = pi_elmore_ps(&segments, load_cap_ff)?;
            let energy_pj_per_word =
                0.5 * c_total_ff * 1e-3 * rules.wire_vdd_v * rules.wire_vdd_v * bits;
            finish_parasitics(LinkParasitics {
                total_length_um: len_um,
                r_total_ohm,
                c_total_ff,
                load_cap_ff,
                elmore_ps,
                flight_latency_ps: elmore_ps,
                insertion_loss_db: 0.0,
                energy_pj_per_word,
                pi_segments: segments,
            })
        }
        RoutedGeometry::HybridBond(g) => {
            let hops = g.tier_span as usize;
            let vert_len_um = hops as f64 * rules.tier_thickness_um;
            let rdl_len_um = polyline_length(&g.rdl_points_um);
            let total_length_um = vert_len_um + rdl_len_um;
            let mut segments = Vec::new();
            let mut node = 0_usize;
            let mut stack_c_ff = 0.0_f64;
            if rdl_len_um > 1e-12 {
                let rdl_r = rdl_len_um * (rules.wire_sheet_r_ohm_per_sq / rules.wire_width_um);
                let rdl_c = rdl_len_um * rules.wire_cap_ff_per_um;
                stack_c_ff += rdl_c;
                segments.push(LinkPiSegment {
                    from: node,
                    to: node + 1,
                    r_ohm: rdl_r,
                    half_c_ff: rdl_c / 2.0,
                });
                node += 1;
            }
            for _ in 0..hops {
                let bump_r = rules.hybrid_bump_r_ohm;
                let bump_c = rules.hybrid_bump_c_ff;
                stack_c_ff += bump_c;
                segments.push(LinkPiSegment {
                    from: node,
                    to: node + 1,
                    r_ohm: bump_r,
                    half_c_ff: bump_c / 2.0,
                });
                node += 1;
                let tsv_r = rules.tier_thickness_um * rules.hybrid_tsv_r_ohm_per_um;
                let tsv_c = rules.tier_thickness_um * rules.hybrid_tsv_c_ff_per_um;
                stack_c_ff += tsv_c;
                segments.push(LinkPiSegment {
                    from: node,
                    to: node + 1,
                    r_ohm: tsv_r,
                    half_c_ff: tsv_c / 2.0,
                });
                node += 1;
            }
            let r_total_ohm: f64 = segments.iter().map(|s| s.r_ohm).sum();
            let load_cap_ff = rules.hybrid_load_cap_ff;
            let c_total_ff = stack_c_ff + load_cap_ff;
            let elmore_ps = pi_elmore_ps(&segments, load_cap_ff)?;
            let energy_pj_per_word =
                0.5 * c_total_ff * 1e-3 * rules.wire_vdd_v * rules.wire_vdd_v * bits;
            finish_parasitics(LinkParasitics {
                total_length_um,
                r_total_ohm,
                c_total_ff,
                load_cap_ff,
                elmore_ps,
                flight_latency_ps: elmore_ps,
                insertion_loss_db: 0.0,
                energy_pj_per_word,
                pi_segments: segments,
            })
        }
        RoutedGeometry::SerDes(g) => {
            let len_um = g
                .lanes_geom
                .iter()
                .map(|l| polyline_length(&l.p_points_um).max(polyline_length(&l.n_points_um)))
                .fold(0.0_f64, f64::max);
            let stages = ((len_um / 100.0).ceil() as usize).clamp(2, 8);
            let trace_r = len_um * rules.serdes_r_ohm_per_um;
            let trace_c = len_um * rules.serdes_c_ff_per_um;
            let mut segments = build_uniform_ladder(stages, trace_r, trace_c)?;
            let tail = segments.len();
            segments.push(LinkPiSegment {
                from: tail,
                to: tail + 1,
                r_ohm: rules.serdes_term_r_ohm,
                half_c_ff: 0.0,
            });
            let r_total_ohm: f64 = segments.iter().map(|s| s.r_ohm).sum();
            let load_cap_ff = rules.wire_load_cap_ff;
            let c_total_ff = trace_c + load_cap_ff;
            let elmore_ps = pi_elmore_ps(&segments, load_cap_ff)?;
            let len_mm = len_um * 1e-3;
            let insertion_loss_db = len_mm * rules.serdes_loss_db_per_mm;
            let flight_latency_ps = elmore_ps + len_mm * rules.serdes_propagation_ps_per_mm;
            let energy_pj_per_word =
                (rules.serdes_tx_rx_pj_per_bit + 0.5 * c_total_ff * 1e-3 * 0.16) * bits;
            finish_parasitics(LinkParasitics {
                total_length_um: len_um,
                r_total_ohm,
                c_total_ff,
                load_cap_ff,
                elmore_ps,
                flight_latency_ps,
                insertion_loss_db,
                energy_pj_per_word,
                pi_segments: segments,
            })
        }
        RoutedGeometry::OpticalWdm(g) => {
            let len_um = polyline_length(&g.points_um);
            let len_cm = len_um * 1e-4;
            let len_mm = len_um * 1e-3;
            let bends = g.points_um.len().saturating_sub(2);
            let insertion_loss_db = len_cm * rules.wdm_loss_db_per_cm
                + bends as f64 * rules.wdm_bend_loss_db
                + g.crossing_count as f64 * rules.wdm_crossing_loss_db
                + 2.0 * rules.wdm_coupler_loss_db;
            let segments =
                build_uniform_ladder(2, rules.wdm_modulator_r_ohm, rules.wdm_modulator_c_ff)?;
            let r_total_ohm: f64 = segments.iter().map(|s| s.r_ohm).sum();
            let load_cap_ff = rules.wdm_modulator_c_ff * 0.5;
            let c_total_ff = rules.wdm_modulator_c_ff + load_cap_ff;
            let elmore_ps = pi_elmore_ps(&segments, load_cap_ff)?;
            let flight_latency_ps = elmore_ps + len_mm * rules.wdm_group_delay_ps_per_mm;
            let loss_linear = 10.0_f64.powf(insertion_loss_db / 10.0);
            let energy_pj_per_word = rules.wdm_tx_rx_pj_per_bit * loss_linear * bits;
            finish_parasitics(LinkParasitics {
                total_length_um: len_um,
                r_total_ohm,
                c_total_ff,
                load_cap_ff,
                elmore_ps,
                flight_latency_ps,
                insertion_loss_db,
                energy_pj_per_word,
                pi_segments: segments,
            })
        }
    }
}

fn finish_parasitics(p: LinkParasitics) -> Result<LinkParasitics, SpatialLinkError> {
    let vals = [
        p.total_length_um,
        p.r_total_ohm,
        p.c_total_ff,
        p.load_cap_ff,
        p.elmore_ps,
        p.flight_latency_ps,
        p.insertion_loss_db,
        p.energy_pj_per_word,
    ];
    if vals.iter().any(|v| !v.is_finite() || *v < 0.0)
        || p.total_length_um <= 0.0
        || p.r_total_ohm <= 0.0
        || p.c_total_ff <= 0.0
        || p.elmore_ps <= 0.0
        || p.flight_latency_ps <= 0.0
        || p.energy_pj_per_word <= 0.0
    {
        return Err(SpatialLinkError::Invalid(
            "non-finite or non-positive extracted parasitic metric".into(),
        ));
    }
    Ok(p)
}
