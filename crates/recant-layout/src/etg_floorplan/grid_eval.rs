#![doc = "ASAP7 grid validation, exact ETG/HPWL/2-way-cut hypergraph evaluation, and congestion blind-spot detection."]

use std::collections::{BTreeMap, BTreeSet};

use crate::rules::Rules;
use crate::spatial_links::{SpatialLinkRules, TierCoord};

use super::hull::{
    Point2D, etg_wire_capacity_bit_um, hpwl_bit_um, hull_perimeter, single_axis_span_bit_um,
};
use super::{EtgError, HypergraphSpec, MAX_HYPEREDGES, MAX_MACROS, MAX_TIERS, Result};

#[doc = "Physical metrics evaluated from a verified legal placement on the ASAP7 grid."]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HypergraphMetrics {
    #[doc = "Total ETG wire capacity 0.5 * Perim(ConvHull) * log2(d) across all nets, bit-um."]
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
    #[doc = "Minimum balanced 2-way axis bisection cut width in logical bits."]
    pub min_bisection_cut_bits: u32,
    #[doc = "Count of k >= 3 hyperedges uncut by the global 2-way min-cut bisection."]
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
}

#[doc = "A concrete k >= 3 hyperedge illustrating routing congestion missed by 2-way min-cut."]
#[derive(Clone, Debug, PartialEq)]
pub struct BlindspotNet {
    #[doc = "Hyperedge identifier."]
    pub net_id: String,
    #[doc = "Terminal count k >= 3."]
    pub terminal_count: usize,
    #[doc = "Logical bit width log2(d)."]
    pub bit_width: u16,
    #[doc = "True if global 2-way min-cut bisection assigns zero cut to this hyperedge."]
    pub uncut_by_global_bisection: bool,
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
        if !(1..=MAX_TIERS).contains(&spec.tiers)
            || spec.tiles_per_axis == 0
            || spec.tiles_per_axis > 32
            || spec.track_capacity == 0
            || spec.iterations == 0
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

    pub fn centre(&self, i: usize, s: Site) -> Point2D {
        let x2 = 2 * s.x + self.sizes[i].w;
        let y2 = 2 * s.y + self.sizes[i].h;
        Point2D::new(x2 as f64 * self.pitch * 0.5, y2 as f64 * self.pitch * 0.5)
    }

    fn bisection_axes(&self, centres: &[Point2D]) -> (f64, f64, bool, u32) {
        let n_m = centres.len();
        let mut xs: Vec<f64> = centres.iter().map(|c| c.x_um).collect();
        let mut ys: Vec<f64> = centres.iter().map(|c| c.y_um).collect();
        xs.sort_by(f64::total_cmp);
        ys.sort_by(f64::total_cmp);
        let cut_x = 0.5 * (xs[(n_m - 1) / 2] + xs[n_m / 2]);
        let cut_y = 0.5 * (ys[(n_m - 1) / 2] + ys[n_m / 2]);
        let (mut cx_bits, mut cy_bits) = (0_u32, 0_u32);
        for (he, members) in self.spec.hyperedges.iter().zip(&self.edges) {
            if members.iter().any(|&i| centres[i].x_um < cut_x)
                && members.iter().any(|&i| centres[i].x_um >= cut_x)
            {
                cx_bits = cx_bits.saturating_add(u32::from(he.bit_width));
            }
            if members.iter().any(|&i| centres[i].y_um < cut_y)
                && members.iter().any(|&i| centres[i].y_um >= cut_y)
            {
                cy_bits = cy_bits.saturating_add(u32::from(he.bit_width));
            }
        }
        (cut_x, cut_y, cx_bits <= cy_bits, cx_bits.min(cy_bits))
    }

    pub fn score(&self, sites: &[Site]) -> Result<(HypergraphMetrics, f64)> {
        let n_m = sites.len();
        let centres: Vec<Point2D> = (0..n_m).map(|i| self.centre(i, sites[i])).collect();
        let (cut_x, cut_y, use_x_cut, min_bisection_cut_bits) = self.bisection_axes(&centres);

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

        let mut m = HypergraphMetrics {
            min_bisection_cut_bits,
            ..HypergraphMetrics::default()
        };
        let mut weighted_etg = 0.0_f64;

        for (he, members) in self.spec.hyperedges.iter().zip(&self.edges) {
            let pts: Vec<Point2D> = members.iter().map(|&idx| centres[idx]).collect();
            let etg = etg_wire_capacity_bit_um(&pts, he.bit_width)?;
            let hpwl = hpwl_bit_um(&pts, he.bit_width)?;
            let span_1d = single_axis_span_bit_um(&pts, he.bit_width)?;
            m.total_etg_bit_um += etg;
            m.total_hpwl_bit_um += hpwl;
            weighted_etg += etg * he.weight;
            if members.len() >= 3 {
                m.k3_etg_bit_um += etg;
                m.k3_hpwl_bit_um += hpwl;
                m.k3_single_axis_span_bit_um += span_1d;
                m.k3_etg_excess_over_2way_bit_um += (etg - span_1d).max(0.0);
                let is_cut = if use_x_cut {
                    pts.iter().any(|p| p.x_um < cut_x) && pts.iter().any(|p| p.x_um >= cut_x)
                } else {
                    pts.iter().any(|p| p.y_um < cut_y) && pts.iter().any(|p| p.y_um >= cut_y)
                };
                if !is_cut {
                    m.uncut_k3_blindspot_nets += 1;
                    m.uncut_k3_blindspot_bit_um += etg;
                }
            }
            let mean_x = pts.iter().map(|p| p.x_um).sum::<f64>() / pts.len() as f64;
            let mean_y = pts.iter().map(|p| p.y_um).sum::<f64>() / pts.len() as f64;
            let (hc, hr) = tile_coord(Point2D::new(mean_x, mean_y));
            let base = usize::from(sites[members[0]].tier) * 2 * tiles * tiles;
            let lanes = u32::from(he.bit_width);
            for &p in &pts {
                let (tc, tr) = tile_coord(p);
                for x in tc.min(hc)..tc.max(hc) {
                    let slot = &mut demand[base + tr * tiles + x];
                    *slot = slot.saturating_add(lanes);
                }
                for y in tr.min(hr)..tr.max(hr) {
                    let slot = &mut demand[base + tiles * tiles + y * tiles + hc];
                    *slot = slot.saturating_add(lanes);
                }
            }
        }
        for tracks in demand {
            m.peak_tracks = m.peak_tracks.max(tracks);
            m.overflow_tracks += u64::from(tracks.saturating_sub(self.spec.track_capacity));
        }

        let tier_h = SpatialLinkRules::default().tier_thickness_um;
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
        Ok((m, total))
    }

    pub fn placement(&self, sites: &[Site]) -> Result<HypergraphPlacement> {
        let (metrics, total_cost) = self.score(sites)?;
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
        })
    }

    pub fn blindspots(&self, sites: &[Site]) -> Result<Vec<BlindspotNet>> {
        let centres: Vec<Point2D> = (0..sites.len()).map(|i| self.centre(i, sites[i])).collect();
        let (cut_x, cut_y, use_x, _) = self.bisection_axes(&centres);
        let mut out = Vec::new();
        for (he, members) in self.spec.hyperedges.iter().zip(&self.edges) {
            if members.len() < 3 {
                continue;
            }
            let pts: Vec<Point2D> = members.iter().map(|&i| centres[i]).collect();
            let is_cut = if use_x {
                pts.iter().any(|p| p.x_um < cut_x) && pts.iter().any(|p| p.x_um >= cut_x)
            } else {
                pts.iter().any(|p| p.y_um < cut_y) && pts.iter().any(|p| p.y_um >= cut_y)
            };
            let perim = hull_perimeter(&pts)?;
            let etg = 0.5 * perim * f64::from(he.bit_width);
            let s1 = single_axis_span_bit_um(&pts, he.bit_width)?;
            let ratio = if s1 > 1e-9 { etg / s1 } else { 1.0 };
            if !is_cut || ratio > 1.05 {
                out.push(BlindspotNet {
                    net_id: he.id.clone(),
                    terminal_count: members.len(),
                    bit_width: he.bit_width,
                    uncut_by_global_bisection: !is_cut,
                    hull_perimeter_um: perim,
                    etg_bit_um: etg,
                    single_axis_bit_um: s1,
                    multiway_inflation_ratio: ratio,
                });
            }
        }
        out.sort_by(|a, b| b.etg_bit_um.total_cmp(&a.etg_bit_um));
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

#[doc = "Evaluate exact ETG, HPWL, 2-way min-cut, congestion, and clock metrics for a legal placement."]
pub fn evaluate_placement(
    spec: &HypergraphSpec,
    origins: &BTreeMap<String, TierCoord>,
) -> Result<HypergraphPlacement> {
    let p = Problem::new(spec)?;
    let sites = p.import(origins)?;
    p.placement(&sites)
}
