#![doc = "Deterministic tier-assignment and row-packing builder satisfying die bounds, non-overlap, tier pins, and fabric legality."]

use std::collections::{BTreeMap, VecDeque};

use crate::spatial_links::TierCoord;

use super::grid_eval::{Problem, Site};
use super::{EtgError, HypergraphSpec, MAX_TIERS, Result};

fn solve_legal_tiers(p: &Problem<'_>) -> Result<Vec<u8>> {
    let n = p.sizes.len();
    if p.spec.tiers == 1 {
        if p.spec.hyperedges.iter().any(|h| h.link.is_vertical_3d()) {
            return Err(EtgError::TierConflict);
        }
        return Ok(vec![0; n]);
    }
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    for (he, members) in p.spec.hyperedges.iter().zip(&p.edges) {
        if !he.link.is_vertical_3d() {
            let root = find(&mut parent, members[0]);
            for &u in &members[1..] {
                let ru = find(&mut parent, u);
                if ru != root {
                    parent[ru] = root;
                }
            }
        }
    }
    let mut comp_id = vec![0_usize; n];
    let mut root_map: BTreeMap<usize, usize> = BTreeMap::new();
    for (i, slot) in comp_id.iter_mut().enumerate() {
        let r = find(&mut parent, i);
        let next = root_map.len();
        *slot = *root_map.entry(r).or_insert(next);
    }
    let c_cnt = root_map.len();
    let mut comp_pin: Vec<Option<u8>> = vec![None; c_cnt];
    let mut comp_area = vec![0_i128; c_cnt];
    for (i, m) in p.spec.macros.iter().enumerate() {
        let c = comp_id[i];
        comp_area[c] += i128::from(p.sizes[i].w) * i128::from(p.sizes[i].h);
        if let Some(t) = m.fixed_tier {
            if let Some(prev) = comp_pin[c]
                && prev != t
            {
                return Err(EtgError::FabricConflict("planar_link_cannot_cross_tiers"));
            }
            comp_pin[c] = Some(t);
        }
    }
    let mut opp: Vec<Vec<usize>> = vec![Vec::new(); c_cnt];
    for (he, members) in p.spec.hyperedges.iter().zip(&p.edges) {
        if he.link.is_vertical_3d() {
            let ca = comp_id[members[0]];
            for &sink in &members[1..] {
                let cb = comp_id[sink];
                if ca == cb {
                    return Err(EtgError::TierConflict);
                }
                opp[ca].push(cb);
                opp[cb].push(ca);
            }
        }
    }
    let mut color: Vec<Option<u8>> = vec![None; c_cnt];
    let mut tier_area = [0_i128; 2];
    let mut order: Vec<usize> = (0..c_cnt).collect();
    order.sort_by_key(|&c| (comp_pin[c].is_none(), c));
    for start in order {
        if color[start].is_some() {
            continue;
        }
        let mut queue = VecDeque::new();
        let init = comp_pin[start].unwrap_or_else(|| u8::from(tier_area[1] < tier_area[0]));
        color[start] = Some(init);
        queue.push_back(start);
        while let Some(u) = queue.pop_front() {
            let cu = color[u].unwrap();
            tier_area[usize::from(cu)] += comp_area[u];
            if let Some(pin) = comp_pin[u]
                && pin != cu
            {
                return Err(EtgError::FabricConflict("unsatisfiable_tier_constraints"));
            }
            for &v in &opp[u] {
                let want = cu ^ 1;
                match color[v] {
                    Some(cv) if cv != want => {
                        return Err(EtgError::FabricConflict("unsatisfiable_tier_constraints"));
                    }
                    Some(_) => {}
                    None => {
                        color[v] = Some(want);
                        queue.push_back(v);
                    }
                }
            }
        }
    }
    Ok((0..n).map(|i| color[comp_id[i]].unwrap_or(0)).collect())
}

fn pack_sites(p: &Problem<'_>, tiers: &[u8]) -> Option<Vec<Site>> {
    let mut rows = [(0_i64, 0_i64, 0_i64); MAX_TIERS as usize];
    let mut sites = vec![Site::default(); p.sizes.len()];
    let mut fit = true;
    for (i, &t) in tiers.iter().enumerate() {
        let (rx, ry, rh) = &mut rows[usize::from(t)];
        let sz = p.sizes[i];
        if *rx + sz.w > p.die.w {
            *ry += *rh;
            *rx = 0;
            *rh = 0;
        }
        if *ry + sz.h > p.die.h {
            fit = false;
            break;
        }
        sites[i] = Site {
            tier: t,
            x: *rx,
            y: *ry,
        };
        *rx += sz.w;
        *rh = (*rh).max(sz.h);
    }
    if fit {
        return Some(sites);
    }
    let mut by_x: Vec<usize> = Vec::new();
    for (i, &tier) in tiers.iter().enumerate() {
        let sz = p.sizes[i];
        let mut levels = vec![0_i64];
        for &j in &by_x {
            if tiers[j] == tier {
                levels.push(sites[j].y + p.sizes[j].h);
            }
        }
        levels.sort_unstable();
        levels.dedup();
        sites[i] = levels
            .into_iter()
            .take_while(|y| y + sz.h <= p.die.h)
            .find_map(|y| {
                let mut x = 0_i64;
                for &j in &by_x {
                    let other = sites[j];
                    if x + sz.w <= other.x {
                        break;
                    }
                    if other.tier == tier && y < other.y + p.sizes[j].h && other.y < y + sz.h {
                        x = x.max(other.x + p.sizes[j].w);
                    }
                }
                (x + sz.w <= p.die.w).then_some(Site { tier, x, y })
            })?;
        let slot = by_x.partition_point(|&j| sites[j].x < sites[i].x);
        by_x.insert(slot, i);
    }
    Some(sites)
}

#[doc = "Deterministically pack a legal placement satisfying die bounds, non-overlap, tier pins, and fabric legality."]
pub fn pack_legal_placement(spec: &HypergraphSpec) -> Result<BTreeMap<String, TierCoord>> {
    let p = Problem::new(spec)?;
    let tiers = solve_legal_tiers(&p)?;
    let sites = pack_sites(&p, &tiers).ok_or(EtgError::NoPacking)?;
    p.check(&sites)?;
    Ok(spec
        .macros
        .iter()
        .zip(sites)
        .map(|(m, s)| {
            (
                m.id.clone(),
                TierCoord::new(s.tier, s.x as f64 * p.pitch, s.y as f64 * p.pitch),
            )
        })
        .collect())
}
