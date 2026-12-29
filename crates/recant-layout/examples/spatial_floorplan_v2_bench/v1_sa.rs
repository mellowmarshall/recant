#![doc = "Faithful v1 simulated-annealing baseline reference for apples-to-apples equal-budget benchmarking."]

use std::collections::BTreeMap;

use recant_layout::rules::Rules;
use recant_layout::spatial_floorplan::{FloorplanSpec, MAX_TIERS, Placement, evaluate};
use recant_layout::spatial_links::TierCoord;

#[derive(Clone, Copy, Default, Eq, PartialEq, Ord, PartialOrd)]
struct Site {
    tier: u8,
    y: i64,
    x: i64,
}

struct V1Rng(u64);
impl V1Rng {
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

pub(crate) fn run_v1_sa_reference(spec: &FloorplanSpec) -> Placement {
    let pitch = Rules::asap7().dbu.um();
    let die_w = (spec.die_width_um / pitch).floor() as i64;
    let die_h = (spec.die_height_um / pitch).floor() as i64;
    let sizes: Vec<(i64, i64)> = spec
        .islands
        .iter()
        .map(|i| {
            (
                (i.width_um / pitch).ceil() as i64,
                (i.height_um / pitch).ceil() as i64,
            )
        })
        .collect();
    let ids: BTreeMap<&str, usize> = spec
        .islands
        .iter()
        .enumerate()
        .map(|(i, x)| (x.id.as_str(), i))
        .collect();
    let mut nbrs = vec![Vec::new(); sizes.len()];
    for net in &spec.nets {
        let (a, b) = (ids[net.src.as_str()], ids[net.dst.as_str()]);
        let span = u8::from(net.link.is_vertical_3d());
        nbrs[a].push((b, span));
        nbrs[b].push((a, span));
    }
    let mut init_tiers = vec![None; sizes.len()];
    let mut free = Vec::new();
    for root in 0..sizes.len() {
        if init_tiers[root].is_some() {
            continue;
        }
        let mut orient = (spec.tiers == 1).then_some(0u8);
        let mut comp = Vec::new();
        let mut stack = vec![(root, 0u8)];
        while let Some((i, t)) = stack.pop() {
            if init_tiers[i].is_some() {
                continue;
            }
            init_tiers[i] = Some(t);
            comp.push(i);
            if let Some(f) = spec.islands[i].fixed_tier {
                orient = Some(f ^ t);
            }
            stack.extend(nbrs[i].iter().map(|&(j, s)| (j, t ^ s)));
        }
        if let Some(flip) = orient {
            for i in comp {
                init_tiers[i] = init_tiers[i].map(|t| t ^ flip);
            }
        } else {
            free.push(comp);
        }
    }
    let base_tiers: Vec<u8> = init_tiers.into_iter().map(Option::unwrap).collect();
    let assign = |mask: u64| {
        let mut t = base_tiers.clone();
        for (bit, g) in free.iter().enumerate() {
            if mask & (1 << bit) != 0 {
                for &i in g {
                    t[i] ^= 1;
                }
            }
        }
        t
    };
    let legalize = |order: &[usize], tiers: &[u8]| -> Option<Vec<Site>> {
        let mut rows = [(0i64, 0i64, 0i64); MAX_TIERS as usize];
        let mut sites = vec![Site::default(); order.len()];
        for &i in order {
            let t = tiers[i];
            let (rx, ry, rh) = &mut rows[usize::from(t)];
            let (w, h) = sizes[i];
            if *rx + w > die_w {
                *ry += *rh;
                *rx = 0;
                *rh = 0;
            }
            if *ry + h > die_h {
                return None;
            }
            sites[i] = Site {
                tier: t,
                x: *rx,
                y: *ry,
            };
            *rx += w;
            *rh = (*rh).max(h);
        }
        Some(sites)
    };
    let score = |sites: &[Site]| -> Option<Placement> {
        let origins: BTreeMap<String, TierCoord> = spec
            .islands
            .iter()
            .zip(sites)
            .map(|(i, s)| {
                (
                    i.id.clone(),
                    TierCoord::new(s.tier, s.x as f64 * pitch, s.y as f64 * pitch),
                )
            })
            .collect();
        evaluate(spec, &origins).ok()
    };
    let mut rng = V1Rng(spec.seed);
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    let mut current: Vec<Site> = Vec::new();
    let mut best_sites: Vec<Site> = Vec::new();
    let mut best_p: Option<Placement> = None;
    let mut cost = 0.0;
    let mut initial = 0.0;
    for step in 0..spec.iterations {
        if current.is_empty() {
            let mask = match step {
                0 => 0,
                1 => 0xaaaa_aaaa_aaaa_aaaa,
                _ => rng.next(),
            };
            if step == 1 {
                order.sort_by_key(|&i| std::cmp::Reverse(sizes[i].1));
            } else if step > 1 {
                for i in (1..order.len()).rev() {
                    order.swap(i, rng.index(i + 1));
                }
            }
            if let Some(s) = legalize(&order, &assign(mask))
                && let Some(p) = score(&s)
            {
                cost = p.total_cost;
                initial = cost;
                best_sites = s.clone();
                best_p = Some(p);
                current = s;
            }
            continue;
        }
        let progress = step as f64 / spec.iterations as f64;
        if step == spec.iterations * 3 / 4 {
            current.clone_from(&best_sites);
            cost = best_p.as_ref().unwrap().total_cost;
        }
        let n = current.len();
        let a = rng.index(n);
        let b = (a + 1 + rng.index(n - 1)) % n;
        let mut ord: Vec<usize> = (0..n).collect();
        ord.sort_by_key(|&i| current[i]);
        let mut cand = current.clone();
        let proposed = match rng.index(4) {
            0 => {
                cand[a].x = current[b].x;
                cand[a].y = current[b].y;
                cand[b].x = current[a].x;
                cand[b].y = current[a].y;
                for idx in &mut ord {
                    if *idx == a {
                        *idx = b;
                    } else if *idx == b {
                        *idx = a;
                    }
                }
                score(&cand).map(|p| (cand, p)).or_else(|| {
                    let t: Vec<u8> = current.iter().map(|s| s.tier).collect();
                    let s = legalize(&ord, &t)?;
                    score(&s).map(|p| (s, p))
                })
            }
            1 => {
                let (w, h) = sizes[a];
                let dir = if rng.index(2) == 0 { -1 } else { 1 };
                if rng.index(2) == 0 {
                    cand[a].x = (cand[a].x + dir * w).clamp(0, die_w - w);
                } else {
                    cand[a].y = (cand[a].y + dir * h).clamp(0, die_h - h);
                }
                score(&cand).map(|p| (cand, p))
            }
            2 if !free.is_empty() => {
                for &i in &free[rng.index(free.len())] {
                    cand[i].tier ^= 1;
                }
                if let Some(p) = score(&cand) {
                    Some((cand, p))
                } else {
                    let t: Vec<u8> = cand.iter().map(|s| s.tier).collect();
                    let s = legalize(&ord, &t);
                    s.and_then(|sites| score(&sites).map(|p| (sites, p)))
                }
            }
            _ => {
                let mv = ord.remove(a);
                ord.insert(b, mv);
                let t: Vec<u8> = cand.iter().map(|s| s.tier).collect();
                legalize(&ord, &t).and_then(|s| score(&s).map(|p| (s, p)))
            }
        };
        let Some((next_sites, next_p)) = proposed else {
            continue;
        };
        let next = next_p.total_cost;
        if best_p.as_ref().is_none_or(|bp| next < bp.total_cost) {
            best_sites = next_sites.clone();
            best_p = Some(next_p);
        }
        let temp = 0.08 * initial * (1.0 - progress / 0.75).max(0.0);
        if next <= cost
            || (temp > 0.0 && (rng.next() as f64 / u64::MAX as f64) < ((cost - next) / temp).exp())
        {
            current = next_sites;
            cost = next;
        }
    }
    best_p.expect("v1 SA must find legal placement")
}
