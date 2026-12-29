#![doc = "ASAP7 grid validation, fabric-legality checks, deterministic static packing, and exact ETG/HPWL/channel-demand evaluation."]

use std::collections::{BTreeMap, BTreeSet};

use crate::rules::Rules;
use crate::spatial_links::{SpatialLinkRules, SpatialLinkType, TierCoord};

use super::hull::{Point2D, hpwl_bit_um, hull_perimeter, single_axis_span_bit_um};
use super::{
    EtgError, HyperedgeKind, HypergraphSpec, MAX_HYPEREDGES, MAX_MACROS, MAX_TIERS, Result,
};

#[doc = "Aggregate static ETG, HPWL, 1D-excess, and routing-channel demand metrics on verified coordinates."]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HypergraphMetrics {
    #[doc = "Total ETG wire capacity (0.5 * Perim(ConvHull) + vertical 3D span) * log2(d) across all nets, bit-um."]
    pub total_etg_bit_um: f64,
    #[doc = "ETG wire capacity across k >= 3 multi-way hyperedges only, bit-um."]
    pub k3_etg_bit_um: f64,
    #[doc = "Total HPWL + vertical 3D span scaled by bit width across all nets, bit-um."]
    pub total_hpwl_bit_um: f64,
    #[doc = "Total HPWL + vertical 3D span across k >= 3 hyperedges, bit-um."]
    pub k3_hpwl_bit_um: f64,
    #[doc = "Sum of 1D single-axis projection spans + vertical 3D span on k >= 3 nets, bit-um."]
    pub k3_single_axis_span_bit_um: f64,
    #[doc = "Multi-way ETG wire capacity strictly exceeding 1D 2-way projection spans on k >= 3 nets, bit-um."]
    pub k3_etg_excess_over_2way_bit_um: f64,
    #[doc = "Count of k >= 3 multi-way hyperedges."]
    pub k3_net_count: usize,
    #[doc = "Maximum demand on any planar or vertical inter-tier routing channel boundary in tracks."]
    pub peak_tracks: u32,
    #[doc = "Sum of excess tracks above capacity across all planar and vertical channel boundaries."]
    pub overflow_tracks: u64,
    #[doc = "Number of macros placed on each silicon tier [tier0, tier1]."]
    pub tier_counts: [usize; 2],
}

#[doc = "Per-hyperedge static ETG, HPWL, 1D-excess, 3D vertical span, and channel demand analysis."]
#[derive(Clone, Debug, PartialEq)]
pub struct NetEtgAnalysis {
    #[doc = "Hyperedge identifier."]
    pub net_id: String,
    #[doc = "Semantic net category."]
    pub kind: HyperedgeKind,
    #[doc = "Physical interconnect fabric."]
    pub link: SpatialLinkType,
    #[doc = "Number of distinct connected macro terminals k."]
    pub terminal_count: usize,
    #[doc = "Logical word width log2(d) in bits."]
    pub bit_width: u16,
    #[doc = "2D Euclidean convex-hull perimeter of placed terminal centres in micrometres."]
    pub planar_perimeter_um: f64,
    #[doc = "Vertical 3D inter-tier span (max_tier - min_tier) * tier_thickness in micrometres."]
    pub vertical_span_um: f64,
    #[doc = "Total ETG wire capacity (0.5 * planar_perimeter + vertical_span) * bit_width in bit-um."]
    pub etg_bit_um: f64,
    #[doc = "HPWL + vertical span scaled by bit width in bit-um."]
    pub hpwl_bit_um: f64,
    #[doc = "Single-axis 1D projection span + vertical span scaled by bit width in bit-um."]
    pub single_axis_bit_um: f64,
    #[doc = "Multi-way ETG inflation ratio etg_bit_um / single_axis_bit_um (>= 1.0)."]
    pub multiway_inflation_ratio: f64,
    #[doc = "Peak planar or vertical routing-channel track demand encountered by this net."]
    pub peak_channel_demand_tracks: u32,
}

#[doc = "Complete static evaluation of a verified legal macro placement."]
#[derive(Clone, Debug, PartialEq)]
pub struct HypergraphEvaluation {
    #[doc = "Verified lower-left macro origins in micrometres and zero-based tiers."]
    pub origins: BTreeMap<String, TierCoord>,
    #[doc = "Aggregate ETG, HPWL, 1D-excess, and track-demand metrics."]
    pub metrics: HypergraphMetrics,
    #[doc = "Per-hyperedge ETG breakdown in spec.hyperedges declaration order."]
    pub nets: Vec<NetEtgAnalysis>,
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
    pub(super) fn new(spec: &'a HypergraphSpec) -> Result<Self> {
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
        {
            return Err(EtgError::Invalid("spec_bounds"));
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
            if he.terminals.len() < 2 || he.bit_width == 0 {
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

    fn import(&self, origins: &BTreeMap<String, TierCoord>) -> Result<Vec<Site>> {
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

    pub(super) fn check(&self, sites: &[Site]) -> Result<()> {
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
        for (he, members) in self.spec.hyperedges.iter().zip(&self.edges) {
            let min_t = members.iter().map(|&i| sites[i].tier).min().unwrap();
            let max_t = members.iter().map(|&i| sites[i].tier).max().unwrap();
            if he.link.is_vertical_3d() {
                if min_t == max_t {
                    return Err(EtgError::FabricConflict(
                        "hybrid_bond_requires_distinct_tiers",
                    ));
                }
            } else if min_t != max_t {
                return Err(EtgError::FabricConflict("planar_link_cannot_cross_tiers"));
            }
        }
        Ok(())
    }

    fn centre(&self, i: usize, s: Site) -> Point2D {
        let x2 = 2 * i128::from(s.x) + i128::from(self.sizes[i].w);
        let y2 = 2 * i128::from(s.y) + i128::from(self.sizes[i].h);
        Point2D::new(x2 as f64 * self.pitch * 0.5, y2 as f64 * self.pitch * 0.5)
    }

    fn evaluate(&self, sites: &[Site]) -> Result<HypergraphEvaluation> {
        let centres: Vec<Point2D> = (0..sites.len()).map(|i| self.centre(i, sites[i])).collect();
        let tiles = usize::from(self.spec.tiles_per_axis);
        let mut planar_demand = vec![0_u32; usize::from(self.spec.tiers) * 2 * tiles * tiles];
        let mut vertical_demand = vec![0_u32; tiles * tiles];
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
        let mut raw_nets = Vec::with_capacity(self.edges.len());
        let mut traversed: Vec<(Vec<usize>, Option<usize>)> = Vec::with_capacity(self.edges.len());

        for (he, members) in self.spec.hyperedges.iter().zip(&self.edges) {
            let pts: Vec<Point2D> = members.iter().map(|&idx| centres[idx]).collect();
            let min_t = members.iter().map(|&i| sites[i].tier).min().unwrap_or(0);
            let max_t = members.iter().map(|&i| sites[i].tier).max().unwrap_or(0);
            let planar_perim = hull_perimeter(&pts)?;
            let vertical_span_um = f64::from(max_t - min_t) * tier_h;
            let vertical_bit_um = vertical_span_um * f64::from(he.bit_width);
            let etg = 0.5 * planar_perim * f64::from(he.bit_width) + vertical_bit_um;
            let hpwl = hpwl_bit_um(&pts, he.bit_width)? + vertical_bit_um;
            let s1 = single_axis_span_bit_um(&pts, he.bit_width)? + vertical_bit_um;
            if !etg.is_finite() || !hpwl.is_finite() || !s1.is_finite() {
                return Err(EtgError::NonFinite);
            }
            m.total_etg_bit_um += etg;
            m.total_hpwl_bit_um += hpwl;
            if members.len() >= 3 {
                m.k3_net_count += 1;
                m.k3_etg_bit_um += etg;
                m.k3_hpwl_bit_um += hpwl;
                m.k3_single_axis_span_bit_um += s1;
                m.k3_etg_excess_over_2way_bit_um += (etg - s1).max(0.0);
            }

            let mean_x = pts.iter().map(|p| p.x_um).sum::<f64>() / pts.len() as f64;
            let mean_y = pts.iter().map(|p| p.y_um).sum::<f64>() / pts.len() as f64;
            let (hc, hr) = tile_coord(Point2D::new(mean_x, mean_y));
            let lanes = u32::from(he.bit_width);
            let mut net_planar = Vec::new();
            for (&idx, &p) in members.iter().zip(&pts) {
                let base = usize::from(sites[idx].tier) * 2 * tiles * tiles;
                let (tc, tr) = tile_coord(p);
                for x in tc.min(hc)..tc.max(hc) {
                    let s_idx = base + tr * tiles + x;
                    planar_demand[s_idx] = planar_demand[s_idx].saturating_add(lanes);
                    net_planar.push(s_idx);
                }
                for y in tr.min(hr)..tr.max(hr) {
                    let s_idx = base + tiles * tiles + y * tiles + hc;
                    planar_demand[s_idx] = planar_demand[s_idx].saturating_add(lanes);
                    net_planar.push(s_idx);
                }
            }
            let net_vert = if max_t > min_t {
                let v_idx = hr * tiles + hc;
                vertical_demand[v_idx] = vertical_demand[v_idx].saturating_add(lanes);
                Some(v_idx)
            } else {
                None
            };
            traversed.push((net_planar, net_vert));
            let ratio = if s1 > 1e-9 { etg / s1 } else { 1.0 };
            raw_nets.push((
                he,
                members.len(),
                planar_perim,
                vertical_span_um,
                etg,
                hpwl,
                s1,
                ratio,
            ));
        }

        for tracks in planar_demand.iter().chain(&vertical_demand) {
            m.peak_tracks = m.peak_tracks.max(*tracks);
            m.overflow_tracks += u64::from(tracks.saturating_sub(self.spec.track_capacity));
        }
        let mut nets = Vec::with_capacity(raw_nets.len());
        for (
            (he, term_cnt, planar_perim, vertical_span_um, etg, hpwl, s1, ratio),
            (p_slots, v_slot),
        ) in raw_nets.into_iter().zip(traversed)
        {
            let mut peak = u32::from(he.bit_width);
            for s_idx in p_slots {
                peak = peak.max(planar_demand[s_idx]);
            }
            if let Some(v_idx) = v_slot {
                peak = peak.max(vertical_demand[v_idx]);
            }
            nets.push(NetEtgAnalysis {
                net_id: he.id.clone(),
                kind: he.kind,
                link: he.link,
                terminal_count: term_cnt,
                bit_width: he.bit_width,
                planar_perimeter_um: planar_perim,
                vertical_span_um,
                etg_bit_um: etg,
                hpwl_bit_um: hpwl,
                single_axis_bit_um: s1,
                multiway_inflation_ratio: ratio,
                peak_channel_demand_tracks: peak,
            });
        }
        let origins = self
            .spec
            .macros
            .iter()
            .zip(sites)
            .map(|(mc, s)| {
                (
                    mc.id.clone(),
                    TierCoord::new(s.tier, s.x as f64 * self.pitch, s.y as f64 * self.pitch),
                )
            })
            .collect();
        Ok(HypergraphEvaluation {
            origins,
            metrics: m,
            nets,
        })
    }
}

#[doc = "Validate a placement against die bounds, ASAP7 grid alignment, tiers, non-overlap, and fabric legality."]
pub fn verify_placement(
    spec: &HypergraphSpec,
    origins: &BTreeMap<String, TierCoord>,
) -> Result<()> {
    Problem::new(spec)?.import(origins).map(|_| ())
}

#[doc = "Evaluate exact static ETG, HPWL, 1D-excess, and channel demand metrics for a verified legal placement."]
pub fn evaluate_placement(
    spec: &HypergraphSpec,
    origins: &BTreeMap<String, TierCoord>,
) -> Result<HypergraphEvaluation> {
    let p = Problem::new(spec)?;
    let sites = p.import(origins)?;
    p.evaluate(&sites)
}
