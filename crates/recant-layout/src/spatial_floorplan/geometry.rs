use std::collections::{BTreeMap, BTreeSet};

use super::FloorplanError::*;
use super::{FloorplanSpec, MAX_ISLANDS, MAX_ITERATIONS, MAX_NETS, MAX_TIERS, MAX_TILES, Result};
use crate::rules::Rules;
use crate::spatial_links::TierCoord;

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
    pub spec: &'a FloorplanSpec,
    pub pitch: f64,
    pub die: Size,
    pub sizes: Vec<Size>,
    pub edges: Vec<(usize, usize)>,
}

fn units(value: f64, pitch: f64) -> Result<f64> {
    let db = value / pitch;
    if !db.is_finite() || db < 0. || db.round() > f64::from(i32::MAX) {
        return Err(Invalid("coordinate"));
    }
    let nearest = db.round();
    Ok(if (db - nearest).abs() <= 2. * f64::EPSILON * db {
        nearest
    } else {
        db
    })
}

fn dimensions(width: f64, height: f64, pitch: f64, round: fn(f64) -> f64) -> Result<Size> {
    let w = round(units(width, pitch)?) as i64;
    let h = round(units(height, pitch)?) as i64;
    if w <= 0 || h <= 0 || w > i64::from(i32::MAX) || h > i64::from(i32::MAX) {
        return Err(Invalid("dimensions"));
    }
    Ok(Size { w, h })
}

impl<'a> Problem<'a> {
    pub fn new(spec: &'a FloorplanSpec) -> Result<Self> {
        if spec.islands.len() > MAX_ISLANDS {
            return Err(Limit("islands"));
        }
        if spec.nets.len() > MAX_NETS {
            return Err(Limit("nets"));
        }
        if spec.iterations > MAX_ITERATIONS {
            return Err(Limit("iterations"));
        }
        if !(1..=MAX_TIERS).contains(&spec.tiers) || !(1..=MAX_TILES).contains(&spec.tiles_per_axis)
        {
            return Err(Limit("tiers or grid"));
        }
        if spec.islands.is_empty() || spec.track_capacity == 0 || spec.iterations == 0 {
            return Err(Invalid("empty design, capacity or search budget"));
        }
        let w = spec.weights;
        let weights = [w.wirelength, w.congestion, w.thermal, w.delay];
        if weights.iter().any(|v| !v.is_finite() || *v < 0.) || weights.iter().all(|v| *v == 0.) {
            return Err(Invalid("weights"));
        }
        let pitch = Rules::asap7().dbu.um();
        let die = dimensions(spec.die_width_um, spec.die_height_um, pitch, f64::floor)?;
        let mut ids = BTreeMap::new();
        let mut sizes = Vec::new();
        let mut area = 0_i128;
        for (i, island) in spec.islands.iter().enumerate() {
            if island.id.trim().is_empty() || ids.insert(&island.id, i).is_some() {
                return Err(Invalid("island id"));
            }
            if !island.power_mw.is_finite() || island.power_mw < 0. {
                return Err(Invalid("power"));
            }
            if island.fixed_tier.is_some_and(|t| t >= spec.tiers) {
                return Err(TierConflict);
            }
            let size = dimensions(island.width_um, island.height_um, pitch, f64::ceil)?;
            area += i128::from(size.w * size.h);
            if size.w > die.w
                || size.h > die.h
                || area > i128::from(die.w * die.h) * i128::from(spec.tiers)
            {
                return Err(NoPacking);
            }
            sizes.push(size);
        }
        let mut channels = BTreeSet::new();
        let mut edges = Vec::new();
        for net in &spec.nets {
            if net.id.trim().is_empty() || !channels.insert(&net.id) {
                return Err(Invalid("net id"));
            }
            if net.src == net.dst
                || net.bus_width == 0
                || !net.weight.is_finite()
                || net.weight <= 0.
            {
                return Err(Invalid("net"));
            }
            let endpoint = |id| ids.get(id).copied().ok_or(Invalid("endpoint"));
            edges.push((endpoint(&net.src)?, endpoint(&net.dst)?));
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
            return Err(InvalidPlacement);
        }
        let grid = |v| {
            let db = units(v, self.pitch).map_err(|_| InvalidPlacement)?;
            if db.fract() != 0. {
                return Err(InvalidPlacement);
            }
            Ok(db as i64)
        };
        let mut sites = Vec::new();
        for island in &self.spec.islands {
            let p = origins.get(&island.id).ok_or(InvalidPlacement)?;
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
            let size = self.sizes[i];
            if a.tier >= self.spec.tiers
                || self.spec.islands[i].fixed_tier.is_some_and(|t| t != a.tier)
            {
                return Err(TierConflict);
            }
            if a.x < 0 || a.y < 0 || a.x + size.w > self.die.w || a.y + size.h > self.die.h {
                return Err(InvalidPlacement);
            }
            for (j, &b) in sites[..i].iter().enumerate() {
                if a.tier == b.tier
                    && a.x < b.x + self.sizes[j].w
                    && b.x < a.x + size.w
                    && a.y < b.y + self.sizes[j].h
                    && b.y < a.y + size.h
                {
                    return Err(Overlap);
                }
            }
        }
        for (&(a, b), net) in self.edges.iter().zip(&self.spec.nets) {
            if (sites[a].tier != sites[b].tier) != net.link.is_vertical_3d() {
                return Err(TierConflict);
            }
        }
        Ok(())
    }
}
