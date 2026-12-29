#![doc = "2D-preserving non-overlapping legalization: exact Hungarian uniform matching and L1 tangent-strip placement."]

use super::geometry::{Site, Size};
use super::place_2d::PlaceGraph;

pub(super) fn nearest_legal_xy(
    die: Size,
    size: Size,
    tx: i64,
    ty: i64,
    placed: &[(Site, Size)],
) -> Option<(i64, i64)> {
    let max_x = die.w - size.w;
    let max_y = die.h - size.h;
    if max_x < 0 || max_y < 0 {
        return None;
    }
    let tx = tx.clamp(0, max_x);
    let ty = ty.clamp(0, max_y);
    let collides = |x: i64, y: i64| {
        placed.iter().any(|&(ps, psz)| {
            x < ps.x + psz.w && ps.x < x + size.w && y < ps.y + psz.h && ps.y < y + size.h
        })
    };
    if !collides(tx, ty) {
        return Some((tx, ty));
    }
    let mut y_cands = Vec::with_capacity(placed.len() * 2 + 3);
    y_cands.push(ty);
    y_cands.push(0);
    y_cands.push(max_y);
    for &(ps, psz) in placed {
        let below = ps.y - size.h;
        if (0..=max_y).contains(&below) {
            y_cands.push(below);
        }
        let above = ps.y + psz.h;
        if (0..=max_y).contains(&above) {
            y_cands.push(above);
        }
    }
    y_cands.sort_unstable();
    y_cands.dedup();
    y_cands.sort_by_key(|&y| (i128::from(y - ty).abs(), y));

    let mut forbidden: Vec<(i64, i64)> = Vec::new();
    let mut best: Option<(i128, i64, i64)> = None;
    for y in y_cands {
        let dy = i128::from(y - ty).abs();
        if let Some((best_d, _, _)) = best
            && dy > best_d
        {
            break;
        }
        forbidden.clear();
        for &(ps, psz) in placed {
            if y < ps.y + psz.h && ps.y < y + size.h {
                forbidden.push((ps.x - size.w, ps.x + psz.w));
            }
        }
        forbidden.sort_unstable();
        let mut cur = 0i64;
        let mut try_interval = |a: i64, b: i64| {
            let lo = a.max(0);
            let hi = b.min(max_x);
            if lo <= hi {
                let x = tx.clamp(lo, hi);
                let dist = dy + i128::from(x - tx).abs();
                let cand = (dist, y, x);
                if best.is_none_or(|old| cand < old) {
                    best = Some(cand);
                }
            }
        };
        for &(lo, hi) in &forbidden {
            if cur <= lo {
                try_interval(cur, lo);
            }
            cur = cur.max(hi);
        }
        if cur <= max_x {
            try_interval(cur, max_x);
        }
    }
    best.map(|(_, y, x)| (x, y))
}

fn hungarian_assign(costs: &[Vec<i128>]) -> Vec<usize> {
    let n = costs.len();
    let m = costs[0].len();
    let mut u = vec![0i128; n + 1];
    let mut v = vec![0i128; m + 1];
    let mut p = vec![0usize; m + 1];
    let mut way = vec![0usize; m + 1];
    for i in 1..=n {
        p[0] = i;
        let mut j0 = 0usize;
        let mut minv = vec![i128::MAX; m + 1];
        let mut used = vec![false; m + 1];
        loop {
            used[j0] = true;
            let i0 = p[j0];
            let mut delta = i128::MAX;
            let mut j1 = 0usize;
            for j in 1..=m {
                if !used[j] {
                    let cur = costs[i0 - 1][j - 1] - u[i0] - v[j];
                    if cur < minv[j] {
                        minv[j] = cur;
                        way[j] = j0;
                    }
                    if minv[j] < delta {
                        delta = minv[j];
                        j1 = j;
                    }
                }
            }
            for j in 0..=m {
                if used[j] {
                    u[p[j]] += delta;
                    v[j] -= delta;
                } else {
                    minv[j] -= delta;
                }
            }
            j0 = j1;
            if p[j0] == 0 {
                break;
            }
        }
        loop {
            let j1 = way[j0];
            p[j0] = p[j1];
            j0 = j1;
            if j0 == 0 {
                break;
            }
        }
    }
    let mut assign = vec![0usize; n];
    for j in 1..=m {
        if p[j] != 0 {
            assign[p[j] - 1] = j - 1;
        }
    }
    assign
}

fn legalize_tier_uniform(
    die: Size,
    sz: Size,
    tier: u8,
    nodes: &[usize],
    cx2: &[i128],
    cy2: &[i128],
    sites: &mut [Site],
) -> bool {
    let cols = (die.w / sz.w) as usize;
    let rows = (die.h / sz.h) as usize;
    let slots = cols.saturating_mul(rows);
    if slots < nodes.len() || slots > 128 {
        return false;
    }
    let mut coords = Vec::with_capacity(slots);
    for r in 0..rows {
        for c in 0..cols {
            coords.push((c as i64 * sz.w, r as i64 * sz.h));
        }
    }
    let costs: Vec<Vec<i128>> = nodes
        .iter()
        .map(|&v| {
            coords
                .iter()
                .map(|&(x, y)| {
                    let sx2 = 2 * i128::from(x) + i128::from(sz.w);
                    let sy2 = 2 * i128::from(y) + i128::from(sz.h);
                    (sx2 - cx2[v]).abs() + (sy2 - cy2[v]).abs()
                })
                .collect()
        })
        .collect();
    let assign = hungarian_assign(&costs);
    for (&v, &slot) in nodes.iter().zip(&assign) {
        let (x, y) = coords[slot];
        sites[v] = Site { tier, x, y };
    }
    true
}

fn fallback_fill_gaps(g: &PlaceGraph, order: &[usize], tiers: &[u8]) -> Option<Vec<Site>> {
    let mut sites = vec![Site::default(); g.sizes.len()];
    let mut by_x: Vec<usize> = Vec::new();
    for &i in order {
        let tier = tiers[i];
        let size = g.sizes[i];
        let mut levels = vec![0i64];
        for &j in &by_x {
            if tiers[j] == tier {
                levels.push(sites[j].y + g.sizes[j].h);
            }
        }
        levels.sort_unstable();
        levels.dedup();
        sites[i] = levels
            .into_iter()
            .take_while(|&y| y + size.h <= g.die.h)
            .find_map(|y| {
                let mut x = 0i64;
                for &j in &by_x {
                    let other = sites[j];
                    if x + size.w <= other.x {
                        break;
                    }
                    if other.tier == tier && y < other.y + g.sizes[j].h && other.y < y + size.h {
                        x = x.max(other.x + g.sizes[j].w);
                    }
                }
                (x + size.w <= g.die.w).then_some(Site { tier, x, y })
            })?;
        let slot = by_x.partition_point(|&j| sites[j].x < sites[i].x);
        by_x.insert(slot, i);
    }
    Some(sites)
}

pub(super) fn legalize_2d(
    g: &PlaceGraph,
    tiers: &[u8],
    cx2: &[i128],
    cy2: &[i128],
) -> Option<Vec<Site>> {
    let n = g.sizes.len();
    let mut sites = vec![Site::default(); n];
    let mut ok = true;
    for t in 0..g.tiers {
        let mut nodes: Vec<usize> = (0..n).filter(|&i| tiers[i] == t).collect();
        if nodes.is_empty() {
            continue;
        }
        let first_sz = g.sizes[nodes[0]];
        let uniform = nodes
            .iter()
            .all(|&i| g.sizes[i].w == first_sz.w && g.sizes[i].h == first_sz.h);
        if uniform && legalize_tier_uniform(g.die, first_sz, t, &nodes, cx2, cy2, &mut sites) {
            continue;
        }
        nodes.sort_by_key(|&i| {
            (
                std::cmp::Reverse(i128::from(g.sizes[i].w) * i128::from(g.sizes[i].h)),
                cy2[i],
                cx2[i],
                i,
            )
        });
        let mut placed: Vec<(Site, Size)> = Vec::with_capacity(nodes.len());
        for &v in &nodes {
            let sz = g.sizes[v];
            let tx = ((cx2[v] - i128::from(sz.w)) / 2) as i64;
            let ty = ((cy2[v] - i128::from(sz.h)) / 2) as i64;
            if let Some((x, y)) = nearest_legal_xy(g.die, sz, tx, ty, &placed) {
                let s = Site { tier: t, x, y };
                sites[v] = s;
                placed.push((s, sz));
            } else {
                ok = false;
                break;
            }
        }
        if !ok {
            break;
        }
    }
    if ok && g.check_sites(&sites) {
        return Some(sites);
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by_key(|&i| (tiers[i], cy2[i], cx2[i], i));
    fallback_fill_gaps(g, &order, tiers).or_else(|| {
        let nat: Vec<usize> = (0..n).collect();
        fallback_fill_gaps(g, &nat, tiers)
    })
}
