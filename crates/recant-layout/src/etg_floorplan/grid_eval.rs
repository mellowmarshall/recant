#![doc = "ASAP7 grid validation, exact i128-DBU coordinates, ETG/HPWL/2D-FM blind-spot evaluation, and tile-grid channel demand."]

use std::collections::{BTreeMap, BTreeSet};

use crate::rules::Rules;
use crate::spatial_links::{SpatialLinkRules, TierCoord};

use super::hull::{
    Point2D, etg_wire_capacity_bit_um, hpwl_bit_um, hull_perimeter, single_axis_span_bit_um,
};
use super::{
    EtgError, HypergraphSpec, MAX_HYPEREDGES, MAX_ITERATIONS, MAX_MACROS, MAX_TIERS, Result,
};

#[doc = "Physical metrics evaluated from a verified legal placement on the ASAP7 grid."]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HypergraphMetrics {
    #[doc = "Total ETG wire capacity 0.5 * Perim(ConvHull) * log2(d) + vertical 3D span across all nets, bit-um."]
    pub total_etg_bit_um: f64,
    #[doc = "ETG wire capacity across k >= 3 multi-way hyperedges only, bit-um."]
    pub k3_etg_bit_um: f64,
    #[doc = "Total HPWL * log2(d) across all nets, bit-um."]
    pub total_hpwl_bit_um: f64,
    #[doc = "Total HPWL * log2(d) across k >= 3 hyperedges, bit-um."]
    pub k3_hpwl_bit_um: f64,
    #[doc = "Sum of 1D single-axis projection spans max(dx, dy) * log2(d) for k >= 3 nets, bit-um."]
    pub k3_single_axis_span_bit_um: f64,
    #[doc = "Multi-way ETG capacity exceeding 1D 2-way projection bounds on k >= 3 nets, bit-um."]
    pub k3_etg_excess_over_2way_bit_um: f64,
    #[doc = "Root 2-way bipartition cut width in logical bits (on the active partition cut)."]
    pub root_cut_bits: u32,
    #[doc = "Count of k >= 3 hyperedges uncut by the root 2-way bipartition."]
    pub uncut_k3_blindspot_nets: usize,
    #[doc = "Total ETG wire capacity hidden inside uncut k >= 3 blind-spot nets, bit-um."]
    pub uncut_k3_blindspot_bit_um: f64,
    #[doc = "Maximum demand on any routing channel boundary in tracks."]
    pub peak_tracks: u32,
    #[doc = "Sum of excess tracks above capacity across all routing channels."]
    pub overflow_tracks: u64,
    #[doc = "Pairwise 3D thermal coupling metric in mW^2/um."]
    pub thermal_coupling: f64,
    #[doc = "Total coordinate-derived 4-phase clock wirelength across placed macros, um."]
    pub clock_wirelength_um: f64,
    #[doc = "Number of macros placed on each silicon tier [tier0, tier1]."]
    pub tier_counts: [usize; 2],
}

#[doc = "A concrete k >= 3 hyperedge illustrating routing congestion missed by the root 2-way FM cut."]
#[derive(Clone, Debug, PartialEq)]
pub struct BlindspotNet {
    #[doc = "Hyperedge identifier."]
    pub net_id: String,
    #[doc = "Terminal count k >= 3."]
    pub terminal_count: usize,
    #[doc = "Logical bit width log2(d)."]
    pub bit_width: u16,
    #[doc = "True if the root 2-way FM bipartition assigns zero cut to this hyperedge."]
    pub uncut_by_root_fm: bool,
    #[doc = "2D convex-hull perimeter in um."]
    pub hull_perimeter_um: f64,
    #[doc = "ETG wire capacity lower bound in bit-um."]
    pub etg_bit_um: f64,
    #[doc = "Single-axis 2-way cut projection span in bit-um."]
    pub single_axis_bit_um: f64,
    #[doc = "Ratio etg_bit_um / single_axis_bit_um (1.0 for collinear, up to 2.0 for 2D spread)."]
    pub multiway_inflation_ratio: f64,
}

#[doc = "A scored legal placement of every macro on the ASAP7 database grid."]
#[derive(Clone, Debug, PartialEq)]
pub struct HypergraphPlacement {
    #[doc = "Lower-left macro origins in micrometres and zero-based tiers."]
    pub origins: BTreeMap<String, TierCoord>,
    #[doc = "Full physical metrics computed from placed coordinates."]
    pub metrics: HypergraphMetrics,
    #[doc = "Composite ETG floorplan objective minimized by the pass."]
    pub total_cost: f64,
    #[doc = "Peak traversed routing-channel track demand per hyperedge (in spec.hyperedges order)."]
    pub net_peak_demand_tracks: Vec<u32>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Ord, PartialOrd)]
pub(super) struct Site {
    pub tier: u8,
    pub y: i64,
    pub x: i64,
}

#[derive(Clone, Copy)]
pub(super) struct Size {
    pub w: i64,
    pub h: i64,
}

pub(super) struct Problem<'a> {
    pub spec: &'a HypergraphSpec,
    pub pitch: f64,
    pub die: Size,
    pub sizes: Vec<Size>,
    pub edges: Vec<Vec<usize>>,
}

fn units(value: f64, pitch: f64) -> Result<f64> {
    let db = value / pitch;
    if !db.is_finite() || db < 0.0 || db.round() > f64::from(i32::MAX) {
        return Err(EtgError::Invalid("coordinate"));
    }
    let nearest = db.round();
    Ok(
        if (db - nearest).abs() <= 4.0 * f64::EPSILON * db.abs().max(1.0) {
            nearest
        } else {
            db
        },
    )
}

fn dimensions(width: f64, height: f64, pitch: f64, round: fn(f64) -> f64) -> Result<Size> {
    let w = round(units(width, pitch)?) as i64;
    let h = round(units(height, pitch)?) as i64;
    if w <= 0 || h <= 0 || w > i64::from(i32::MAX) || h > i64::from(i32::MAX) {
        return Err(EtgError::Invalid("dimensions"));
    }
    Ok(Size { w, h })
}

impl<'a> Problem<'a> {
    pub fn new(spec: &'a HypergraphSpec) -> Result<Self> {
        if spec.macros.is_empty() || spec.macros.len() > MAX_MACROS {
            return Err(EtgError::Limit("macros"));
        }
        if spec.hyperedges.len() > MAX_HYPEREDGES {
            return Err(EtgError::Limit("hyperedges"));
        }
        if spec.iterations == 0 || spec.iterations > MAX_ITERATIONS {
            return Err(EtgError::Limit("iterations"));
        }
        if !(1..=MAX_TIERS).contains(&spec.tiers)
            || spec.tiles_per_axis == 0
            || spec.tiles_per_axis > 32
            || spec.track_capacity == 0
        {
            return Err(EtgError::Invalid("spec_bounds"));
        }
        let w = spec.weights;
        let ws = [w.etg_perimeter, w.congestion, w.thermal, w.clock_wire];
        if ws.iter().any(|v| !v.is_finite() || *v < 0.0) || ws.iter().all(|v| *v == 0.0) {
            return Err(EtgError::Invalid("weights"));
        }
        let pitch = Rules::asap7().dbu.um();
        let die = dimensions(spec.die_width_um, spec.die_height_um, pitch, f64::floor)?;
        let mut ids = BTreeMap::new();
        let mut sizes = Vec::with_capacity(spec.macros.len());
        let mut area = 0_i128;
        for (i, m) in spec.macros.iter().enumerate() {
            if m.id.trim().is_empty() || ids.insert(m.id.as_str(), i).is_some() {
                return Err(EtgError::Invalid("macro_id"));
            }
            if !m.power_mw.is_finite() || m.power_mw < 0.0 {
                return Err(EtgError::Invalid("power_mw"));
            }
            if m.intrinsic_phase_cap_ff
                .iter()
                .any(|&c| !c.is_finite() || c < 0.0)
            {
                return Err(EtgError::Invalid("intrinsic_phase_cap_ff"));
            }
            if m.fixed_phase_rotation.is_some_and(|r| r >= 4) {
                return Err(EtgError::Invalid("fixed_phase_rotation"));
            }
            if m.fixed_tier.is_some_and(|t| t >= spec.tiers) {
                return Err(EtgError::TierConflict);
            }
            let sz = dimensions(m.width_um, m.height_um, pitch, f64::ceil)?;
            area += i128::from(sz.w) * i128::from(sz.h);
            if sz.w > die.w
                || sz.h > die.h
                || area > i128::from(die.w) * i128::from(die.h) * i128::from(spec.tiers)
            {
                return Err(EtgError::NoPacking);
            }
            sizes.push(sz);
        }
        let mut edge_ids = BTreeSet::new();
        let mut edges = Vec::with_capacity(spec.hyperedges.len());
        for he in &spec.hyperedges {
            if he.id.trim().is_empty() || !edge_ids.insert(he.id.as_str()) {
                return Err(EtgError::Invalid("hyperedge_id"));
            }
            if he.terminals.len() < 2
                || he.bit_width == 0
                || !he.weight.is_finite()
                || he.weight <= 0.0
            {
                return Err(EtgError::Invalid("hyperedge"));
            }
            let mut members = Vec::with_capacity(he.terminals.len());
            let mut seen = BTreeSet::new();
            for tid in &he.terminals {
                let idx = *ids.get(tid.as_str()).ok_or(EtgError::Invalid("terminal"))?;
                if seen.insert(idx) {
                    members.push(idx);
                }
            }
            if members.len() < 2 {
                return Err(EtgError::Invalid("degenerate_hyperedge"));
            }
            edges.push(members);
        }
        Ok(Self {
            spec,
            pitch,
            die,
            sizes,
            edges,
        })
    }

    pub fn import(&self, origins: &BTreeMap<String, TierCoord>) -> Result<Vec<Site>> {
        if origins.len() != self.sizes.len() {
            return Err(EtgError::InvalidPlacement);
        }
        let grid = |v| {
            let db = units(v, self.pitch).map_err(|_| EtgError::InvalidPlacement)?;
            if db.fract() != 0.0 {
                return Err(EtgError::InvalidPlacement);
            }
            Ok(db as i64)
        };
        let mut sites = Vec::with_capacity(self.sizes.len());
        for m in &self.spec.macros {
            let p = origins.get(&m.id).ok_or(EtgError::InvalidPlacement)?;
            sites.push(Site {
                tier: p.tier,
                x: grid(p.x_um)?,
                y: grid(p.y_um)?,
            });
        }
        self.check(&sites)?;
        Ok(sites)
    }

    pub fn check(&self, sites: &[Site]) -> Result<()> {
        for (i, &a) in sites.iter().enumerate() {
            let sz = self.sizes[i];
            if a.tier >= self.spec.tiers
                || self.spec.macros[i].fixed_tier.is_some_and(|t| t != a.tier)
            {
                return Err(EtgError::TierConflict);
            }
            if a.x < 0 || a.y < 0 || a.x + sz.w > self.die.w || a.y + sz.h > self.die.h {
                return Err(EtgError::InvalidPlacement);
            }
            for (j, &b) in sites[..i].iter().enumerate() {
                if a.tier == b.tier
                    && a.x < b.x + self.sizes[j].w
                    && b.x < a.x + sz.w
                    && a.y < b.y + self.sizes[j].h
                    && b.y < a.y + sz.h
                {
                    return Err(EtgError::Overlap);
                }
            }
        }
        Ok(())
    }

    pub fn centre_du2(&self, i: usize, s: Site) -> (i128, i128) {
        (
            2 * i128::from(s.x) + i128::from(self.sizes[i].w),
            2 * i128::from(s.y) + i128::from(self.sizes[i].h),
        )
    }

    pub fn centre(&self, i: usize, s: Site) -> Point2D {
        let (x2, y2) = self.centre_du2(i, s);
        Point2D::new(x2 as f64 * self.pitch * 0.5, y2 as f64 * self.pitch * 0.5)
    }

    fn geometric_bisection_side(&self, sites: &[Site]) -> Vec<bool> {
        let n = sites.len();
        let mut order: Vec<usize> = (0..n).collect();
        order.sort_by(|&a, &b| {
            let ca = self.centre_du2(a, sites[a]);
            let cb = self.centre_du2(b, sites[b]);
            ca.0.cmp(&cb.0)
                .then(ca.1.cmp(&cb.1))
                .then(self.spec.macros[a].id.cmp(&self.spec.macros[b].id))
        });
        let mut side = vec![false; n];
        for &idx in &order[n / 2..] {
            side[idx] = true;
        }
        side
    }

    pub fn score_with_cut(
        &self,
        sites: &[Site],
        root_side: Option<&[bool]>,
    ) -> Result<(HypergraphMetrics, f64, Vec<u32>)> {
        let n_m = sites.len();
        let centres: Vec<Point2D> = (0..n_m).map(|i| self.centre(i, sites[i])).collect();
        let fallback_side;
        let active_side = match root_side {
            Some(s) if s.len() == n_m => s,
            _ => {
                fallback_side = self.geometric_bisection_side(sites);
                &fallback_side
            }
        };

        let tiles = usize::from(self.spec.tiles_per_axis);
        let mut demand = vec![0_u32; usize::from(self.spec.tiers) * 2 * tiles * tiles];
        let tile_coord = |p: Point2D| -> (usize, usize) {
            let col = ((p.x_um / self.spec.die_width_um) * tiles as f64)
                .floor()
                .clamp(0.0, (tiles - 1) as f64) as usize;
            let row = ((p.y_um / self.spec.die_height_um) * tiles as f64)
                .floor()
                .clamp(0.0, (tiles - 1) as f64) as usize;
            (col, row)
        };

        let mut tier_counts = [0_usize; 2];
        for s in sites {
            if usize::from(s.tier) < 2 {
                tier_counts[usize::from(s.tier)] += 1;
            }
        }

        let mut m = HypergraphMetrics {
            tier_counts,
            ..HypergraphMetrics::default()
        };
        let tier_h = SpatialLinkRules::default().tier_thickness_um;
        let mut weighted_etg = 0.0_f64;
        let mut traversed: Vec<Vec<usize>> = Vec::with_capacity(self.edges.len());

        for (he, members) in self.spec.hyperedges.iter().zip(&self.edges) {
            let pts: Vec<Point2D> = members.iter().map(|&idx| centres[idx]).collect();
            let min_t = members.iter().map(|&i| sites[i].tier).min().unwrap_or(0);
            let max_t = members.iter().map(|&i| sites[i].tier).max().unwrap_or(0);
            let vertical_bit_um = f64::from(max_t - min_t) * tier_h * f64::from(he.bit_width);
            let etg = etg_wire_capacity_bit_um(&pts, he.bit_width)? + vertical_bit_um;
            let hpwl = hpwl_bit_um(&pts, he.bit_width)? + vertical_bit_um;
            let span_1d = single_axis_span_bit_um(&pts, he.bit_width)?;
            let is_cut =
                members.iter().any(|&i| !active_side[i]) && members.iter().any(|&i| active_side[i]);
            if is_cut {
                m.root_cut_bits = m.root_cut_bits.saturating_add(u32::from(he.bit_width));
            }
            m.total_etg_bit_um += etg;
            m.total_hpwl_bit_um += hpwl;
            weighted_etg += etg * he.weight;
            if members.len() >= 3 {
                m.k3_etg_bit_um += etg;
                m.k3_hpwl_bit_um += hpwl;
                m.k3_single_axis_span_bit_um += span_1d;
                m.k3_etg_excess_over_2way_bit_um += (etg - span_1d).max(0.0);
                if !is_cut {
                    m.uncut_k3_blindspot_nets += 1;
                    m.uncut_k3_blindspot_bit_um += etg;
                }
            }
            let mean_x = pts.iter().map(|p| p.x_um).sum::<f64>() / pts.len() as f64;
            let mean_y = pts.iter().map(|p| p.y_um).sum::<f64>() / pts.len() as f64;
            let (hc, hr) = tile_coord(Point2D::new(mean_x, mean_y));
            let lanes = u32::from(he.bit_width);
            let mut net_slots = Vec::new();
            for (&idx, &p) in members.iter().zip(&pts) {
                let base = usize::from(sites[idx].tier) * 2 * tiles * tiles;
                let (tc, tr) = tile_coord(p);
                for x in tc.min(hc)..tc.max(hc) {
                    let s_idx = base + tr * tiles + x;
                    demand[s_idx] = demand[s_idx].saturating_add(lanes);
                    net_slots.push(s_idx);
                }
                for y in tr.min(hr)..tr.max(hr) {
                    let s_idx = base + tiles * tiles + y * tiles + hc;
                    demand[s_idx] = demand[s_idx].saturating_add(lanes);
                    net_slots.push(s_idx);
                }
            }
            traversed.push(net_slots);
        }

        let net_peak_demand: Vec<u32> = traversed
            .iter()
            .zip(&self.spec.hyperedges)
            .map(|(slots, he)| {
                slots
                    .iter()
                    .map(|&s_idx| demand[s_idx])
                    .max()
                    .unwrap_or(u32::from(he.bit_width))
            })
            .collect();

        for tracks in demand {
            m.peak_tracks = m.peak_tracks.max(tracks);
            m.overflow_tracks += u64::from(tracks.saturating_sub(self.spec.track_capacity));
        }

        for i in 0..n_m {
            for j in 0..i {
                let d_xy = centres[i].dist(centres[j]);
                let dz = f64::from(sites[i].tier.abs_diff(sites[j].tier)) * tier_h;
                m.thermal_coupling += (self.spec.macros[i].power_mw * self.spec.macros[j].power_mw)
                    / (d_xy.hypot(dz) + tier_h);
            }
        }

        let mut island_max_x: BTreeMap<usize, f64> = BTreeMap::new();
        for (i, s) in sites.iter().enumerate() {
            let rx = (s.x + self.sizes[i].w) as f64 * self.pitch;
            let entry = island_max_x
                .entry(self.spec.macros[i].island_group)
                .or_insert(0.0);
            *entry = entry.max(rx);
        }
        for (i, c) in centres.iter().enumerate() {
            let spine_x = island_max_x[&self.spec.macros[i].island_group] + 4.0;
            m.clock_wirelength_um += (spine_x - c.x_um).abs();
        }

        let w = self.spec.weights;
        let total = w.etg_perimeter * weighted_etg
            + w.congestion * m.overflow_tracks as f64
            + w.thermal * m.thermal_coupling
            + w.clock_wire * m.clock_wirelength_um;
        if !total.is_finite() {
            return Err(EtgError::NonFinite);
        }
        Ok((m, total, net_peak_demand))
    }

    pub fn placement(
        &self,
        sites: &[Site],
        root_side: Option<&[bool]>,
    ) -> Result<HypergraphPlacement> {
        let (metrics, total_cost, net_peak_demand_tracks) =
            self.score_with_cut(sites, root_side)?;
        let origins = self
            .spec
            .macros
            .iter()
            .zip(sites)
            .map(|(m, s)| {
                (
                    m.id.clone(),
                    TierCoord::new(s.tier, s.x as f64 * self.pitch, s.y as f64 * self.pitch),
                )
            })
            .collect();
        Ok(HypergraphPlacement {
            origins,
            metrics,
            total_cost,
            net_peak_demand_tracks,
        })
    }

    pub fn blindspots_for_cut(
        &self,
        sites: &[Site],
        root_side: &[bool],
    ) -> Result<Vec<BlindspotNet>> {
        let centres: Vec<Point2D> = (0..sites.len()).map(|i| self.centre(i, sites[i])).collect();
        let mut out = Vec::new();
        for (he, members) in self.spec.hyperedges.iter().zip(&self.edges) {
            if members.len() < 3 {
                continue;
            }
            let pts: Vec<Point2D> = members.iter().map(|&i| centres[i]).collect();
            let is_cut =
                members.iter().any(|&i| !root_side[i]) && members.iter().any(|&i| root_side[i]);
            let perim = hull_perimeter(&pts)?;
            let etg = 0.5 * perim * f64::from(he.bit_width);
            let s1 = single_axis_span_bit_um(&pts, he.bit_width)?;
            let ratio = if s1 > 1e-9 { etg / s1 } else { 1.0 };
            if !is_cut || ratio > 1.05 {
                out.push(BlindspotNet {
                    net_id: he.id.clone(),
                    terminal_count: members.len(),
                    bit_width: he.bit_width,
                    uncut_by_root_fm: !is_cut,
                    hull_perimeter_um: perim,
                    etg_bit_um: etg,
                    single_axis_bit_um: s1,
                    multiway_inflation_ratio: ratio,
                });
            }
        }
        out.sort_by(|a, b| {
            b.etg_bit_um
                .total_cmp(&a.etg_bit_um)
                .then(a.net_id.cmp(&b.net_id))
        });
        Ok(out)
    }
}

#[doc = "Validate a placement against die bounds, ASAP7 grid alignment, tiers, and non-overlap."]
pub fn verify_placement(
    spec: &HypergraphSpec,
    origins: &BTreeMap<String, TierCoord>,
) -> Result<()> {
    Problem::new(spec)?.import(origins).map(|_| ())
}

#[doc = "Evaluate exact ETG, HPWL, congestion, and clock metrics for a legal placement."]
pub fn evaluate_placement(
    spec: &HypergraphSpec,
    origins: &BTreeMap<String, TierCoord>,
) -> Result<HypergraphPlacement> {
    let p = Problem::new(spec)?;
    let sites = p.import(origins)?;
    p.placement(&sites, None)
}
