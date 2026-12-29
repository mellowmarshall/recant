#![doc = "Per-tier FM balance bounds and guaranteed-feasible initial partition construction."]

use super::{FloorplanError, Result};

#[derive(Clone, Copy, Default)]
pub(super) struct TierBound {
    pub count: usize,
    pub lo_count: usize,
    pub hi_count: usize,
    pub total_area: i128,
    pub lo_area: i128,
    pub hi_area: i128,
}

impl TierBound {
    pub(super) fn from_nodes(
        areas: &[i128],
        tiers: &[u8],
        target: u8,
        tol_bps: u32,
    ) -> Result<Self> {
        let mut count = 0usize;
        let mut total_area = 0i128;
        let mut max_area = 0i128;
        let mut min_area = i128::MAX;
        for (&a, &t) in areas.iter().zip(tiers) {
            if t == target {
                count += 1;
                total_area = total_area
                    .checked_add(a)
                    .ok_or(FloorplanError::Invalid("area_overflow"))?;
                max_area = max_area.max(a);
                min_area = min_area.min(a);
            }
        }
        total_area
            .checked_mul(10_000)
            .and_then(|v| v.checked_add(9_999))
            .ok_or(FloorplanError::Invalid("area_overflow"))?;
        if count <= 1 {
            return Ok(Self {
                count,
                lo_count: 0,
                hi_count: count,
                total_area,
                lo_area: 0,
                hi_area: total_area,
            });
        }
        let tol = i128::from(tol_bps.min(4_500));
        let count_slack = ((i128::try_from(count).unwrap_or(0) * tol + 9_999) / 10_000).max(1);
        let cs = usize::try_from(count_slack).unwrap_or(1);
        let lo_count = (count / 2).saturating_sub(cs).max(1);
        let hi_count = (count - lo_count).min(count - 1).max(lo_count);
        let area_slack = ((total_area * tol + 9_999) / 10_000).max(max_area);
        let half = total_area / 2;
        let lo_area = (half - area_slack).max(min_area);
        let hi_area = (total_area - half + area_slack)
            .min(total_area - min_area)
            .max(lo_area);
        Ok(Self {
            count,
            lo_count,
            hi_count,
            total_area,
            lo_area,
            hi_area,
        })
    }

    pub(super) fn allows(self, count1: usize, area1: i128) -> bool {
        if self.count <= 1 {
            return true;
        }
        (self.lo_count..=self.hi_count).contains(&count1)
            && (self.lo_area..=self.hi_area).contains(&area1)
    }
}

pub(super) fn imbalance(
    side: &[bool],
    areas: &[i128],
    tiers: &[u8],
    bounds: &[TierBound; 2],
) -> i128 {
    let mut area1 = [0i128; 2];
    for i in 0..side.len() {
        if side[i] {
            area1[usize::from(tiers[i])] += areas[i];
        }
    }
    (0..2)
        .map(|t| (bounds[t].total_area - 2 * area1[t]).abs())
        .sum()
}

fn repair_tier_balance(
    nodes: &[usize],
    areas: &[i128],
    b: TierBound,
    side: &mut [bool],
    mut count1: usize,
    mut area1: i128,
) {
    let m = nodes.len();
    for _ in 0..m {
        if b.allows(count1, area1) {
            return;
        }
        if area1 < b.lo_area {
            let max0 = nodes
                .iter()
                .copied()
                .filter(|&v| !side[v])
                .max_by_key(|&v| (areas[v], usize::MAX - v));
            if count1 < b.hi_count
                && let Some(u) = max0
            {
                side[u] = true;
                count1 += 1;
                area1 += areas[u];
                continue;
            }
            let min1 = nodes
                .iter()
                .copied()
                .filter(|&v| side[v])
                .min_by_key(|&v| (areas[v], v));
            if let (Some(u), Some(v)) = (max0, min1)
                && areas[u] > areas[v]
            {
                side[u] = true;
                side[v] = false;
                area1 += areas[u] - areas[v];
                continue;
            }
            break;
        }
        let max1 = nodes
            .iter()
            .copied()
            .filter(|&v| side[v])
            .max_by_key(|&v| (areas[v], usize::MAX - v));
        if count1 > b.lo_count
            && let Some(v) = max1
        {
            side[v] = false;
            count1 -= 1;
            area1 -= areas[v];
            continue;
        }
        let min0 = nodes
            .iter()
            .copied()
            .filter(|&v| !side[v])
            .min_by_key(|&v| (areas[v], v));
        if let (Some(v), Some(u)) = (max1, min0)
            && areas[v] > areas[u]
        {
            side[v] = false;
            side[u] = true;
            area1 -= areas[v] - areas[u];
            continue;
        }
        break;
    }
    if b.allows(count1, area1) {
        return;
    }
    let mut by_area = nodes.to_vec();
    by_area.sort_by_key(|&v| (std::cmp::Reverse(areas[v]), v));
    for &v in &by_area {
        side[v] = false;
    }
    let max_on0 = m - b.lo_count;
    let (mut c0, mut c1, mut a0, mut a1) = (0usize, 0usize, 0i128, 0i128);
    for &v in &by_area {
        let put1 = if c0 >= max_on0 {
            true
        } else if c1 >= b.hi_count {
            false
        } else {
            a1 < a0 || (a1 == a0 && c1 < c0)
        };
        if put1 {
            side[v] = true;
            c1 += 1;
            a1 += areas[v];
        } else {
            c0 += 1;
            a0 += areas[v];
        }
    }
}

pub(super) fn balanced_from_order(
    order: &[usize],
    areas: &[i128],
    tiers: &[u8],
    bounds: &[TierBound; 2],
) -> Vec<bool> {
    let n = areas.len();
    let mut side = vec![false; n];
    let mut tier_nodes = [Vec::new(), Vec::new()];
    for &v in order {
        tier_nodes[usize::from(tiers[v])].push(v);
    }
    for (t, nodes) in tier_nodes.iter().enumerate() {
        let m = nodes.len();
        if m <= 1 {
            continue;
        }
        let b = bounds[t];
        let min_on0 = m - b.hi_count;
        let max_on0 = m - b.lo_count;
        let half = b.total_area / 2;
        let mut acc0 = 0i128;
        let mut on0 = 0usize;
        for (idx, &v) in nodes.iter().enumerate() {
            let rem = m - idx;
            let a = areas[v];
            let pick0 = if on0 + rem <= min_on0 {
                true
            } else if on0 >= max_on0 {
                false
            } else {
                (acc0 + a - half).abs() <= (acc0 - half).abs()
            };
            if pick0 {
                acc0 += a;
                on0 += 1;
            } else {
                side[v] = true;
            }
        }
        let count1 = m - on0;
        let area1 = b.total_area - acc0;
        if !b.allows(count1, area1) {
            repair_tier_balance(nodes, areas, b, &mut side, count1, area1);
        }
    }
    side
}
