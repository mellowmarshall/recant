#![doc = "Recursive 2D FM min-cut placement with terminal propagation and fabric-legal 2-tier assignment."]

use std::collections::{BTreeMap, VecDeque};

use super::fm::{FmConfig, FmGraph, FmHyperedge, bipartition_fm};
use super::geometry::{Site, Size};
use super::legalize_2d::legalize_2d;

pub(super) struct PlaceEdge {
    pub members: Vec<usize>,
    pub weight: i128,
    pub vertical_3d: bool,
}

pub(super) struct PlaceGraph {
    pub die: Size,
    pub tiers: u8,
    pub tier_thickness_dbu: i64,
    pub sizes: Vec<Size>,
    pub fixed_tiers: Vec<Option<u8>>,
    pub edges: Vec<PlaceEdge>,
}

pub(super) struct TierPlan {
    pub initial: Vec<u8>,
    pub free_components: Vec<Vec<usize>>,
}

impl PlaceGraph {
    pub fn solve_tiers(&self) -> Result<TierPlan, &'static str> {
        let n = self.sizes.len();
        if self.tiers == 1 {
            if self.edges.iter().any(|e| e.vertical_3d)
                || self.fixed_tiers.iter().any(|t| t.is_some_and(|v| v != 0))
            {
                return Err("tier_conflict");
            }
            return Ok(TierPlan {
                initial: vec![0; n],
                free_components: Vec::new(),
            });
        }
        let mut parent: Vec<usize> = (0..n).collect();
        fn find(parent: &mut [usize], mut x: usize) -> usize {
            while parent[x] != x {
                parent[x] = parent[parent[x]];
                x = parent[x];
            }
            x
        }
        for e in &self.edges {
            if !e.vertical_3d && e.members.len() >= 2 {
                let r0 = find(&mut parent, e.members[0]);
                for &u in &e.members[1..] {
                    let ru = find(&mut parent, u);
                    if ru != r0 {
                        parent[ru] = r0;
                    }
                }
            }
        }
        let mut comp_of = vec![0usize; n];
        let mut root_map = BTreeMap::new();
        for (i, slot) in comp_of.iter_mut().enumerate() {
            let r = find(&mut parent, i);
            let next = root_map.len();
            *slot = *root_map.entry(r).or_insert(next);
        }
        let c_cnt = root_map.len();
        let mut comp_nodes = vec![Vec::new(); c_cnt];
        let mut comp_pin: Vec<Option<u8>> = vec![None; c_cnt];
        let mut comp_area = vec![0i128; c_cnt];
        for i in 0..n {
            let c = comp_of[i];
            comp_nodes[c].push(i);
            comp_area[c] += i128::from(self.sizes[i].w) * i128::from(self.sizes[i].h);
            if let Some(pin) = self.fixed_tiers[i] {
                if pin >= self.tiers || comp_pin[c].is_some_and(|p| p != pin) {
                    return Err("tier_conflict");
                }
                comp_pin[c] = Some(pin);
            }
        }
        let mut opp = vec![Vec::new(); c_cnt];
        for e in &self.edges {
            if e.vertical_3d && e.members.len() >= 2 {
                let ca = comp_of[e.members[0]];
                for &sink in &e.members[1..] {
                    let cb = comp_of[sink];
                    if ca == cb {
                        return Err("tier_conflict");
                    }
                    opp[ca].push(cb);
                    opp[cb].push(ca);
                }
            }
        }
        let mut color: Vec<Option<u8>> = vec![None; c_cnt];
        let mut tier_area = [0i128; 2];
        let mut free_components = Vec::new();
        let mut order: Vec<usize> = (0..c_cnt).collect();
        order.sort_by_key(|&c| (comp_pin[c].is_none(), c));
        for start in order {
            if color[start].is_some() {
                continue;
            }
            let pinned = comp_pin[start].is_some();
            let init = comp_pin[start].unwrap_or_else(|| u8::from(tier_area[1] < tier_area[0]));
            let mut q = VecDeque::new();
            let mut group = Vec::new();
            let mut has_pin = pinned;
            color[start] = Some(init);
            q.push_back(start);
            while let Some(u) = q.pop_front() {
                let cu = color[u].unwrap();
                tier_area[usize::from(cu)] += comp_area[u];
                group.extend_from_slice(&comp_nodes[u]);
                if let Some(p) = comp_pin[u] {
                    has_pin = true;
                    if p != cu {
                        return Err("tier_conflict");
                    }
                }
                for &v in &opp[u] {
                    let want = cu ^ 1;
                    match color[v] {
                        Some(cv) if cv != want => return Err("tier_conflict"),
                        Some(_) => {}
                        None => {
                            color[v] = Some(want);
                            q.push_back(v);
                        }
                    }
                }
            }
            if !has_pin {
                group.sort_unstable();
                free_components.push(group);
            }
        }
        let initial = (0..n).map(|i| color[comp_of[i]].unwrap_or(0)).collect();
        Ok(TierPlan {
            initial,
            free_components,
        })
    }

    pub fn check_sites(&self, sites: &[Site]) -> bool {
        if sites.len() != self.sizes.len() {
            return false;
        }
        for (i, &a) in sites.iter().enumerate() {
            let sz = self.sizes[i];
            if a.tier >= self.tiers || self.fixed_tiers[i].is_some_and(|t| t != a.tier) {
                return false;
            }
            if a.x < 0 || a.y < 0 || a.x + sz.w > self.die.w || a.y + sz.h > self.die.h {
                return false;
            }
            for (j, &b) in sites[..i].iter().enumerate() {
                if a.tier == b.tier
                    && a.x < b.x + self.sizes[j].w
                    && b.x < a.x + sz.w
                    && a.y < b.y + self.sizes[j].h
                    && b.y < a.y + sz.h
                {
                    return false;
                }
            }
        }
        for e in &self.edges {
            if e.members.len() < 2 {
                continue;
            }
            let src_t = sites[e.members[0]].tier;
            if e.vertical_3d {
                if e.members[1..].iter().any(|&s| sites[s].tier == src_t) {
                    return false;
                }
            } else if e.members[1..].iter().any(|&s| sites[s].tier != src_t) {
                return false;
            }
        }
        true
    }
}

#[derive(Clone, Copy)]
struct Box2D {
    x0: i64,
    y0: i64,
    x1: i64,
    y1: i64,
}

impl Box2D {
    fn cx2(self) -> i128 {
        i128::from(self.x0) + i128::from(self.x1)
    }

    fn cy2(self) -> i128 {
        i128::from(self.y0) + i128::from(self.y1)
    }
}

pub(super) struct FmPlacement2D {
    pub sites: Vec<Site>,
    pub fm_moves: usize,
}

pub(super) fn place_2d_fm(
    g: &PlaceGraph,
    tiers: &[u8],
    config: &FmConfig,
) -> Option<FmPlacement2D> {
    let n = g.sizes.len();
    let full = Box2D {
        x0: 0,
        y0: 0,
        x1: g.die.w,
        y1: g.die.h,
    };
    let mut cx2 = vec![full.cx2(); n];
    let mut cy2 = vec![full.cy2(); n];
    let mut queue = VecDeque::new();
    queue.push_back((full, (0..n).collect::<Vec<usize>>(), 1_u64));
    let mut total_moves = 0usize;
    let mut local_idx = vec![usize::MAX; n];

    while let Some((rect, nodes, path_id)) = queue.pop_front() {
        let mut per_tier = [0usize; 2];
        for &v in &nodes {
            per_tier[usize::from(tiers[v] & 1)] += 1;
        }
        if per_tier[0] <= 1 && per_tier[1] <= 1 {
            for &v in &nodes {
                cx2[v] = rect.cx2();
                cy2[v] = rect.cy2();
            }
            continue;
        }
        let vertical = (rect.x1 - rect.x0) >= (rect.y1 - rect.y0);
        let (lo_b, hi_b) = if vertical {
            (i128::from(rect.x0) * 2, i128::from(rect.x1) * 2)
        } else {
            (i128::from(rect.y0) * 2, i128::from(rect.y1) * 2)
        };
        let band = (hi_b - lo_b) / 3;
        let left_thresh = lo_b + band;
        let right_thresh = hi_b - band;

        for (li, &v) in nodes.iter().enumerate() {
            local_idx[v] = li;
        }
        let mut fm_edges = Vec::new();
        for e in &g.edges {
            let mut inside = Vec::new();
            let mut fixed0 = false;
            let mut fixed1 = false;
            for &u in &e.members {
                let li = local_idx[u];
                if li != usize::MAX {
                    inside.push(li);
                } else {
                    let coord = if vertical { cx2[u] } else { cy2[u] };
                    if coord < left_thresh {
                        fixed0 = true;
                    } else if coord > right_thresh {
                        fixed1 = true;
                    }
                }
            }
            if !inside.is_empty() && !(fixed0 && fixed1) && (inside.len() > 1 || fixed0 || fixed1) {
                fm_edges.push(FmHyperedge {
                    nodes: inside,
                    weight: e.weight,
                    fixed0,
                    fixed1,
                });
            }
        }
        for &v in &nodes {
            local_idx[v] = usize::MAX;
        }

        let fm_graph = FmGraph {
            node_areas: nodes
                .iter()
                .map(|&v| i128::from(g.sizes[v].w) * i128::from(g.sizes[v].h))
                .collect(),
            node_tiers: nodes.iter().map(|&v| tiers[v]).collect(),
            edges: fm_edges,
        };
        let sub_cfg = FmConfig {
            seed: config
                .seed
                .wrapping_mul(0x9e37_79b9_7f4a_7c15)
                .wrapping_add(path_id.wrapping_mul(0xbf58_476d_1ce4_e5b9)),
            ..*config
        };
        let res = bipartition_fm(&fm_graph, &sub_cfg).ok()?;
        total_moves += res.moves_applied;

        let mut left = Vec::new();
        let mut right = Vec::new();
        let mut a0 = [0i128; 2];
        let mut a1 = [0i128; 2];
        for (li, &v) in nodes.iter().enumerate() {
            let area = i128::from(g.sizes[v].w) * i128::from(g.sizes[v].h);
            let t = usize::from(tiers[v] & 1);
            if res.side[li] {
                right.push(v);
                a1[t] += area;
            } else {
                left.push(v);
                a0[t] += area;
            }
        }
        if left.is_empty() || right.is_empty() {
            let mid = nodes.len() / 2;
            left = nodes[..mid].to_vec();
            right = nodes[mid..].to_vec();
        }
        let area_left = a0[0].max(a0[1]).max(1);
        let area_right = a1[0].max(a1[1]).max(1);
        let (r0, r1) = if vertical {
            let span = i128::from(rect.x1 - rect.x0);
            let delta = (span * area_left / (area_left + area_right)) as i64;
            let split = if rect.x1 - rect.x0 >= 2 {
                (rect.x0 + delta).clamp(rect.x0 + 1, rect.x1 - 1)
            } else {
                rect.x0
            };
            (Box2D { x1: split, ..rect }, Box2D { x0: split, ..rect })
        } else {
            let span = i128::from(rect.y1 - rect.y0);
            let delta = (span * area_left / (area_left + area_right)) as i64;
            let split = if rect.y1 - rect.y0 >= 2 {
                (rect.y0 + delta).clamp(rect.y0 + 1, rect.y1 - 1)
            } else {
                rect.y0
            };
            (Box2D { y1: split, ..rect }, Box2D { y0: split, ..rect })
        };
        for &v in &left {
            cx2[v] = r0.cx2();
            cy2[v] = r0.cy2();
        }
        for &v in &right {
            cx2[v] = r1.cx2();
            cy2[v] = r1.cy2();
        }
        queue.push_back((r0, left, path_id.wrapping_mul(2)));
        queue.push_back((r1, right, path_id.wrapping_mul(2).wrapping_add(1)));
    }

    let sites = legalize_2d(g, tiers, &cx2, &cy2)?;
    Some(FmPlacement2D {
        sites,
        fm_moves: total_moves,
    })
}
