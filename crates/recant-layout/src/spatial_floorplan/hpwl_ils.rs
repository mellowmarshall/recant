#![doc = "3-cycle swaps, 2-tier component flips, and seeded ILS perturbation for deterministic i128 HPWL refinement."]

use super::fm::SplitMix64;
use super::geometry::Site;
use super::hpwl_refine::{Refiner, total_hpwl_dbu2};
use super::legalize_2d::nearest_legal_xy;
use super::place_2d::{PlaceGraph, TierPlan};

impl Refiner<'_> {
    pub(super) fn cycle3_pass(&mut self) -> bool {
        let mut improved = false;
        let n = self.sites.len();
        let order = self.node_wire_order();
        for &u in &order {
            let Some((tx, ty)) = self.optimal_target_xy(u) else {
                continue;
            };
            let tier = self.sites[u].tier;
            let sz_u = self.g.sizes[u];
            let tcx2 = 2 * i128::from(tx) + i128::from(sz_u.w);
            let tcy2 = 2 * i128::from(ty) + i128::from(sz_u.h);
            let mut same: Vec<(i128, usize)> = (0..n)
                .filter(|&v| {
                    v != u
                        && self.sites[v].tier == tier
                        && self.g.sizes[v].w == sz_u.w
                        && self.g.sizes[v].h == sz_u.h
                })
                .map(|v| {
                    let sv = self.sites[v];
                    let vx2 = 2 * i128::from(sv.x) + i128::from(sz_u.w);
                    let vy2 = 2 * i128::from(sv.y) + i128::from(sz_u.h);
                    ((vx2 - tcx2).abs() + (vy2 - tcy2).abs(), v)
                })
                .collect();
            same.sort_unstable();
            same.truncate(5);
            'outer: for a in 0..same.len() {
                for b in (a + 1)..same.len() {
                    let v = same[a].1;
                    let w = same[b].1;
                    let (su, sv, sw) = (self.sites[u], self.sites[v], self.sites[w]);
                    let before = self.subset_hpwl2(&[u, v, w]);
                    for &(nu, nv, nw) in &[(sv, sw, su), (sw, su, sv)] {
                        self.sites[u] = nu;
                        self.sites[v] = nv;
                        self.sites[w] = nw;
                        let after = self.subset_hpwl2(&[u, v, w]);
                        if after < before {
                            self.hpwl2 -= before - after;
                            improved = true;
                            break 'outer;
                        }
                    }
                    self.sites[u] = su;
                    self.sites[v] = sv;
                    self.sites[w] = sw;
                }
            }
        }
        improved
    }

    pub(super) fn tier_flip_pass(&mut self, tier_plan: &TierPlan) -> bool {
        if self.g.tiers < 2 || tier_plan.free_components.is_empty() {
            return false;
        }
        let mut improved = false;
        for comp in &tier_plan.free_components {
            let mut trial = self.sites.clone();
            let mut in_comp = vec![false; self.sites.len()];
            for &u in comp {
                in_comp[u] = true;
            }
            let mut placed = [Vec::new(), Vec::new()];
            for (i, &s) in trial.iter().enumerate() {
                if !in_comp[i] {
                    placed[usize::from(s.tier)].push((s, self.g.sizes[i]));
                }
            }
            let mut ok = true;
            for &u in comp {
                let nt = trial[u].tier ^ 1;
                let sz = self.g.sizes[u];
                if let Some((nx, ny)) = nearest_legal_xy(
                    self.g.die,
                    sz,
                    trial[u].x,
                    trial[u].y,
                    &placed[usize::from(nt)],
                ) {
                    let ns = Site {
                        tier: nt,
                        x: nx,
                        y: ny,
                    };
                    trial[u] = ns;
                    placed[usize::from(nt)].push((ns, sz));
                } else {
                    ok = false;
                    break;
                }
            }
            if ok {
                let after = total_hpwl_dbu2(self.g, &trial);
                if after < self.hpwl2 && self.g.check_sites(&trial) {
                    self.sites = trial;
                    self.hpwl2 = after;
                    improved = true;
                }
            }
        }
        improved
    }

    pub(super) fn perturb(&mut self, rng: &mut SplitMix64) {
        let n = self.sites.len();
        if n < 2 {
            return;
        }
        let kicks = (n / 12).clamp(2, 5);
        for _ in 0..kicks {
            let u = rng.index(n);
            let tier = self.sites[u].tier;
            let sz_u = self.g.sizes[u];
            let peers: Vec<usize> = (0..n)
                .filter(|&v| {
                    v != u
                        && self.sites[v].tier == tier
                        && self.g.sizes[v].w == sz_u.w
                        && self.g.sizes[v].h == sz_u.h
                })
                .collect();
            if !peers.is_empty() {
                let v = peers[rng.index(peers.len())];
                let (su, sv) = (self.sites[u], self.sites[v]);
                self.sites[u].x = sv.x;
                self.sites[u].y = sv.y;
                self.sites[v].x = su.x;
                self.sites[v].y = su.y;
            } else {
                let placed = self.others_on_tier(tier, u, usize::MAX);
                let max_x = self.g.die.w - sz_u.w;
                let max_y = self.g.die.h - sz_u.h;
                let tx = if max_x > 0 {
                    (rng.next() % (max_x as u64 + 1)) as i64
                } else {
                    0
                };
                let ty = if max_y > 0 {
                    (rng.next() % (max_y as u64 + 1)) as i64
                } else {
                    0
                };
                if let Some((nx, ny)) = nearest_legal_xy(self.g.die, sz_u, tx, ty, &placed) {
                    self.sites[u].x = nx;
                    self.sites[u].y = ny;
                }
            }
        }
        self.hpwl2 = total_hpwl_dbu2(self.g, &self.sites);
    }
}

pub(super) fn refine_hpwl(
    g: &PlaceGraph,
    tier_plan: &TierPlan,
    initial: Vec<Site>,
    max_passes: usize,
    ils_restarts: usize,
    seed: u64,
) -> (Vec<Site>, i128) {
    let mut refiner = Refiner::new(g, initial);
    refiner.descend(tier_plan, max_passes);
    let mut best_sites = refiner.sites.clone();
    let mut best_hpwl2 = refiner.hpwl2;

    let mut rng = SplitMix64(seed ^ 0xa076_1d64_78bd_642f);
    for _ in 0..ils_restarts {
        refiner.sites.clone_from(&best_sites);
        refiner.hpwl2 = best_hpwl2;
        refiner.perturb(&mut rng);
        refiner.descend(tier_plan, max_passes);
        if (refiner.hpwl2 < best_hpwl2
            || (refiner.hpwl2 == best_hpwl2 && refiner.sites < best_sites))
            && g.check_sites(&refiner.sites)
        {
            best_sites.clone_from(&refiner.sites);
            best_hpwl2 = refiner.hpwl2;
        }
    }
    (best_sites, best_hpwl2)
}
