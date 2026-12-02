//! Placement: the transistors of each row (NMOS, PMOS) in diffusion-shared
//! runs, on gate columns one CPP apart.
//!
//! A run is a chain of devices where each shares a source/drain net with
//! the next (a greedy Euler path through the row's device graph, starting
//! at a net of odd degree when there is one). Runs of one row are separated
//! by `breaks` empty columns (the diffusion break,
//! [`crate::rules::Rules::break_cols`]: two in ASAP7, ACTIVE.S.2A), and
//! the cell has a dummy gate column at each end (as the ASAP7 cells:
//! INVx1 is one device column and two dummies, 3 CPP; two abutted cells
//! leave two dummies between their actives).
//!
//! The devices come in leaves ([`crate::partition`]: groups that keep each
//! local net's devices together), placed left to right. A leaf's NMOS runs
//! fill the next columns (sharing a diffusion with the previous leaf's
//! last run when the nets allow); each of its PMOS runs takes the free
//! offset and orientation where most of its gates share a column with an
//! NMOS of the same gate net (so that column's gate stripe is not cut),
//! nearest the leaf's own columns. Cells up to the latch are one leaf.

use std::collections::BTreeMap;

use crate::partition;
use crate::schematic::{Fet, Schematic, VDD, VSS};

/// One device on a column: the schematic index, its left and right
/// source/drain nets, and its gate net.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placed {
    /// Index in [`Schematic::fets`].
    pub fet: usize,
    /// Net on the left.
    pub left: String,
    /// Net on the right.
    pub right: String,
    /// Gate net.
    pub gate: String,
}

/// The placement: per column, the NMOS and the PMOS on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// NMOS row, one entry per column.
    pub n: Vec<Option<Placed>>,
    /// PMOS row, one entry per column.
    pub p: Vec<Option<Placed>>,
}

/// A row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Row {
    /// NMOS.
    N,
    /// PMOS.
    P,
}

impl Plan {
    /// Number of gate columns (with the dummies).
    pub fn cols(&self) -> usize {
        self.n.len()
    }

    /// The row's devices.
    pub fn row(&self, row: Row) -> &[Option<Placed>] {
        match row {
            Row::N => &self.n,
            Row::P => &self.p,
        }
    }

    /// The net of the source/drain region at boundary `k` (between columns
    /// `k − 1` and `k`) of `row`, if a device of that row is next to it.
    pub fn sd(&self, row: Row, k: usize) -> Option<&str> {
        let r = self.row(row);
        let left = k
            .checked_sub(1)
            .and_then(|i| r.get(i))
            .and_then(Option::as_ref);
        let right = r.get(k).and_then(Option::as_ref);
        match (left, right) {
            (Some(a), _) => Some(&a.right),
            (None, Some(b)) => Some(&b.left),
            (None, None) => None,
        }
    }

    /// The number of source/drain regions of `row` on `net` (a region
    /// shared by two devices counts once).
    pub fn regions(&self, row: Row, net: &str) -> usize {
        (0..=self.cols())
            .filter(|k| self.sd(row, *k) == Some(net))
            .count()
    }
}

/// The diffusion runs of `fets` (indices into `all`).
fn runs(all: &[Fet], fets: &[usize]) -> Vec<Vec<Placed>> {
    let mut unused: Vec<usize> = fets.to_vec();
    let mut out = Vec::new();
    let degree = |unused: &[usize], net: &str| {
        unused
            .iter()
            .map(|&i| (all[i].d == net) as usize + (all[i].s == net) as usize)
            .sum::<usize>()
    };
    while !unused.is_empty() {
        // start at an odd-degree net when there is one
        let (pos, flip) = unused
            .iter()
            .enumerate()
            .find_map(|(p, &i)| {
                if degree(&unused, &all[i].d) % 2 == 1 {
                    Some((p, false))
                } else if degree(&unused, &all[i].s) % 2 == 1 {
                    Some((p, true))
                } else {
                    None
                }
            })
            .unwrap_or((0, false));
        let i = unused.remove(pos);
        let f = &all[i];
        let (l, r) = if flip { (&f.s, &f.d) } else { (&f.d, &f.s) };
        let mut run = vec![Placed {
            fet: i,
            left: l.clone(),
            right: r.clone(),
            gate: f.g.clone(),
        }];
        loop {
            let cur = run.last().map(|p| p.right.clone()).unwrap_or_default();
            let Some(pos) = unused
                .iter()
                .position(|&i| all[i].d == cur || all[i].s == cur)
            else {
                break;
            };
            let i = unused.remove(pos);
            let f = &all[i];
            let other = if f.d == cur { &f.s } else { &f.d };
            run.push(Placed {
                fet: i,
                left: cur,
                right: other.clone(),
                gate: f.g.clone(),
            });
        }
        out.push(run);
    }
    out.sort_by_key(|r| std::cmp::Reverse(r.len()));
    out
}

/// A run reversed (right to left).
fn reversed(run: &[Placed]) -> Vec<Placed> {
    run.iter()
        .rev()
        .map(|p| Placed {
            left: p.right.clone(),
            right: p.left.clone(),
            ..p.clone()
        })
        .collect()
}

/// Place `s` with `breaks` empty columns between runs of a row (see the
/// module notes): its leaves ([`crate::partition`]) left to right, each
/// split's halves in the order that gives the shorter nets ([`span`]);
/// of the two bisection trees ([`partition::trees`]), the placement with
/// the fewest nets over a column ([`crowd`]), then the fewest columns
/// (the first on a tie).
pub fn place(s: &Schematic, breaks: usize) -> Plan {
    let plans = partition::trees(s).map(|mut tree| {
        let mut best = place_leaves(s, breaks, &tree.leaves());
        for k in 0..tree.splits() {
            tree.flip(k);
            let plan = place_leaves(s, breaks, &tree.leaves());
            if span(&plan) < span(&best) {
                best = plan;
            } else {
                tree.flip(k);
            }
        }
        best
    });
    let key = |p: &Plan| (crowd(p), p.cols());
    let [a, b] = plans;
    if key(&b) < key(&a) { b } else { a }
}

/// The summed column span of every non-rail net over the devices on it
/// (source, drain or gate).
pub fn span(plan: &Plan) -> usize {
    ends(plan).values().map(|(lo, hi)| hi - lo).sum()
}

/// The most nets whose span ([`span`]) covers one column: the M2 tracks a
/// routing needs there at the least, with one segment per net.
pub fn crowd(plan: &Plan) -> usize {
    let ends = ends(plan);
    (0..plan.cols())
        .map(|c| {
            ends.values()
                .filter(|(lo, hi)| (*lo..=*hi).contains(&c))
                .count()
        })
        .max()
        .unwrap_or(0)
}

/// Each non-rail net's first and last column.
fn ends(plan: &Plan) -> BTreeMap<&str, (usize, usize)> {
    let mut ends: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    for row in [&plan.n, &plan.p] {
        for (c, d) in row.iter().enumerate() {
            let Some(d) = d else { continue };
            for n in [&d.left, &d.right, &d.gate] {
                if n != VSS && n != VDD {
                    let e = ends.entry(n.as_str()).or_insert((c, c));
                    *e = (e.0.min(c), e.1.max(c));
                }
            }
        }
    }
    ends
}

/// Place the `leaves` (device indices) left to right: each leaf's NMOS
/// runs after the previous leaf's (sharing a diffusion with it when the
/// nets allow, else after `breaks` empty columns), then its PMOS runs
/// over its own columns where they can.
fn place_leaves(s: &Schematic, breaks: usize, leaves: &[Vec<usize>]) -> Plan {
    let of = |leaf: &[usize], nmos: bool| -> Vec<usize> {
        leaf.iter()
            .copied()
            .filter(|&i| s.fets[i].nmos == nmos)
            .collect()
    };
    let mut n: Vec<Option<Placed>> = vec![None];
    let mut ranges = Vec::new();
    for leaf in leaves {
        let lo = n.len();
        for run in runs(&s.fets, &of(leaf, true)) {
            let last = n.last().and_then(Option::as_ref).map(|d| d.right.clone());
            let run = match last {
                None if n.len() == 1 => run,
                Some(net) if run[0].left == net => run,
                Some(net) if run[run.len() - 1].right == net => reversed(&run),
                _ => {
                    n.extend(std::iter::repeat_n(None, breaks));
                    run
                }
            };
            n.extend(run.into_iter().map(Some));
        }
        ranges.push((lo, n.len()));
    }
    let mut p: Vec<Option<Placed>> = Vec::new();
    for (leaf, &(lo, hi)) in leaves.iter().zip(&ranges) {
        for run in runs(&s.fets, &of(leaf, false)) {
            put_p(&mut p, &n, breaks, (lo, hi), run);
        }
    }
    let cols = n.len().max(p.len()) + 1;
    n.resize(cols, None);
    p.resize(cols, None);
    Plan { n, p }
}

/// The runs of three cut stripes in a row (NMOS and PMOS on different
/// gates) that `cand` placed at `start` in `p` over `n` makes: no
/// routing contacts all three NMOS halves when their source/drain
/// regions are contacted. Each NMOS half's contact must rise to the top
/// of its LIG range, clear of the NMOS strips on its column's boundaries,
/// and two such LIGs on neighbouring stripes clash unless they face
/// apart, which the middle one of three cannot.
fn cut_triples(n: &[Option<Placed>], p: &[Option<Placed>], start: usize, cand: &[Placed]) -> usize {
    let gate = |c: usize| match c.checked_sub(start).and_then(|j| cand.get(j)) {
        Some(d) => Some(&d.gate),
        None => p.get(c).and_then(Option::as_ref).map(|d| &d.gate),
    };
    let cut = |c: usize| {
        let n = n.get(c).and_then(Option::as_ref).map(|d| &d.gate);
        matches!((n, gate(c)), (Some(a), Some(b)) if a != b)
    };
    (start.saturating_sub(2)..start + cand.len())
        .filter(|&c| cut(c) && cut(c + 1) && cut(c + 2))
        .count()
}

/// Put a PMOS `run` at the free offset and orientation where most of its
/// gates share a column with an NMOS of the same gate net, nearest its
/// leaf's columns `[lo, hi)`, making no three cut stripes in a row
/// ([`cut_triples`]) where it can.
fn put_p(
    p: &mut Vec<Option<Placed>>,
    n: &[Option<Placed>],
    breaks: usize,
    (lo, hi): (usize, usize),
    run: Vec<Placed>,
) {
    let mut best: Option<(i64, usize, Vec<Placed>)> = None;
    for cand in [run.clone(), reversed(&run)] {
        let len = cand.len();
        for start in 1..n.len() + len + breaks + 1 {
            let free = |c: usize| p.get(c).is_none_or(Option::is_none);
            if !(start.saturating_sub(breaks)..start + len + breaks).all(free) {
                continue;
            }
            let matches = cand
                .iter()
                .enumerate()
                .filter(|(j, d)| {
                    n.get(start + j)
                        .and_then(Option::as_ref)
                        .is_some_and(|x| x.gate == d.gate)
                })
                .count() as i64;
            let overhang = (start + len).saturating_sub(n.len()) as i64;
            let away = (lo.saturating_sub(start) + (start + len).saturating_sub(hi)) as i64;
            let triples = cut_triples(n, p, start, &cand) as i64;
            let score = 4 * matches - 4 * overhang - away - 4 * triples;
            if best.as_ref().is_none_or(|b| score > b.0) {
                best = Some((score, start, cand.clone()));
            }
        }
    }
    let (_, start, cand) = best.expect("a free offset");
    if p.len() < start + cand.len() {
        p.resize(start + cand.len(), None);
    }
    for (j, d) in cand.into_iter().enumerate() {
        p[start + j] = Some(d);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::Rules;
    use recant_spice::asap7::Flavor;
    use recant_spice::s2lal::Cell;

    /// Every device is placed once, and neighbours in a row share a net.
    fn sound(s: &Schematic, plan: &Plan) {
        let mut seen: Vec<usize> = plan
            .n
            .iter()
            .chain(&plan.p)
            .flatten()
            .map(|p| p.fet)
            .collect();
        seen.sort();
        assert_eq!(seen, (0..s.fets.len()).collect::<Vec<_>>());
        for row in [&plan.n, &plan.p] {
            assert!(row[0].is_none() && row[row.len() - 1].is_none());
            for w in row.windows(2) {
                if let [Some(a), Some(b)] = w {
                    assert_eq!(a.right, b.left);
                }
            }
            for d in row.iter().flatten() {
                let f = &s.fets[d.fet];
                assert_eq!(f.g, d.gate);
                let mut ends = [d.left.as_str(), d.right.as_str()];
                ends.sort();
                let mut want = [f.d.as_str(), f.s.as_str()];
                want.sort();
                assert_eq!(ends, want);
            }
        }
    }

    #[test]
    fn buffer_is_one_run_per_row() {
        let s = Schematic::lal2(&Rules::asap7(), Cell::Buffer, Flavor::Sram);
        let plan = place(&s, 2);
        sound(&s, &plan);
        // six NMOS in one diffusion run, two dummies: 8 CPP
        assert_eq!(plan.cols(), 8);
        // both PMOS share their column with the NMOS of the same gate
        for (n, p) in plan.n.iter().zip(&plan.p) {
            if let (Some(n), Some(p)) = (n, p) {
                assert_eq!(n.gate, p.gate);
            }
        }
    }

    #[test]
    fn every_cell_places_soundly() {
        let r = Rules::asap7();
        for c in Cell::ALL {
            let s = Schematic::lal2(&r, c, Flavor::Lvt);
            sound(&s, &place(&s, 2));
        }
    }

    /// The CSWAP keeps each net's devices together: at most 12 nets span
    /// one column (the old builder-order placement had 23), in 70 columns.
    #[test]
    fn cswap_keeps_nets_together() {
        let s = Schematic::lal2(&Rules::asap7(), Cell::Cswap, Flavor::Sram);
        let plan = place(&s, 2);
        sound(&s, &plan);
        assert_eq!((crowd(&plan), plan.cols()), (12, 70));
    }

    /// The 96-FET XOR and mux stage cells keep their forward gates apart
    /// from their reverse gates (the first bisection puts no `qf` gate
    /// device with a `qv` one; the enables join `q` to both): at most 11
    /// and 13 nets span one column (the builder-order bisection gave 18
    /// and 14), with no three cut stripes in a row.
    #[test]
    fn stage_cells_keep_forward_and_reverse_apart() {
        use recant_spice::lal2_chain::Op;
        let r = Rules::asap7();
        for (op, want) in [(Op::Xor, (11, 74)), (Op::Mux, (13, 78))] {
            let s = crate::stage_cell::schematic(&r, op, Flavor::Sram);
            let plan = place(&s, 2);
            sound(&s, &plan);
            assert_eq!((crowd(&plan), plan.cols()), want, "{op:?}");
            let cut = |c: usize| crate::route::cut(&plan, c);
            assert!((0..plan.cols() - 2).all(|c| !(cut(c) && cut(c + 1) && cut(c + 2))));
            let side = |i: usize| {
                let f = &s.fets[i];
                let on = |p: &str| [&f.d, &f.g, &f.s].iter().any(|n| n.starts_with(p));
                let gate = !on("q0h") && !on("q1h");
                (gate && on("qf"), gate && on("qv"))
            };
            let [_, partition::Tree::Split(a, b)] = partition::trees(&s) else {
                panic!("{op:?}: no split");
            };
            for half in [a.leaves().concat(), b.leaves().concat()] {
                let fwd = half.iter().any(|&i| side(i).0);
                let rev = half.iter().any(|&i| side(i).1);
                assert!(!(fwd && rev), "{op:?}: {half:?}");
            }
        }
    }
}
