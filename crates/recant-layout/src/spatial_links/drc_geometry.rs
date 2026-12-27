use super::drc_pairwise::{optical_crossings, verify_manhattan_polyline};
use super::geometry::polyline_length;
use super::{
    HybridBondGeometry, KeepoutBox, RoutedGeometry, SerDesGeometry, SpatialLinkAssembly,
    SpatialLinkError, SpatialLinkRules, SpatialLinkSpec, SpatialLinkType,
};

type Point = (f64, f64);

fn connects(points: &[Point], spec: &SpatialLinkSpec) -> bool {
    points.first() == Some(&(spec.src.x_um, spec.src.y_um))
        && points.last() == Some(&(spec.dst.x_um, spec.dst.y_um))
}

fn valid_stack(g: &HybridBondGeometry, spec: &SpatialLinkSpec, r: &SpatialLinkRules) -> bool {
    let ov = spec.overrides;
    let cols = (spec.lanes as f64).sqrt().ceil() as usize;
    let rows = spec.lanes.div_ceil(cols);
    if g.tier_low != spec.src.tier.min(spec.dst.tier)
        || g.tier_high != spec.src.tier.max(spec.dst.tier)
        || g.tier_span != spec.src.tier_span(spec.dst)
        || g.bump_centers_um.len() != spec.lanes
        || (g.cols, g.rows) != (cols, rows)
        || g.bump_pitch_um != ov.bump_pitch_um.unwrap_or(r.hybrid_min_pitch_um)
        || g.tsv_diameter_um != ov.tsv_diameter_um.unwrap_or(r.hybrid_tsv_diameter_um)
        || g.tsv_diameter_um >= g.bump_pitch_um
        || g.koz_um != ov.koz_um.unwrap_or(r.hybrid_koz_um)
        || g.rdl_len_um != polyline_length(&g.rdl_points_um)
        || g.rdl_points_um.is_empty() != (spec.src.manhattan_um(spec.dst) <= 1e-12)
    {
        return false;
    }
    let (x0, y0) = g.bump_centers_um[0];
    let mut bounds = KeepoutBox::new(g.tier_low, x0, y0, x0, y0);
    for (i, &(x, y)) in g.bump_centers_um.iter().enumerate() {
        let dx = i % cols;
        let dy = i / cols;
        let expected_x = spec.dst.x_um + (dx as f64 - 0.5 * (cols - 1) as f64) * g.bump_pitch_um;
        let expected_y = spec.dst.y_um + (dy as f64 - 0.5 * (rows - 1) as f64) * g.bump_pitch_um;
        if !x.is_finite()
            || !y.is_finite()
            || (x - expected_x).abs() > 1e-9
            || (y - expected_y).abs() > 1e-9
        {
            return false;
        }
        bounds.x0_um = bounds.x0_um.min(x);
        bounds.x1_um = bounds.x1_um.max(x);
        bounds.y0_um = bounds.y0_um.min(y);
        bounds.y1_um = bounds.y1_um.max(y);
    }
    let array = bounds.expand(0.5 * g.tsv_diameter_um);
    let koz = array.expand(g.koz_um);
    array == g.array_bbox_um
        && koz == g.koz_bbox_um
        && array.is_valid_in(r.die_width_um, r.die_height_um, r.tier_count)
        && koz.is_valid_in(r.die_width_um, r.die_height_um, r.tier_count)
}

fn offset_at(a: Point, b: Point, origin: Point, pin: Point, offset: f64) -> bool {
    let delta = (pin.0 - origin.0, pin.1 - origin.1);
    let expected = if (a.0 - b.0).abs() <= 1e-12 {
        ((a.1 - b.1).signum() * offset, 0.0)
    } else {
        (0.0, (b.0 - a.0).signum() * offset)
    };
    (delta.0 - expected.0).abs() <= 1e-9 && (delta.1 - expected.1).abs() <= 1e-9
}

fn valid_bundle(g: &SerDesGeometry, spec: &SpatialLinkSpec, r: &SpatialLinkRules) -> bool {
    let line = &g.centerline_um;
    if g.lanes_geom.len() != spec.lanes
        || g.shield_spacing_um
            != spec
                .overrides
                .shield_spacing_um
                .unwrap_or(r.serdes_shield_spacing_um)
        || !g.lane_pitch_um.is_finite()
        || g.lane_pitch_um < r.serdes_lane_pitch_um
    {
        return false;
    }
    let gap = (0.15 * r.serdes_lane_pitch_um).min(1.0);
    let last = line.len() - 1;
    let mut max_skew = 0.0_f64;
    let mut sum = 0.0;
    for (i, lane) in g.lanes_geom.iter().enumerate() {
        let center = (i as f64 - 0.5 * (spec.lanes - 1) as f64) * g.lane_pitch_um;
        for (trace, offset) in [
            (&lane.p_points_um, center + gap),
            (&lane.n_points_um, center - gap),
        ] {
            if trace.len() < 2
                || !offset_at(line[0], line[1], line[0], trace[0], offset)
                || !offset_at(
                    line[last - 1],
                    line[last],
                    line[last],
                    trace[trace.len() - 1],
                    offset,
                )
            {
                return false;
            }
        }
        let p = polyline_length(&lane.p_points_um);
        let n = polyline_length(&lane.n_points_um);
        let skew = (p - n).abs();
        if lane.lane_index != i || lane.len_p_um != p || lane.len_n_um != n || lane.skew_um != skew
        {
            return false;
        }
        sum += 0.5 * (p + n);
        max_skew = max_skew.max(skew);
    }
    g.len_um == sum / spec.lanes as f64 && g.max_intra_pair_skew_um == max_skew
}

pub(super) fn verify_route(
    assembly: &SpatialLinkAssembly,
    idx: usize,
) -> Result<(), SpatialLinkError> {
    let link = &assembly.links[idx];
    let spec = &link.spec;
    let r = &assembly.rules;
    let ov = spec.overrides;
    let (kind, tier, path) = match &link.geometry {
        RoutedGeometry::SyncWire(g) => (SpatialLinkType::SyncWire, g.tier, &g.points_um),
        RoutedGeometry::HybridBond(g) => {
            (SpatialLinkType::HybridBond, spec.src.tier, &g.rdl_points_um)
        }
        RoutedGeometry::SerDes(g) => (SpatialLinkType::SerDes, g.tier, &g.centerline_um),
        RoutedGeometry::OpticalWdm(g) => (SpatialLinkType::OpticalWdm, g.tier, &g.points_um),
    };
    if spec.kind != kind || spec.src.tier != tier {
        return Err(SpatialLinkError::Invalid(format!(
            "wrong geometry class or tier on {}",
            spec.name
        )));
    }
    if kind != SpatialLinkType::HybridBond || !path.is_empty() {
        verify_manhattan_polyline(path, r, &spec.name)?;
        if !connects(path, spec) {
            return Err(SpatialLinkError::Invalid(format!(
                "disconnected endpoints on {}",
                spec.name
            )));
        }
    }
    let valid = match &link.geometry {
        RoutedGeometry::SyncWire(g) => {
            let width = ov.wire_width_um.unwrap_or(r.wire_width_um);
            let bus = spec.lanes as f64 * width + (spec.lanes - 1) as f64 * r.wire_min_spacing_um;
            g.wire_width_um == width
                && bus.is_finite()
                && g.bus_width_um == bus
                && g.via_count == path.len()
                && g.len_um == polyline_length(path)
                && g.segments.len() == path.len() - 1
                && g.segments.iter().zip(path.windows(2)).all(|(s, p)| {
                    s.start_um == p[0]
                        && s.end_um == p[1]
                        && s.layer == if s.is_horizontal() { "M5" } else { "M6" }
                })
        }
        RoutedGeometry::HybridBond(g) => valid_stack(g, spec, r),
        RoutedGeometry::SerDes(g) => valid_bundle(g, spec, r),
        RoutedGeometry::OpticalWdm(g) => {
            let expected = optical_crossings(assembly, idx, tier, path);
            g.crossing_count == expected.len()
                && g.crossing_points_um == expected
                && g.bend_radius_um == ov.bend_radius_um.unwrap_or(r.wdm_min_bend_radius_um)
                && g.mrr_keepout_um == r.wdm_mrr_keepout_um
                && g.len_um == polyline_length(path)
                && g.bend_count == path.len() - 2
        }
    };
    if !valid {
        return Err(SpatialLinkError::Invalid(format!(
            "inconsistent routed geometry on {}",
            spec.name
        )));
    }
    Ok(())
}
