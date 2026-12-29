#![doc = "Multi-start 2D Fiduccia-Mattheyses (FM) hypergraph bipartitioner with pass-level prefix rollback, terminal propagation, and 2-tier 3D splitting."]

use std::collections::{BTreeMap, BTreeSet};

use super::grid_eval::{Problem, Site};

pub(super) struct FmLayout {
    pub sites: Vec<Site>,
    pub root_side: Vec<bool>,
}

fn fm_bipartition_once(
    p: &Problem<'_>,
    nodes: &[usize],
    init_side: &[bool],
    fixed_side: &[Option<bool>],
    ext_left: &BTreeSet<usize>,
    ext_right: &BTreeSet<usize>,
) -> (Vec<bool>, u64) {
    let k = nodes.len();
    let local_idx: BTreeMap<usize, usize> =
        nodes.iter().enumerate().map(|(i, &u)| (u, i)).collect();

    let mut active_edges: Vec<(usize, u64, Vec<usize>, usize, usize)> = Vec::new();
    let mut incident: Vec<Vec<usize>> = vec![Vec::new(); k];
    for (e_idx, members) in p.edges.iter().enumerate() {
        let loc: Vec<usize> = members
            .iter()
            .filter_map(|u| local_idx.get(u).copied())
            .collect();
        if loc.is_empty() {
            continue;
        }
        let el = usize::from(ext_left.contains(&e_idx));
        let er = usize::from(ext_right.contains(&e_idx));
        if loc.len() + el + er < 2 {
            continue;
        }
        let slot = active_edges.len();
        for &v in &loc {
            incident[v].push(slot);
        }
        let w = u64::from(p.spec.hyperedges[e_idx].bit_width);
        active_edges.push((e_idx, w, loc, el, er));
    }

    let mut side = init_side.to_vec();
    let max_imb = ((k / 10).max(1)) as isize;
    let eval_cut = |s: &[bool]| -> u64 {
        let mut c = 0_u64;
        for (_, w, loc, el, er) in &active_edges {
            let mut l = *el;
            let mut r = *er;
            for &v in loc {
                if s[v] {
                    r += 1;
                } else {
                    l += 1;
                }
            }
            if l > 0 && r > 0 {
                c += *w;
            }
        }
        c
    };

    let mut best_cut = eval_cut(&side);
    for _pass in 0..8 {
        let mut locked = vec![false; k];
        let mut left_cnt: Vec<usize> = Vec::with_capacity(active_edges.len());
        let mut right_cnt: Vec<usize> = Vec::with_capacity(active_edges.len());
        for (_, _, loc, el, er) in &active_edges {
            let mut l = *el;
            let mut r = *er;
            for &v in loc {
                if side[v] {
                    r += 1;
                } else {
                    l += 1;
                }
            }
            left_cnt.push(l);
            right_cnt.push(r);
        }
        let mut n_right = side.iter().filter(|&&b| b).count() as isize;
        let mut n_left = k as isize - n_right;
        let mut cur_cut = best_cut;
        let mut trial_side = side.clone();
        let mut moves: Vec<(usize, u64)> = Vec::with_capacity(k);
        let mut pass_best_cut = cur_cut;
        let mut pass_best_step = 0_usize;

        for _step in 0..k {
            let mut chosen: Option<(usize, i64)> = None;
            for v in 0..k {
                if locked[v] || fixed_side[v].is_some() {
                    continue;
                }
                let moving_to_right = !trial_side[v];
                let (nl, nr) = if moving_to_right {
                    (n_left - 1, n_right + 1)
                } else {
                    (n_left + 1, n_right - 1)
                };
                if (nl - nr).abs() > max_imb && (nl - nr).abs() > (n_left - n_right).abs() {
                    continue;
                }
                let mut gain = 0_i64;
                for &ae in &incident[v] {
                    let w = active_edges[ae].1 as i64;
                    let (from_c, to_c) = if moving_to_right {
                        (left_cnt[ae], right_cnt[ae])
                    } else {
                        (right_cnt[ae], left_cnt[ae])
                    };
                    if from_c == 1 {
                        gain += w;
                    }
                    if to_c == 0 {
                        gain -= w;
                    }
                }
                let better = match chosen {
                    None => true,
                    Some((best_v, best_g)) => {
                        gain > best_g || (gain == best_g && nodes[v] < nodes[best_v])
                    }
                };
                if better {
                    chosen = Some((v, gain));
                }
            }
            let Some((v, gain)) = chosen else {
                break;
            };
            locked[v] = true;
            let moving_to_right = !trial_side[v];
            trial_side[v] = moving_to_right;
            if moving_to_right {
                n_left -= 1;
                n_right += 1;
            } else {
                n_left += 1;
                n_right -= 1;
            }
            for &ae in &incident[v] {
                if moving_to_right {
                    left_cnt[ae] -= 1;
                    right_cnt[ae] += 1;
                } else {
                    right_cnt[ae] -= 1;
                    left_cnt[ae] += 1;
                }
            }
            cur_cut = (cur_cut as i64 - gain).max(0) as u64;
            moves.push((v, cur_cut));
            if cur_cut < pass_best_cut {
                pass_best_cut = cur_cut;
                pass_best_step = moves.len();
            }
        }
        if pass_best_step > 0 && pass_best_cut < best_cut {
            for &(v, _) in &moves[..pass_best_step] {
                side[v] = !side[v];
            }
            best_cut = pass_best_cut;
        } else {
            break;
        }
    }
    (side, best_cut)
}

pub(super) fn fm_bipartition(
    p: &Problem<'_>,
    nodes: &[usize],
    fixed_side: &[Option<bool>],
    ext_left: &BTreeSet<usize>,
    ext_right: &BTreeSet<usize>,
) -> (Vec<bool>, u64) {
    let k = nodes.len();
    let half = k / 2;
    let mut best: Option<(Vec<bool>, u64)> = None;
    for start_id in 0..4_usize {
        let mut ord: Vec<usize> = (0..k).collect();
        match start_id {
            0 => {}
            1 => ord.reverse(),
            2 => {
                let mut deg = vec![0_usize; k];
                let map: BTreeMap<usize, usize> =
                    nodes.iter().enumerate().map(|(i, &u)| (u, i)).collect();
                for members in &p.edges {
                    for u in members {
                        if let Some(&li) = map.get(u) {
                            deg[li] += 1;
                        }
                    }
                }
                ord.sort_by(|&a, &b| deg[b].cmp(&deg[a]).then(nodes[a].cmp(&nodes[b])));
            }
            _ => {
                ord.sort_by_key(|&i| {
                    (nodes[i] as u64)
                        .wrapping_mul(0x9e37_79b9_7f4a_7c15)
                        .rotate_left(17)
                });
            }
        }
        let mut init = vec![false; k];
        let mut assigned_r = 0_usize;
        for (i, f) in fixed_side.iter().enumerate() {
            if let Some(b) = *f {
                init[i] = b;
                if b {
                    assigned_r += 1;
                }
            }
        }
        for &i in &ord {
            if fixed_side[i].is_some() {
                continue;
            }
            if assigned_r < half {
                init[i] = true;
                assigned_r += 1;
            }
        }
        let (side, cut) = fm_bipartition_once(p, nodes, &init, fixed_side, ext_left, ext_right);
        let take = match &best {
            None => true,
            Some((bs, bc)) => cut < *bc || (cut == *bc && side < *bs),
        };
        if take {
            best = Some((side, cut));
        }
    }
    best.unwrap_or_else(|| (vec![false; k], 0))
}

#[derive(Clone, Copy)]
struct BoxDu {
    x0: i64,
    y0: i64,
    x1: i64,
    y1: i64,
}

fn assign_regions_2d(p: &Problem<'_>, nodes: &[usize], region: BoxDu, targets: &mut [(i64, i64)]) {
    let cx = (region.x0 + region.x1) / 2;
    let cy = (region.y0 + region.y1) / 2;
    for &u in nodes {
        targets[u] = (cx, cy);
    }
    if nodes.len() <= 1 {
        return;
    }
    let split_x = (region.x1 - region.x0) >= (region.y1 - region.y0);
    let node_set: BTreeSet<usize> = nodes.iter().copied().collect();
    let mut ext_lo = BTreeSet::new();
    let mut ext_hi = BTreeSet::new();
    for (e_idx, members) in p.edges.iter().enumerate() {
        let mut has_in = false;
        for &u in members {
            if node_set.contains(&u) {
                has_in = true;
            } else {
                let (tx, ty) = targets[u];
                let coord = if split_x { tx } else { ty };
                let mid = if split_x { cx } else { cy };
                if coord < mid {
                    ext_lo.insert(e_idx);
                } else {
                    ext_hi.insert(e_idx);
                }
            }
        }
        if !has_in {
            ext_lo.remove(&e_idx);
            ext_hi.remove(&e_idx);
        }
    }
    let fixed = vec![None; nodes.len()];
    let (side, _) = fm_bipartition(p, nodes, &fixed, &ext_lo, &ext_hi);
    let left: Vec<usize> = nodes
        .iter()
        .zip(&side)
        .filter(|(_, b)| !**b)
        .map(|(&u, _)| u)
        .collect();
    let right: Vec<usize> = nodes
        .iter()
        .zip(&side)
        .filter(|(_, b)| **b)
        .map(|(&u, _)| u)
        .collect();
    if left.is_empty() || right.is_empty() {
        return;
    }
    let (r_lo, r_hi) = if split_x {
        (BoxDu { x1: cx, ..region }, BoxDu { x0: cx, ..region })
    } else {
        (BoxDu { y1: cy, ..region }, BoxDu { y0: cy, ..region })
    };
    assign_regions_2d(p, &left, r_lo, targets);
    assign_regions_2d(p, &right, r_hi, targets);
}

pub(super) type LegalizeFn = fn(&Problem<'_>, &[usize], &[u8]) -> Option<Vec<Site>>;

pub(super) fn fm_2d_floorplan(p: &Problem<'_>, legalize_fn: LegalizeFn) -> Option<FmLayout> {
    let n = p.sizes.len();
    let all: Vec<usize> = (0..n).collect();
    let empty = BTreeSet::new();

    let (tiers, root_side) = if p.spec.tiers == 2 {
        let fixed_tier: Vec<Option<bool>> = p
            .spec
            .macros
            .iter()
            .map(|m| m.fixed_tier.map(|t| t == 1))
            .collect();
        let (side, _) = fm_bipartition(p, &all, &fixed_tier, &empty, &empty);
        let tiers: Vec<u8> = side.iter().map(|&b| u8::from(b)).collect();
        (tiers, side)
    } else {
        let fixed = vec![None; n];
        let (side, _) = fm_bipartition(p, &all, &fixed, &empty, &empty);
        (vec![0_u8; n], side)
    };

    let mut targets = vec![(p.die.w / 2, p.die.h / 2); n];
    let full = BoxDu {
        x0: 0,
        y0: 0,
        x1: p.die.w,
        y1: p.die.h,
    };
    for tier in 0..p.spec.tiers {
        let tier_nodes: Vec<usize> = (0..n).filter(|&i| tiers[i] == tier).collect();
        if !tier_nodes.is_empty() {
            assign_regions_2d(p, &tier_nodes, full, &mut targets);
        }
    }

    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| {
        tiers[a]
            .cmp(&tiers[b])
            .then(targets[a].1.cmp(&targets[b].1))
            .then(targets[a].0.cmp(&targets[b].0))
            .then(p.spec.macros[a].id.cmp(&p.spec.macros[b].id))
    });
    let sites = legalize_fn(p, &order, &tiers)?;
    Some(FmLayout { sites, root_side })
}
