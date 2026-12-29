#![doc = "Deterministic i128 DBU HPWL evaluator, weighted-median optimal-region relocation, and pairwise swap refinement."]

use super::geometry::{Site, Size};
use super::legalize_2d::nearest_legal_xy;
use super::place_2d::{PlaceGraph, TierPlan};

pub(super) fn total_hpwl_dbu2(g: &PlaceGraph, sites: &[Site]) -> i128 {
    let mut total = 0i128;
    for eid in 0..g.edges.len() {
        total += edge_hpwl_dbu2(g, sites, eid);
    }
    total
}

fn edge_hpwl_dbu2(g: &PlaceGraph, sites: &[Site], eid: usize) -> i128 {
    let e = &g.edges[eid];
    if e.members.len() < 2 {
        return 0;
    }
    let mut min_x = i128::MAX;
    let mut max_x = i128::MIN;
    let mut min_y = i128::MAX;
    let mut max_y = i128::MIN;
    let mut min_t = u8::MAX;
    let mut max_t = 0u8;
    for &u in &e.members {
        let s = sites[u];
        let sz = g.sizes[u];
        let cx2 = 2 * i128::from(s.x) + i128::from(sz.w);
        let cy2 = 2 * i128::from(s.y) + i128::from(sz.h);
        min_x = min_x.min(cx2);
        max_x = max_x.max(cx2);
        min_y = min_y.min(cy2);
        max_y = max_y.max(cy2);
        min_t = min_t.min(s.tier);
        max_t = max_t.max(s.tier);
    }
    let planar = (max_x - min_x) + (max_y - min_y);
    let vert = 2 * i128::from(max_t - min_t) * i128::from(g.tier_thickness_dbu);
    e.weight * (planar + vert)
}

fn weighted_median_mid(pts: &mut [(i128, i128)]) -> i128 {
    pts.sort_unstable_by_key(|&(coord, _)| coord);
    let total_w: i128 = pts.iter().map(|&(_, w)| w).sum();
    let half_lo = (total_w + 1) / 2;
    let half_hi = total_w / 2 + 1;
    let mut acc = 0i128;
    let mut lo_v = pts[0].0;
    let mut hi_v = pts[pts.len() - 1].0;
    let mut found_lo = false;
    for &(coord, w) in pts.iter() {
        acc += w;
        if !found_lo && acc >= half_lo {
            lo_v = coord;
            found_lo = true;
        }
        if acc >= half_hi {
            hi_v = coord;
            break;
        }
    }
    (lo_v + hi_v) / 2
}

pub(super) struct Refiner<'a> {
    pub(super) g: &'a PlaceGraph,
    of: Vec<Vec<usize>>,
    pub(super) sites: Vec<Site>,
    pub(super) hpwl2: i128,
    seen: Vec<u32>,
    stamp: u32,
}

impl<'a> Refiner<'a> {
    pub(super) fn new(g: &'a PlaceGraph, sites: Vec<Site>) -> Self {
        let mut of = vec![Vec::new(); g.sizes.len()];
        for (eid, e) in g.edges.iter().enumerate() {
            for &u in &e.members {
                of[u].push(eid);
            }
        }
        let hpwl2 = total_hpwl_dbu2(g, &sites);
        Self {
            g,
            of,
            sites,
            hpwl2,
            seen: vec![0; g.edges.len()],
            stamp: 0,
        }
    }

    fn next_stamp(&mut self) -> u32 {
        self.stamp = self.stamp.wrapping_add(1);
        if self.stamp == 0 {
            self.seen.fill(0);
            self.stamp = 1;
        }
        self.stamp
    }

    pub(super) fn subset_hpwl2(&mut self, nodes: &[usize]) -> i128 {
        let st = self.next_stamp();
        let mut sum = 0i128;
        for &u in nodes {
            for &eid in &self.of[u] {
                if self.seen[eid] != st {
                    self.seen[eid] = st;
                    sum += edge_hpwl_dbu2(self.g, &self.sites, eid);
                }
            }
        }
        sum
    }

    pub(super) fn optimal_target_xy(&self, u: usize) -> Option<(i64, i64)> {
        if self.of[u].is_empty() {
            return None;
        }
        let mut xs = Vec::with_capacity(self.of[u].len() * 2);
        let mut ys = Vec::with_capacity(self.of[u].len() * 2);
        for &eid in &self.of[u] {
            let e = &self.g.edges[eid];
            let mut min_x = i128::MAX;
            let mut max_x = i128::MIN;
            let mut min_y = i128::MAX;
            let mut max_y = i128::MIN;
            for &m in &e.members {
                if m == u {
                    continue;
                }
                let s = self.sites[m];
                let sz = self.g.sizes[m];
                let cx2 = 2 * i128::from(s.x) + i128::from(sz.w);
                let cy2 = 2 * i128::from(s.y) + i128::from(sz.h);
                min_x = min_x.min(cx2);
                max_x = max_x.max(cx2);
                min_y = min_y.min(cy2);
                max_y = max_y.max(cy2);
            }
            if min_x <= max_x {
                xs.push((min_x, e.weight));
                xs.push((max_x, e.weight));
                ys.push((min_y, e.weight));
                ys.push((max_y, e.weight));
            }
        }
        if xs.is_empty() {
            return None;
        }
        let sz = self.g.sizes[u];
        let opt_cx2 = weighted_median_mid(&mut xs);
        let opt_cy2 = weighted_median_mid(&mut ys);
        let tx =
            ((opt_cx2 - i128::from(sz.w)) / 2).clamp(0, i128::from(self.g.die.w - sz.w)) as i64;
        let ty =
            ((opt_cy2 - i128::from(sz.h)) / 2).clamp(0, i128::from(self.g.die.h - sz.h)) as i64;
        Some((tx, ty))
    }

    pub(super) fn others_on_tier(
        &self,
        tier: u8,
        skip_a: usize,
        skip_b: usize,
    ) -> Vec<(Site, Size)> {
        let mut out = Vec::with_capacity(self.sites.len());
        for (i, &s) in self.sites.iter().enumerate() {
            if i != skip_a && i != skip_b && s.tier == tier {
                out.push((s, self.g.sizes[i]));
            }
        }
        out
    }

    fn fits_excluding(
        &self,
        tier: u8,
        x: i64,
        y: i64,
        sz: Size,
        skip_a: usize,
        skip_b: usize,
    ) -> bool {
        if x < 0 || y < 0 || x + sz.w > self.g.die.w || y + sz.h > self.g.die.h {
            return false;
        }
        for (i, &s) in self.sites.iter().enumerate() {
            if i == skip_a || i == skip_b || s.tier != tier {
                continue;
            }
            let osz = self.g.sizes[i];
            if x < s.x + osz.w && s.x < x + sz.w && y < s.y + osz.h && s.y < y + sz.h {
                return false;
            }
        }
        true
    }

    pub(super) fn node_wire_order(&self) -> Vec<usize> {
        let mut scores: Vec<(i128, usize)> = (0..self.sites.len())
            .map(|u| {
                let s: i128 = self.of[u]
                    .iter()
                    .map(|&eid| edge_hpwl_dbu2(self.g, &self.sites, eid))
                    .sum();
                (s, u)
            })
            .collect();
        scores.sort_unstable_by_key(|&(s, u)| (std::cmp::Reverse(s), u));
        scores.into_iter().map(|(_, u)| u).collect()
    }

    fn relocate_pass(&mut self) -> bool {
        let mut improved = false;
        let order = self.node_wire_order();
        for u in order {
            let Some((tx, ty)) = self.optimal_target_xy(u) else {
                continue;
            };
            let old = self.sites[u];
            let placed = self.others_on_tier(old.tier, u, usize::MAX);
            let Some((nx, ny)) = nearest_legal_xy(self.g.die, self.g.sizes[u], tx, ty, &placed)
            else {
                continue;
            };
            if nx == old.x && ny == old.y {
                continue;
            }
            let before = self.subset_hpwl2(&[u]);
            self.sites[u].x = nx;
            self.sites[u].y = ny;
            let after = self.subset_hpwl2(&[u]);
            if after < before {
                self.hpwl2 -= before - after;
                improved = true;
            } else {
                self.sites[u] = old;
            }
        }
        improved
    }

    fn try_direct_swap(&mut self, u: usize, v: usize) -> bool {
        let su = self.sites[u];
        let sv = self.sites[v];
        if su.tier != sv.tier {
            return false;
        }
        let sz_u = self.g.sizes[u];
        let sz_v = self.g.sizes[v];
        let same_size = sz_u.w == sz_v.w && sz_u.h == sz_v.h;
        if !same_size {
            if !self.fits_excluding(su.tier, sv.x, sv.y, sz_u, u, v)
                || !self.fits_excluding(sv.tier, su.x, su.y, sz_v, u, v)
            {
                return false;
            }
            if sv.x < su.x + sz_v.w
                && su.x < sv.x + sz_u.w
                && sv.y < su.y + sz_v.h
                && su.y < sv.y + sz_u.h
            {
                return false;
            }
        }
        let before = self.subset_hpwl2(&[u, v]);
        self.sites[u].x = sv.x;
        self.sites[u].y = sv.y;
        self.sites[v].x = su.x;
        self.sites[v].y = su.y;
        let after = self.subset_hpwl2(&[u, v]);
        if after < before {
            self.hpwl2 -= before - after;
            true
        } else {
            self.sites[u] = su;
            self.sites[v] = sv;
            false
        }
    }

    fn try_general_swap(&mut self, u: usize, v: usize, tx_u: i64, ty_u: i64) -> bool {
        let su = self.sites[u];
        let sv = self.sites[v];
        if su.tier != sv.tier {
            return false;
        }
        let mut placed = self.others_on_tier(su.tier, u, v);
        let sz_u = self.g.sizes[u];
        let sz_v = self.g.sizes[v];
        let Some((ux, uy)) = nearest_legal_xy(self.g.die, sz_u, tx_u, ty_u, &placed) else {
            return false;
        };
        let nu = Site {
            tier: su.tier,
            x: ux,
            y: uy,
        };
        placed.push((nu, sz_u));
        let v_tx = (su.x + (sz_u.w - sz_v.w) / 2).clamp(0, self.g.die.w - sz_v.w);
        let v_ty = (su.y + (sz_u.h - sz_v.h) / 2).clamp(0, self.g.die.h - sz_v.h);
        let Some((vx, vy)) = nearest_legal_xy(self.g.die, sz_v, v_tx, v_ty, &placed) else {
            return false;
        };
        let nv = Site {
            tier: sv.tier,
            x: vx,
            y: vy,
        };
        let before = self.subset_hpwl2(&[u, v]);
        self.sites[u] = nu;
        self.sites[v] = nv;
        let after = self.subset_hpwl2(&[u, v]);
        if after < before {
            self.hpwl2 -= before - after;
            true
        } else {
            self.sites[u] = su;
            self.sites[v] = sv;
            false
        }
    }

    fn swap_pass(&mut self) -> bool {
        let mut improved = false;
        let n = self.sites.len();
        let order = self.node_wire_order();
        for &u in &order {
            let tier = self.sites[u].tier;
            for v in 0..n {
                if v == u || self.sites[v].tier != tier {
                    continue;
                }
                if self.g.sizes[u].w == self.g.sizes[v].w
                    && self.g.sizes[u].h == self.g.sizes[v].h
                    && self.try_direct_swap(u, v)
                {
                    improved = true;
                }
            }
        }
        let has_hetero = self
            .g
            .sizes
            .windows(2)
            .any(|w| w[0].w != w[1].w || w[0].h != w[1].h);
        if has_hetero {
            for &u in &order {
                let Some((tx, ty)) = self.optimal_target_xy(u) else {
                    continue;
                };
                let tier = self.sites[u].tier;
                let sz_u = self.g.sizes[u];
                let tcx2 = 2 * i128::from(tx) + i128::from(sz_u.w);
                let tcy2 = 2 * i128::from(ty) + i128::from(sz_u.h);
                let mut cands: Vec<(i128, usize)> = (0..n)
                    .filter(|&v| v != u && self.sites[v].tier == tier)
                    .map(|v| {
                        let sv = self.sites[v];
                        let sz_v = self.g.sizes[v];
                        let vx2 = 2 * i128::from(sv.x) + i128::from(sz_v.w);
                        let vy2 = 2 * i128::from(sv.y) + i128::from(sz_v.h);
                        ((vx2 - tcx2).abs() + (vy2 - tcy2).abs(), v)
                    })
                    .collect();
                cands.sort_unstable();
                for &(_, v) in cands.iter().take(12) {
                    if self.try_direct_swap(u, v) || self.try_general_swap(u, v, tx, ty) {
                        improved = true;
                        break;
                    }
                }
            }
        }
        improved
    }

    pub(super) fn descend(&mut self, tier_plan: &TierPlan, max_passes: usize) {
        for _ in 0..max_passes.max(1) {
            let a = self.relocate_pass();
            let b = self.swap_pass();
            let c = self.cycle3_pass();
            let d = self.tier_flip_pass(tier_plan);
            if !(a || b || c || d) {
                break;
            }
        }
    }
}
