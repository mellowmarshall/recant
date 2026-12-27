use super::geometry::{Problem, Site};
use super::{FloorplanError, Metrics, Placement, Result};
use crate::spatial_links::{
    LinkPiSegment, SpatialLinkRules, SpatialLinkType, TierCoord, extract::pi_elmore_ps,
};

#[doc = "Relative cost per lane. Parallel electrical buses have the strongest locality preference."]
fn fabric(link: SpatialLinkType) -> f64 {
    match link {
        SpatialLinkType::SyncWire => 1.,
        SpatialLinkType::HybridBond => 1.5,
        SpatialLinkType::SerDes => 0.5,
        SpatialLinkType::OpticalWdm => 0.25,
    }
}

#[doc = "Manhattan Pi ladder with one via at each wire endpoint and elbow. Uniform lines collapse to one Pi for Elmore delay."]
fn parasitics(
    link: SpatialLinkType,
    dx: f64,
    dy: f64,
    rules: &SpatialLinkRules,
) -> Result<(f64, f64)> {
    let mut segments = [LinkPiSegment {
        from: 0,
        to: 0,
        r_ohm: 0.,
        half_c_ff: 0.,
    }; 5];
    let mut count = 0;
    let mut cap = 0.;
    let mut push = |r_ohm, c_ff| {
        cap += c_ff;
        segments[count] = LinkPiSegment {
            from: count,
            to: count + 1,
            r_ohm,
            half_c_ff: c_ff / 2.,
        };
        count += 1;
    };
    let len = dx + dy;
    let wire_r = rules.wire_sheet_r_ohm_per_sq / rules.wire_width_um;
    let load = match link {
        SpatialLinkType::SyncWire => {
            push(rules.wire_via_r_ohm, 0.);
            for length in [dx, dy] {
                if length > 0. {
                    push(length * wire_r, length * rules.wire_cap_ff_per_um);
                    push(rules.wire_via_r_ohm, 0.);
                }
            }
            rules.wire_load_cap_ff
        }
        SpatialLinkType::HybridBond => {
            if len > 0. {
                push(len * wire_r, len * rules.wire_cap_ff_per_um);
            }
            push(rules.hybrid_bump_r_ohm, rules.hybrid_bump_c_ff);
            push(
                rules.tier_thickness_um * rules.hybrid_tsv_r_ohm_per_um,
                rules.tier_thickness_um * rules.hybrid_tsv_c_ff_per_um,
            );
            rules.hybrid_load_cap_ff
        }
        SpatialLinkType::SerDes => {
            push(
                len * rules.serdes_r_ohm_per_um,
                len * rules.serdes_c_ff_per_um,
            );
            push(rules.serdes_term_r_ohm, 0.);
            rules.wire_load_cap_ff
        }
        SpatialLinkType::OpticalWdm => {
            push(rules.wdm_modulator_r_ohm, rules.wdm_modulator_c_ff);
            rules.wdm_modulator_c_ff * 0.5
        }
    };
    let delay = pi_elmore_ps(&segments[..count], load).map_err(|_| FloorplanError::NonFinite)?;
    Ok((cap + load, delay))
}

#[derive(Clone, Copy)]
struct Centre {
    coord: TierCoord,
    column: usize,
    row: usize,
}

#[doc = "Charge each traversed boundary once on the source tier, first X then Y. Hybrid RDL ends at the destination column and row."]
fn route(demand: &mut [u32], n: usize, a: Centre, b: Centre, lanes: u32) {
    let base = usize::from(a.coord.tier) * 2 * n * n;
    for x in a.column.min(b.column)..a.column.max(b.column) {
        demand[base + a.row * n + x] += lanes;
    }
    for y in a.row.min(b.row)..a.row.max(b.row) {
        demand[base + n * n + y * n + b.column] += lanes;
    }
}

impl Problem<'_> {
    fn centre(&self, i: usize, site: Site) -> Centre {
        let tiles = i64::from(self.spec.tiles_per_axis);
        let x2 = 2 * site.x + self.sizes[i].w;
        let y2 = 2 * site.y + self.sizes[i].h;
        Centre {
            coord: TierCoord::new(
                site.tier,
                x2 as f64 * self.pitch / 2.,
                y2 as f64 * self.pitch / 2.,
            ),
            column: (x2 * tiles / (2 * self.die.w)) as usize,
            row: (y2 * tiles / (2 * self.die.h)) as usize,
        }
    }

    pub fn score(&self, sites: &[Site]) -> Result<(Metrics, f64)> {
        let rules = SpatialLinkRules::default();
        let centres: Vec<_> = sites
            .iter()
            .enumerate()
            .map(|(i, &s)| self.centre(i, s))
            .collect();
        let mut metrics = Metrics::default();
        let n = usize::from(self.spec.tiles_per_axis);
        let mut demand = vec![0; usize::from(self.spec.tiers) * 2 * n * n];
        for (net, &(i, j)) in self.spec.nets.iter().zip(&self.edges) {
            let (a, b) = (centres[i], centres[j]);
            route(&mut demand, n, a, b, u32::from(net.bus_width));
            let dx = (a.coord.x_um - b.coord.x_um).abs();
            let dy = (a.coord.y_um - b.coord.y_um).abs();
            let dz = f64::from(a.coord.tier_span(b.coord)) * rules.tier_thickness_um;
            let length = dx + dy + dz;
            let lanes = f64::from(net.bus_width);
            metrics.wirelength_um += length;
            metrics.weighted_wirelength_um += length * fabric(net.link) * lanes * net.weight;
            let (cap, delay) = parasitics(net.link, dx, dy, &rules)?;
            metrics.capacitance_ff += cap * lanes;
            metrics.elmore_ps += delay;
        }
        for tracks in demand {
            metrics.peak_tracks = metrics.peak_tracks.max(tracks);
            metrics.overflow_tracks += u64::from(tracks.saturating_sub(self.spec.track_capacity));
        }
        for (i, a) in centres.iter().enumerate() {
            for (j, b) in centres[..i].iter().enumerate() {
                let dx = a.coord.x_um - b.coord.x_um;
                let dy = a.coord.y_um - b.coord.y_um;
                let dz = f64::from(a.coord.tier_span(b.coord)) * rules.tier_thickness_um;
                let distance = (dx * dx + dy * dy + dz * dz).sqrt();
                let power = self.spec.islands[i].power_mw * self.spec.islands[j].power_mw;
                metrics.thermal_coupling += power / (distance + rules.tier_thickness_um);
            }
        }
        let w = self.spec.weights;
        let total = w.wirelength * metrics.weighted_wirelength_um
            + w.congestion * metrics.overflow_tracks as f64
            + w.thermal * metrics.thermal_coupling
            + w.delay * metrics.elmore_ps;
        if !total.is_finite() || !metrics.capacitance_ff.is_finite() {
            return Err(FloorplanError::NonFinite);
        }
        Ok((metrics, total))
    }

    pub fn placement(&self, sites: &[Site]) -> Result<Placement> {
        let (metrics, total_cost) = self.score(sites)?;
        let origins = self
            .spec
            .islands
            .iter()
            .zip(sites)
            .map(|(island, s)| {
                (
                    island.id.clone(),
                    TierCoord::new(s.tier, s.x as f64 * self.pitch, s.y as f64 * self.pitch),
                )
            })
            .collect();
        Ok(Placement {
            origins,
            metrics,
            total_cost,
        })
    }
}
