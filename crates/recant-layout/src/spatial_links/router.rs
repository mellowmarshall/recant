#![doc = "Physical geometry routing algorithms for SyncWire, 3D HybridBond, SerDes, and OpticalWdm."]

use super::extract::extract_link;
use super::geometry::{
    DiffPairLane, HybridBondGeometry, OpticalWdmGeometry, RoutedGeometry, RoutedSpatialLink,
    SerDesGeometry, SyncWireGeometry, WireSegment, polyline_length, segment_crossing,
};
use super::rules::SpatialLinkRules;
use super::types::{
    KeepoutBox, SpatialDieSpec, SpatialLinkError, SpatialLinkSpec, SpatialLinkType,
};

fn manhattan_path(src: (f64, f64), dst: (f64, f64), detour_y_um: Option<f64>) -> Vec<(f64, f64)> {
    let mut pts = vec![src];
    if let Some(y_mid) = detour_y_um {
        if (src.1 - y_mid).abs() > 1e-12 {
            pts.push((src.0, y_mid));
        }
        if (dst.0 - src.0).abs() > 1e-12 {
            pts.push((dst.0, y_mid));
        }
        if (dst.1 - y_mid).abs() > 1e-12 {
            pts.push(dst);
        }
    } else if (src.0 - dst.0).abs() <= 1e-12 || (src.1 - dst.1).abs() <= 1e-12 {
        pts.push(dst);
    } else {
        pts.push((dst.0, src.1));
        pts.push(dst);
    }
    compress_collinear(pts)
}

fn compress_collinear(points: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = Vec::with_capacity(points.len());
    for p in points {
        if let Some(&last) = out.last()
            && (last.0 - p.0).abs() <= 1e-12
            && (last.1 - p.1).abs() <= 1e-12
        {
            continue;
        }
        if out.len() >= 2 {
            let a = out[out.len() - 2];
            let b = out[out.len() - 1];
            let same_x = (a.0 - b.0).abs() <= 1e-12 && (b.0 - p.0).abs() <= 1e-12;
            let same_y = (a.1 - b.1).abs() <= 1e-12 && (b.1 - p.1).abs() <= 1e-12;
            if (same_x && (b.1 - a.1) * (p.1 - b.1) > 0.0)
                || (same_y && (b.0 - a.0) * (p.0 - b.0) > 0.0)
            {
                out.pop();
            }
        }
        out.push(p);
    }
    out
}

fn build_wire_segments(points: &[(f64, f64)]) -> Result<Vec<WireSegment>, SpatialLinkError> {
    if points.len() < 2 {
        return Err(SpatialLinkError::Invalid(
            "wire polyline must have at least two points".into(),
        ));
    }
    let mut segments = Vec::with_capacity(points.len() - 1);
    for pair in points.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let dx = (b.0 - a.0).abs();
        let dy = (b.1 - a.1).abs();
        let layer = if dy <= 1e-12 && dx > 1e-12 {
            "M5"
        } else if dx <= 1e-12 && dy > 1e-12 {
            "M6"
        } else {
            return Err(SpatialLinkError::Invalid(
                "zero-length or non-Manhattan wire segment".into(),
            ));
        };
        segments.push(WireSegment {
            layer,
            start_um: a,
            end_um: b,
        });
    }
    Ok(segments)
}

fn route_sync_wire(
    link: &SpatialLinkSpec,
    rules: &SpatialLinkRules,
) -> Result<SyncWireGeometry, SpatialLinkError> {
    let wire_width_um = link.overrides.wire_width_um.unwrap_or(rules.wire_width_um);
    let points_um = manhattan_path(
        (link.src.x_um, link.src.y_um),
        (link.dst.x_um, link.dst.y_um),
        link.overrides.detour_y_um,
    );
    let segments = build_wire_segments(&points_um)?;
    let len_um = polyline_length(&points_um);
    let bends = points_um.len().saturating_sub(2);
    let via_count = 2 + bends;
    let bus_width_um =
        link.lanes as f64 * wire_width_um + (link.lanes - 1) as f64 * rules.wire_min_spacing_um;
    Ok(SyncWireGeometry {
        tier: link.src.tier,
        points_um,
        segments,
        wire_width_um,
        bus_width_um,
        len_um,
        via_count,
    })
}

fn route_hybrid_bond(
    link: &SpatialLinkSpec,
    rules: &SpatialLinkRules,
) -> Result<HybridBondGeometry, SpatialLinkError> {
    let bump_pitch_um = link
        .overrides
        .bump_pitch_um
        .unwrap_or(rules.hybrid_min_pitch_um);
    let tsv_diameter_um = link
        .overrides
        .tsv_diameter_um
        .unwrap_or(rules.hybrid_tsv_diameter_um);
    let koz_um = link.overrides.koz_um.unwrap_or(rules.hybrid_koz_um);
    let tier_low = link.src.tier.min(link.dst.tier);
    let tier_high = link.src.tier.max(link.dst.tier);
    let tier_span = link.src.tier_span(link.dst);
    let cols = (link.lanes as f64).sqrt().ceil() as usize;
    let rows = link.lanes.div_ceil(cols);
    let cx = link.dst.x_um;
    let cy = link.dst.y_um;
    let half_w = 0.5 * (cols - 1) as f64 * bump_pitch_um;
    let half_h = 0.5 * (rows - 1) as f64 * bump_pitch_um;
    let mut bump_centers_um = Vec::with_capacity(link.lanes);
    for idx in 0..link.lanes {
        let r = idx / cols;
        let c = idx % cols;
        bump_centers_um.push((
            cx - half_w + c as f64 * bump_pitch_um,
            cy - half_h + r as f64 * bump_pitch_um,
        ));
    }
    let radius = 0.5 * tsv_diameter_um;
    let array_bbox_um = KeepoutBox::new(
        tier_low,
        cx - half_w - radius,
        cy - half_h - radius,
        cx - half_w + (cols - 1) as f64 * bump_pitch_um + radius,
        cy - half_h + (rows - 1) as f64 * bump_pitch_um + radius,
    );
    let koz_bbox_um = array_bbox_um.expand(koz_um);
    let (rdl_points_um, rdl_len_um) = if link.src.manhattan_um(link.dst) > 1e-12 {
        let pts = manhattan_path(
            (link.src.x_um, link.src.y_um),
            (link.dst.x_um, link.dst.y_um),
            link.overrides.detour_y_um,
        );
        let len = polyline_length(&pts);
        (pts, len)
    } else {
        (Vec::new(), 0.0)
    };
    Ok(HybridBondGeometry {
        tier_low,
        tier_high,
        tier_span,
        bump_pitch_um,
        tsv_diameter_um,
        koz_um,
        rows,
        cols,
        bump_centers_um,
        array_bbox_um,
        koz_bbox_um,
        rdl_points_um,
        rdl_len_um,
    })
}

fn left_normal(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    if dy.abs() <= 1e-12 {
        (0.0, dx.signum())
    } else {
        (-dy.signum(), 0.0)
    }
}

const MAX_JOG_UM: f64 = 1.5;

pub(crate) fn offset_polyline(points: &[(f64, f64)], offset_um: f64) -> Vec<(f64, f64)> {
    let mut shifted = Vec::with_capacity(points.len());
    for (i, &(x, y)) in points.iter().enumerate() {
        let (nx, ny) = if i == 0 {
            left_normal(points[0], points[1])
        } else if i + 1 == points.len() {
            left_normal(points[i - 1], points[i])
        } else {
            let n_in = left_normal(points[i - 1], points[i]);
            let n_out = left_normal(points[i], points[i + 1]);
            (n_in.0 + n_out.0, n_in.1 + n_out.1)
        };
        shifted.push((x + offset_um * nx, y + offset_um * ny));
    }
    compress_collinear(shifted)
}

fn add_jogs(
    shifted: &mut Vec<(f64, f64)>,
    signed_pad: f64,
    width: f64,
) -> Result<(), SpatialLinkError> {
    let skew_pad_um = signed_pad.abs();
    if skew_pad_um > 1e-12 && shifted.len() >= 2 {
        let seg_idx = (0..shifted.len() - 1)
            .max_by(|&i, &j| {
                let li = (shifted[i + 1].0 - shifted[i].0).abs()
                    + (shifted[i + 1].1 - shifted[i].1).abs();
                let lj = (shifted[j + 1].0 - shifted[j].0).abs()
                    + (shifted[j + 1].1 - shifted[j].1).abs();
                li.total_cmp(&lj)
            })
            .unwrap_or(0);
        let a = shifted[seg_idx];
        let b = shifted[seg_idx + 1];
        let jogs = ((skew_pad_um / (2.0 * MAX_JOG_UM)).ceil() as usize).max(1);
        let amp = signed_pad / (2.0 * jogs as f64);
        let (nx, ny) = left_normal(a, b);
        let seg_len = (b.0 - a.0).abs() + (b.1 - a.1).abs();
        let tx = (b.0 - a.0) / seg_len;
        let ty = (b.1 - a.1) / seg_len;
        let slot = (seg_len * 0.6) / jogs as f64;
        if slot * 0.4 <= width {
            return Err(SpatialLinkError::Invalid(
                "SerDes length-matching jogs would overlap".into(),
            ));
        }
        let start_d = seg_len * 0.2;
        let mut insert_pts = Vec::new();
        insert_pts
            .try_reserve(jogs.saturating_mul(4))
            .map_err(|_| SpatialLinkError::Invalid("unrepresentable SerDes jog count".into()))?;
        for k in 0..jogs {
            let d0 = start_d + k as f64 * slot + slot * 0.15;
            let d1 = start_d + k as f64 * slot + slot * 0.75;
            insert_pts.push((a.0 + tx * d0, a.1 + ty * d0));
            insert_pts.push((a.0 + tx * d0 + nx * amp, a.1 + ty * d0 + ny * amp));
            insert_pts.push((a.0 + tx * d1 + nx * amp, a.1 + ty * d1 + ny * amp));
            insert_pts.push((a.0 + tx * d1, a.1 + ty * d1));
        }
        shifted.splice((seg_idx + 1)..(seg_idx + 1), insert_pts);
    }
    Ok(())
}

fn route_serdes(
    link: &SpatialLinkSpec,
    rules: &SpatialLinkRules,
) -> Result<SerDesGeometry, SpatialLinkError> {
    let shield_spacing_um = link
        .overrides
        .shield_spacing_um
        .unwrap_or(rules.serdes_shield_spacing_um);
    let pair_half_gap = (0.15 * rules.serdes_lane_pitch_um).min(1.0);
    let extra_skew = link.overrides.pair_skew_offset_um.unwrap_or(0.0);
    let jog_margin = if extra_skew > 0.0 {
        2.0 * MAX_JOG_UM
    } else {
        MAX_JOG_UM
    };
    let lane_pitch_um = rules
        .serdes_lane_pitch_um
        .max(shield_spacing_um + 2.0 * pair_half_gap + jog_margin + rules.wire_width_um);
    let centerline_um = manhattan_path(
        (link.src.x_um, link.src.y_um),
        (link.dst.x_um, link.dst.y_um),
        link.overrides.detour_y_um,
    );
    if centerline_um.len() < 2 {
        return Err(SpatialLinkError::Invalid(format!(
            "degenerate SerDes path on {}",
            link.name
        )));
    }
    let center_offset_base = 0.5 * (link.lanes - 1) as f64 * lane_pitch_um;
    let mut lanes_geom = Vec::with_capacity(link.lanes);
    let mut total_len = 0.0;
    let mut max_skew = 0.0_f64;
    for lane_index in 0..link.lanes {
        let lane_center = lane_index as f64 * lane_pitch_um - center_offset_base;
        let mut p_points_um = offset_polyline(&centerline_um, lane_center + pair_half_gap);
        let mut n_points_um = offset_polyline(&centerline_um, lane_center - pair_half_gap);
        let diff = polyline_length(&p_points_um) - polyline_length(&n_points_um);
        add_jogs(
            &mut p_points_um,
            (-diff).max(0.0) + extra_skew,
            rules.wire_width_um,
        )?;
        add_jogs(&mut n_points_um, -diff.max(0.0), rules.wire_width_um)?;
        let len_p_um = polyline_length(&p_points_um);
        let len_n_um = polyline_length(&n_points_um);
        let skew_um = (len_p_um - len_n_um).abs();
        total_len += 0.5 * (len_p_um + len_n_um);
        max_skew = max_skew.max(skew_um);
        lanes_geom.push(DiffPairLane {
            lane_index,
            p_points_um,
            n_points_um,
            len_p_um,
            len_n_um,
            skew_um,
        });
    }
    Ok(SerDesGeometry {
        tier: link.src.tier,
        centerline_um,
        lanes_geom,
        lane_pitch_um,
        shield_spacing_um,
        len_um: total_len / link.lanes as f64,
        max_intra_pair_skew_um: max_skew,
    })
}

fn optical_path(link: &SpatialLinkSpec, rules: &SpatialLinkRules, run: f64) -> Vec<(f64, f64)> {
    let a = (link.src.x_um, link.src.y_um);
    let b = (link.dst.x_um, link.dst.y_um);
    let dx = (a.0 - b.0).abs();
    let dy = (a.1 - b.1).abs();
    if link.overrides.detour_y_um.is_some() || dx <= 1e-12 || dy <= 1e-12 || dx.min(dy) >= run {
        return manhattan_path(a, b, link.overrides.detour_y_um);
    }
    let outside = |s: f64, t: f64, limit: f64| {
        let lo = s.min(t) - run;
        let hi = s.max(t) + run;
        if lo >= 0.0 && (s < t || hi > limit) {
            lo
        } else {
            hi
        }
    };
    let x = outside(a.0, b.0, rules.die_width_um);
    let y = outside(a.1, b.1, rules.die_height_um);
    if dy >= run {
        vec![a, (x, a.1), (x, b.1), b]
    } else if dx >= run {
        vec![a, (a.0, y), (b.0, y), b]
    } else if (x - a.0) * (b.0 - a.0) < 0.0 || (y - b.1) * (a.1 - b.1) < 0.0 {
        vec![a, (x, a.1), (x, y), (b.0, y), b]
    } else {
        vec![a, (a.0, y), (x, y), (x, b.1), b]
    }
}

fn route_optical_wdm(
    link: &SpatialLinkSpec,
    rules: &SpatialLinkRules,
) -> Result<OpticalWdmGeometry, SpatialLinkError> {
    let bend_radius_um = link
        .overrides
        .bend_radius_um
        .unwrap_or(rules.wdm_min_bend_radius_um);
    let points_um = optical_path(link, rules, 2.0 * bend_radius_um);
    if points_um.len() < 2 {
        return Err(SpatialLinkError::Invalid(format!(
            "degenerate optical path on {}",
            link.name
        )));
    }
    let len_um = polyline_length(&points_um);
    let bend_count = points_um.len().saturating_sub(2);
    Ok(OpticalWdmGeometry {
        tier: link.src.tier,
        points_um,
        len_um,
        bend_radius_um,
        bend_count,
        crossing_count: 0,
        crossing_points_um: Vec::new(),
        mrr_keepout_um: rules.wdm_mrr_keepout_um,
    })
}

fn populate_optical_crossings(geoms: &mut [RoutedGeometry]) {
    let wdm_indices: Vec<usize> = geoms
        .iter()
        .enumerate()
        .filter_map(|(i, g)| matches!(g, RoutedGeometry::OpticalWdm(_)).then_some(i))
        .collect();
    let mut hits: Vec<Vec<(f64, f64)>> = vec![Vec::new(); geoms.len()];
    for (idx_pos, &i) in wdm_indices.iter().enumerate() {
        let RoutedGeometry::OpticalWdm(a) = &geoms[i] else {
            continue;
        };
        for &j in &wdm_indices[idx_pos + 1..] {
            let RoutedGeometry::OpticalWdm(b) = &geoms[j] else {
                continue;
            };
            if a.tier != b.tier {
                continue;
            }
            for wa in a.points_um.windows(2) {
                for wb in b.points_um.windows(2) {
                    if let Some(pt) = segment_crossing(wa[0], wa[1], wb[0], wb[1]) {
                        hits[i].push(pt);
                        hits[j].push(pt);
                    }
                }
            }
        }
    }
    for (i, pts) in hits.into_iter().enumerate() {
        if let RoutedGeometry::OpticalWdm(g) = &mut geoms[i] {
            let mut sorted = pts;
            sorted.sort_by(|u, v| u.0.total_cmp(&v.0).then_with(|| u.1.total_cmp(&v.1)));
            g.crossing_count = sorted.len();
            g.crossing_points_um = sorted;
        }
    }
}

pub(crate) fn route_all(spec: &SpatialDieSpec) -> Result<Vec<RoutedSpatialLink>, SpatialLinkError> {
    let mut work = 0_u64;
    let mut geoms = Vec::with_capacity(spec.links.len());
    for link in &spec.links {
        work = work.saturating_add(link.lanes as u64 + 1);
        let geom = match link.kind {
            SpatialLinkType::SyncWire => {
                RoutedGeometry::SyncWire(route_sync_wire(link, &spec.rules)?)
            }
            SpatialLinkType::HybridBond => {
                RoutedGeometry::HybridBond(route_hybrid_bond(link, &spec.rules)?)
            }
            SpatialLinkType::SerDes => RoutedGeometry::SerDes(route_serdes(link, &spec.rules)?),
            SpatialLinkType::OpticalWdm => {
                RoutedGeometry::OpticalWdm(route_optical_wdm(link, &spec.rules)?)
            }
        };
        geoms.push(geom);
    }
    populate_optical_crossings(&mut geoms);
    recant_meter::charge(recant_meter::Unit::Route, work);
    let mut routed = Vec::with_capacity(spec.links.len());
    for (link, geometry) in spec.links.iter().zip(geoms) {
        let parasitics = extract_link(link, &geometry, &spec.rules)?;
        routed.push(RoutedSpatialLink {
            spec: link.clone(),
            geometry,
            parasitics,
        });
    }
    Ok(routed)
}
