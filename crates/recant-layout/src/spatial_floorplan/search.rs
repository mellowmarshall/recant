use super::geometry::{Problem, Site};
use super::v2::fm_hpwl_candidates;
use super::{FloorplanError, FloorplanSolution, MAX_TIERS, Result};
use std::collections::BTreeMap;

#[doc = "All members of a connected component must flip together to preserve the link fabrics."]
struct Tiers {
    initial: Vec<u8>,
    free: Vec<Vec<usize>>,
}

impl Tiers {
    fn solve(p: &Problem<'_>) -> Result<Self> {
        let mut neighbors = vec![Vec::new(); p.sizes.len()];
        for (&(a, b), net) in p.edges.iter().zip(&p.spec.nets) {
            let span = u8::from(net.link.is_vertical_3d());
            neighbors[a].push((b, span));
            neighbors[b].push((a, span));
        }
        let mut tiers = vec![None; neighbors.len()];
        let mut free = Vec::new();
        for root in 0..tiers.len() {
            if tiers[root].is_some() {
                continue;
            }
            let mut orientation = (p.spec.tiers == 1).then_some(0);
            let mut component = Vec::new();
            let mut stack = vec![(root, 0)];
            while let Some((i, t)) = stack.pop() {
                if t >= p.spec.tiers || tiers[i].is_some_and(|old| old != t) {
                    return Err(FloorplanError::TierConflict);
                }
                if tiers[i].is_some() {
                    continue;
                }
                tiers[i] = Some(t);
                component.push(i);
                if let Some(fixed) = p.spec.islands[i].fixed_tier {
                    let flip = fixed ^ t;
                    if orientation.replace(flip).is_some_and(|old| old != flip) {
                        return Err(FloorplanError::TierConflict);
                    }
                }
                stack.extend(neighbors[i].iter().map(|&(j, span)| (j, t ^ span)));
            }
            if let Some(flip) = orientation {
                for i in component {
                    tiers[i] = tiers[i].map(|t| t ^ flip);
                }
            } else {
                free.push(component);
            }
        }
        Ok(Self {
            initial: tiers.into_iter().map(Option::unwrap).collect(),
            free,
        })
    }

    fn assignment(&self, mask: u64) -> Vec<u8> {
        let mut tiers = self.initial.clone();
        for (bit, group) in self.free.iter().enumerate() {
            if mask & (1 << bit) != 0 {
                for &i in group {
                    tiers[i] ^= 1;
                }
            }
        }
        tiers
    }
}

#[derive(Clone, Copy, Default)]
struct Row {
    x: i64,
    y: i64,
    height: i64,
}

fn legalize(p: &Problem<'_>, order: &[usize], tiers: &[u8]) -> Option<Vec<Site>> {
    let mut rows = [Row::default(); MAX_TIERS as usize];
    let mut sites = vec![Site::default(); order.len()];
    for &i in order {
        let tier = tiers[i];
        let row = &mut rows[usize::from(tier)];
        let size = p.sizes[i];
        if row.x + size.w > p.die.w {
            row.y += row.height;
            row.x = 0;
            row.height = 0;
        }
        if row.y + size.h > p.die.h {
            return fill_gaps(p, order, tiers);
        }
        sites[i] = Site {
            tier,
            x: row.x,
            y: row.y,
        };
        row.x += size.w;
        row.height = row.height.max(size.h);
    }
    Some(sites)
}

#[doc = "If the shelves are too tall, place at the lowest available rectangle edge, then as far left as possible."]
fn fill_gaps(p: &Problem<'_>, order: &[usize], tiers: &[u8]) -> Option<Vec<Site>> {
    let mut sites = vec![Site::default(); order.len()];
    let mut by_x: Vec<usize> = Vec::new();
    for &i in order {
        let tier = tiers[i];
        let size = p.sizes[i];
        let mut levels = vec![0];
        for &j in &by_x {
            if tiers[j] == tier {
                levels.push(sites[j].y + p.sizes[j].h);
            }
        }
        levels.sort_unstable();
        levels.dedup();
        sites[i] = levels
            .into_iter()
            .take_while(|y| y + size.h <= p.die.h)
            .find_map(|y| {
                let mut x = 0;
                for &j in &by_x {
                    let other = sites[j];
                    if x + size.w <= other.x {
                        break;
                    }
                    if other.tier == tier && y < other.y + p.sizes[j].h && other.y < y + size.h {
                        x = x.max(other.x + p.sizes[j].w);
                    }
                }
                (x + size.w <= p.die.w).then_some(Site { tier, x, y })
            })?;
        let slot = by_x.partition_point(|&j| sites[j].x < sites[i].x);
        by_x.insert(slot, i);
    }
    Some(sites)
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut n = self.0;
        n = (n ^ (n >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        n = (n ^ (n >> 27)).wrapping_mul(0x94d049bb133111eb);
        n ^ (n >> 31)
    }

    fn index(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn propose(
    p: &Problem<'_>,
    tiers: &Tiers,
    current: &[Site],
    rng: &mut Random,
) -> Option<Vec<Site>> {
    let mut sites = current.to_vec();
    let n = sites.len();
    let a = rng.index(n);
    let b = (a + 1 + rng.index(n - 1)) % n;
    let mut order: Vec<_> = (0..n).collect();
    order.sort_by_key(|&i| sites[i]);
    match rng.index(4) {
        0 => {
            sites[a].x = current[b].x;
            sites[a].y = current[b].y;
            sites[b].x = current[a].x;
            sites[b].y = current[a].y;
            for index in &mut order {
                if *index == a {
                    *index = b;
                } else if *index == b {
                    *index = a;
                }
            }
        }
        1 => {
            let size = p.sizes[a];
            let direction = if rng.index(2) == 0 { -1 } else { 1 };
            if rng.index(2) == 0 {
                sites[a].x = (sites[a].x + direction * size.w).clamp(0, p.die.w - size.w);
            } else {
                sites[a].y = (sites[a].y + direction * size.h).clamp(0, p.die.h - size.h);
            }
            return p.check(&sites).ok().map(|_| sites);
        }
        2 if !tiers.free.is_empty() => {
            for &i in &tiers.free[rng.index(tiers.free.len())] {
                sites[i].tier ^= 1;
            }
        }
        _ => {
            let moved = order.remove(a);
            order.insert(b, moved);
            return legalize(p, &order, &sites.iter().map(|s| s.tier).collect::<Vec<_>>());
        }
    }
    if p.check(&sites).is_ok() {
        Some(sites)
    } else {
        legalize(p, &order, &sites.iter().map(|s| s.tier).collect::<Vec<_>>())
    }
}

fn next_order(order: &mut [usize]) -> bool {
    let Some(i) = order.windows(2).rposition(|pair| pair[0] < pair[1]) else {
        return false;
    };
    let j = order.iter().rposition(|&x| x > order[i]).unwrap();
    order.swap(i, j);
    order[i + 1..].reverse();
    true
}

struct Search<'a> {
    problem: &'a Problem<'a>,
    by_id: BTreeMap<&'a str, usize>,
    baseline: Option<Vec<Site>>,
    best: Vec<Site>,
    best_cost: f64,
    attempts: usize,
}

impl Search<'_> {
    fn consider(&mut self, sites: &[Site]) -> Result<f64> {
        let (_, cost) = self.problem.score(sites)?;
        if self.baseline.is_none() {
            self.baseline = Some(sites.to_vec());
        }
        let earlier = || {
            self.by_id
                .values()
                .map(|&i| sites[i])
                .lt(self.by_id.values().map(|&i| self.best[i]))
        };
        if cost < self.best_cost || (cost == self.best_cost && earlier()) {
            self.best = sites.to_vec();
            self.best_cost = cost;
        }
        Ok(cost)
    }

    #[doc = "Enumerate the two rows of indices independently. With no pins, a whole-stack reflection has the same score. The worst case is 7 × 6! / 2 distinct two-tier orders."]
    fn exact(&mut self, tiers: &Tiers) -> Result<()> {
        let p = self.problem;
        let first = *self.by_id.values().next().unwrap();
        let symmetric = p.spec.islands.iter().all(|i| i.fixed_tier.is_none());
        for mask in 0..(1 << tiers.free.len()) {
            let assignment = tiers.assignment(mask);
            if symmetric && assignment[first] != 0 {
                continue;
            }
            let (mut lower, mut upper): (Vec<_>, Vec<_>) =
                (0..p.sizes.len()).partition(|&i| assignment[i] == 0);
            loop {
                self.attempts += 1;
                let order = [lower.as_slice(), upper.as_slice()].concat();
                if let Some(sites) = legalize(p, &order, &assignment) {
                    self.consider(&sites)?;
                }
                if !next_order(&mut upper) {
                    if !next_order(&mut lower) {
                        break;
                    }
                    upper.reverse();
                }
            }
        }
        Ok(())
    }

    fn anneal(&mut self, tiers: &Tiers) -> Result<()> {
        let p = self.problem;
        let mut rng = Random(p.spec.seed);
        let mut order: Vec<_> = (0..p.sizes.len()).collect();
        let mut current = Vec::new();
        let mut cost = 0.;
        let mut initial = 0.;
        let mut fm_seeded = false;
        let mut reset_done = false;
        while self.attempts < p.spec.iterations {
            if current.is_empty() {
                let step = self.attempts;
                self.attempts += 1;
                let mask = match step {
                    0 => 0,
                    1 => 0xaaaa_aaaa_aaaa_aaaa,
                    _ => rng.next(),
                };
                if step == 1 {
                    order.sort_by_key(|&i| std::cmp::Reverse(p.sizes[i].h));
                } else if step > 1 {
                    for i in (1..order.len()).rev() {
                        order.swap(i, rng.index(i + 1));
                    }
                }
                if let Some(sites) = legalize(p, &order, &tiers.assignment(mask)) {
                    cost = self.consider(&sites)?;
                    initial = cost;
                    current = sites;
                }
                continue;
            }
            if !fm_seeded && !p.edges.is_empty() {
                fm_seeded = true;
                let rem = (p.spec.iterations - self.attempts).min(8);
                let cands = fm_hpwl_candidates(p, &tiers.initial, rem);
                for cand in cands {
                    if self.attempts >= p.spec.iterations {
                        break;
                    }
                    self.attempts += 1;
                    self.consider(&cand)?;
                }
                current.clone_from(&self.best);
                cost = self.best_cost;
                if self.attempts >= p.spec.iterations {
                    break;
                }
            }
            let step = self.attempts;
            self.attempts += 1;
            let progress = step as f64 / p.spec.iterations as f64;
            if !reset_done && step >= p.spec.iterations * 3 / 4 {
                reset_done = true;
                current.clone_from(&self.best);
                cost = self.best_cost;
            }
            let Some(candidate) = propose(p, tiers, &current, &mut rng) else {
                continue;
            };
            let next = self.consider(&candidate)?;
            let temperature = 0.08 * initial * (1. - progress / 0.75).max(0.);
            if next <= cost
                || (temperature > 0.
                    && (rng.next() as f64 / u64::MAX as f64) < ((cost - next) / temperature).exp())
            {
                current = candidate;
                cost = next;
            }
        }
        Ok(())
    }
}

pub(super) fn optimize(p: &Problem<'_>) -> Result<FloorplanSolution> {
    let tiers = Tiers::solve(p)?;
    let mut search = Search {
        problem: p,
        by_id: p
            .spec
            .islands
            .iter()
            .enumerate()
            .map(|(i, island)| (island.id.as_str(), i))
            .collect(),
        baseline: None,
        best: Vec::new(),
        best_cost: f64::INFINITY,
        attempts: 0,
    };
    if p.sizes.len() <= 6 {
        search.exact(&tiers)?;
    } else {
        search.anneal(&tiers)?;
    }
    let baseline = search.baseline.ok_or(FloorplanError::NoPacking)?;
    Ok(FloorplanSolution {
        spec: p.spec.clone(),
        baseline: p.placement(&baseline)?,
        optimized: p.placement(&search.best)?,
        iterations: search.attempts,
    })
}
