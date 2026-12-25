//! The device order of a placement ([`crate::place`]): recursive min-cut
//! bisection (Fiduccia–Mattheyses passes) of the cell's devices, with the
//! non-rail nets as hyperedges, down to leaves of at most [`LEAF`]
//! devices. A net local to a group of devices (a mux's internal nodes)
//! is cut by no bisection, so its devices land in one leaf and the
//! placement keeps them together; only the nets every part uses (clocks,
//! selects) span the cell.
//!
//! Each split's two halves can be laid out in either order; the placement
//! picks the orders ([`Tree::flip`]) that shorten its nets.

use std::collections::BTreeMap;

use crate::schematic::{Schematic, VDD, VSS};

/// The largest leaf, in devices: a leaf is placed as one group. 24 holds
/// the latch, the largest cell below the CSWAP, in one leaf, so every
/// smaller cell places as before.
pub const LEAF: usize = 24;

/// The bisection tree: leaves of device indices, left to right.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tree {
    /// One group.
    Leaf(Vec<usize>),
    /// Two halves, the first on the left.
    Split(Box<Tree>, Box<Tree>),
}

impl Tree {
    /// The leaves, left to right.
    pub fn leaves(&self) -> Vec<Vec<usize>> {
        match self {
            Tree::Leaf(v) => vec![v.clone()],
            Tree::Split(a, b) => {
                let mut out = a.leaves();
                out.extend(b.leaves());
                out
            }
        }
    }

    /// The number of splits.
    pub fn splits(&self) -> usize {
        match self {
            Tree::Leaf(_) => 0,
            Tree::Split(a, b) => 1 + a.splits() + b.splits(),
        }
    }

    /// Exchange the halves of split `k` (in pre-order).
    pub fn flip(&mut self, k: usize) {
        self.flip_at(&mut { k });
    }

    fn flip_at(&mut self, k: &mut usize) -> bool {
        let Tree::Split(a, b) = self else {
            return false;
        };
        if *k == 0 {
            std::mem::swap(a, b);
            return true;
        }
        *k -= 1;
        a.flip_at(k) || b.flip_at(k)
    }
}

/// The non-rail nets of `s`, each with the devices on it (source, drain
/// or gate).
fn nets(s: &Schematic) -> Vec<Vec<usize>> {
    let mut on: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, f) in s.fets.iter().enumerate() {
        for n in [&f.d, &f.g, &f.s] {
            if n != VSS && n != VDD {
                let v = on.entry(n.as_str()).or_default();
                if !v.contains(&i) {
                    v.push(i);
                }
            }
        }
    }
    on.into_values().filter(|v| v.len() > 1).collect()
}

/// The bisection trees of `s`'s devices: each split from the builder's
/// order alone, then each from several starts ([`bisect`]). The fewest
/// cuts per split need not give the fewest nets over a column, so the
/// placement keeps the better of the two ([`crate::place::place`]).
pub fn trees(s: &Schematic) -> [Tree; 2] {
    trees_of(s, false)
}

/// The bisection trees of [`trees`], each split at its root even when
/// all of `s` fits one leaf (the latch): the two halves of a dual-band
/// placement ([`crate::place::place_dual`]).
pub fn bands(s: &Schematic) -> [Tree; 2] {
    trees_of(s, true)
}

fn trees_of(s: &Schematic, root: bool) -> [Tree; 2] {
    let (nets, of) = incidence(s);
    let all: Vec<usize> = (0..s.fets.len()).collect();
    [false, true].map(|walks| split(&all, &nets, &of, (walks, root, LEAF)))
}

pub(crate) fn compact_bands(s: &Schematic) -> Tree {
    let (nets, of) = incidence(s);
    let all: Vec<usize> = (0..s.fets.len()).collect();
    split(&all, &nets, &of, (false, true, LEAF / 2))
}

fn incidence(s: &Schematic) -> (Vec<Vec<usize>>, Vec<Vec<usize>>) {
    let nets = nets(s);
    let mut of: Vec<Vec<usize>> = vec![Vec::new(); s.fets.len()];
    for (k, n) in nets.iter().enumerate() {
        for &d in n {
            of[d].push(k);
        }
    }
    (nets, of)
}

fn split(
    cells: &[usize],
    nets: &[Vec<usize>],
    of: &[Vec<usize>],
    (walks, root, leaf): (bool, bool, usize),
) -> Tree {
    if !root && cells.len() <= leaf {
        return Tree::Leaf(cells.to_vec());
    }
    let side = bisect(cells, nets, of, walks);
    let (a, b): (Vec<usize>, Vec<usize>) = cells.iter().partition(|&&c| !side[c]);
    let half = |h: &[usize]| Box::new(split(h, nets, of, (walks, false, leaf)));
    Tree::Split(half(&a), half(&b))
}

/// The cut of a side assignment: nets of `cells` on both sides.
fn cut(in_cells: &[bool], side: &[bool], nets: &[Vec<usize>]) -> usize {
    nets.iter()
        .filter(|n| {
            let mut first = None;
            for &d in *n {
                if in_cells[d] {
                    match first {
                        None => first = Some(side[d]),
                        Some(f) if side[d] != f => return true,
                        Some(_) => {}
                    }
                }
            }
            false
        })
        .count()
}

/// Split `cells` in two (each side within a third of half), minimising
/// the nets cut: Fiduccia–Mattheyses ([`refine`]) from the halves in
/// index order (the builder's order), and with `walks` from more starts,
/// the split of fewest cuts kept (the first on a tie): the first half of
/// a breadth-first walk over the nets from every `n / 8`-th cell. A walk
/// keeps the devices of a local net together where the builder's order
/// may not: a stage's builder emits wire 0's gates before wire 1's, and
/// its two forward gates share inputs and clocks the two reverse gates
/// do not. `true` = the second half.
fn bisect(cells: &[usize], nets: &[Vec<usize>], of: &[Vec<usize>], walks: bool) -> Vec<bool> {
    let n = cells.len();
    let total = of.len();
    let mut in_cells = vec![false; total];
    for &c in cells {
        in_cells[c] = true;
    }
    let halves = |order: &[usize]| -> Vec<bool> {
        let mut side = vec![false; total];
        for (k, &c) in order.iter().enumerate() {
            side[c] = k >= n / 2;
        }
        side
    };
    let mut best = refine(cells, &in_cells, nets, of, halves(cells));
    let mut fewest = cut(&in_cells, &best, nets);
    for k in (0..n).step_by((n / 8).max(1)).filter(|_| walks) {
        let walked = walk(cells, &in_cells, nets, of, k);
        let side = refine(cells, &in_cells, nets, of, halves(&walked));
        let c = cut(&in_cells, &side, nets);
        if c < fewest {
            (best, fewest) = (side, c);
        }
    }
    best
}

/// `cells` in breadth-first order over the nets from `cells[k]` (the
/// next unvisited cell in index order starts each further component).
fn walk(
    cells: &[usize],
    in_cells: &[bool],
    nets: &[Vec<usize>],
    of: &[Vec<usize>],
    k: usize,
) -> Vec<usize> {
    let mut seen = vec![false; of.len()];
    let mut order = Vec::with_capacity(cells.len());
    let mut queue = std::collections::VecDeque::new();
    let starts = std::iter::once(cells[k]).chain(cells.iter().copied());
    for s in starts {
        if seen[s] {
            continue;
        }
        seen[s] = true;
        queue.push_back(s);
        while let Some(c) = queue.pop_front() {
            order.push(c);
            for &e in &of[c] {
                for &d in &nets[e] {
                    if in_cells[d] && !seen[d] {
                        seen[d] = true;
                        queue.push_back(d);
                    }
                }
            }
        }
    }
    order
}

/// Fiduccia–Mattheyses passes from `side`, each pass moving every cell
/// once by best gain and keeping the best prefix, until a pass cuts no
/// fewer nets.
fn refine(
    cells: &[usize],
    in_cells: &[bool],
    nets: &[Vec<usize>],
    of: &[Vec<usize>],
    mut side: Vec<bool>,
) -> Vec<bool> {
    let n = cells.len();
    let (lo, hi) = (n / 3, n - n / 3);
    let gain = |side: &[bool], c: usize| -> i64 {
        let me = side[c];
        of[c]
            .iter()
            .map(|&k| {
                let (mut same, mut other) = (0usize, 0usize);
                for &d in &nets[k] {
                    if in_cells[d] {
                        if side[d] == me {
                            same += 1;
                        } else {
                            other += 1;
                        }
                    }
                }
                i64::from(same == 1 && other > 0) - i64::from(other == 0 && same > 1)
            })
            .sum()
    };
    let mut best_cut = cut(in_cells, &side, nets);
    let mut start = vec![false; side.len()];
    let mut locked = vec![false; n];
    let mut moves = Vec::with_capacity(n);
    loop {
        start.copy_from_slice(&side);
        locked.fill(false);
        moves.clear();
        let mut ones = cells.iter().filter(|&&c| side[c]).count();
        let mut cur_cut = best_cut;
        for _ in 0..n {
            let pick = (0..n)
                .filter(|&k| !locked[k])
                .filter(|&k| {
                    let to_one = !side[cells[k]];
                    let o = if to_one { ones + 1 } else { ones - 1 };
                    (lo..=hi).contains(&o)
                })
                .map(|k| (k, gain(&side, cells[k])))
                .max_by_key(|&(k, g)| (g, std::cmp::Reverse(k)));
            let Some((k, g)) = pick else { break };
            locked[k] = true;
            let c = cells[k];
            let to = !side[c];
            ones = if to { ones + 1 } else { ones - 1 };
            side[c] = to;
            cur_cut = (cur_cut as i64 - g) as usize;
            moves.push((c, cur_cut));
        }
        let best = moves
            .iter()
            .enumerate()
            .min_by_key(|(i, (_, c))| (*c, *i))
            .map(|(i, (_, c))| (i, *c));
        side.copy_from_slice(&start);
        match best {
            Some((i, c)) if c < best_cut => {
                for &(d, _) in &moves[..=i] {
                    side[d] = !side[d];
                }
                best_cut = c;
            }
            _ => return side,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::Rules;
    use recant_spice::asap7::Flavor;
    use recant_spice::s2lal::Cell;

    /// Cells up to the latch are one leaf; each net local to one of the
    /// CSWAP's parts (a mux's output and internal nodes, a buffer's
    /// output) lies in one leaf or two neighbouring ones.
    #[test]
    fn leaves_keep_local_nets() {
        let r = Rules::asap7();
        for c in [Cell::Buffer, Cell::And, Cell::Latch] {
            let s = Schematic::lal2(&r, c, Flavor::Sram);
            for t in trees(&s) {
                assert_eq!(t.leaves().len(), 1, "{}", s.name);
            }
        }
        let s = Schematic::lal2(&r, Cell::Cswap, Flavor::Sram);
        let [t, _] = trees(&s);
        let leaves = t.leaves();
        assert!(leaves.len() >= 4 && leaves.iter().all(|l| l.len() <= LEAF));
        let local = |n: &str| ["ao", "bo", "co"].iter().any(|p| n.starts_with(p));
        let mut seen = 0;
        for f in &s.fets {
            for net in [&f.d, &f.s].into_iter().filter(|n| local(n)) {
                let mut on: Vec<usize> = (0..s.fets.len())
                    .filter(|&i| s.fets[i].d == *net || s.fets[i].s == *net)
                    .filter_map(|d| leaves.iter().position(|l| l.contains(&d)))
                    .collect();
                on.sort();
                on.dedup();
                assert!(
                    on.len() <= 2 && on[on.len() - 1] - on[0] < 2,
                    "{net}: {on:?}"
                );
                seen += 1;
            }
        }
        assert!(seen > 0);
        let mut f = t.clone();
        f.flip(0);
        assert_ne!(f, t);
        f.flip(0);
        assert_eq!(f, t);
    }

    fn ref_cut(side: &BTreeMap<usize, bool>, nets: &[Vec<usize>]) -> usize {
        nets.iter()
            .filter(|n| {
                let mut s = n.iter().filter_map(|d| side.get(d));
                let first = s.next();
                first.is_some_and(|f| s.any(|x| x != f))
            })
            .count()
    }

    fn ref_walk(cells: &[usize], nets: &[Vec<usize>], of: &[Vec<usize>], k: usize) -> Vec<usize> {
        let mut seen: BTreeMap<usize, bool> = cells.iter().map(|&c| (c, false)).collect();
        let mut order = Vec::with_capacity(cells.len());
        let starts = std::iter::once(cells[k]).chain(cells.iter().copied());
        for s in starts {
            if seen[&s] {
                continue;
            }
            seen.insert(s, true);
            let mut queue = std::collections::VecDeque::from([s]);
            while let Some(c) = queue.pop_front() {
                order.push(c);
                for d in of[c].iter().flat_map(|&e| &nets[e]) {
                    if seen.get(d) == Some(&false) {
                        seen.insert(*d, true);
                        queue.push_back(*d);
                    }
                }
            }
        }
        order
    }

    fn ref_refine(
        cells: &[usize],
        nets: &[Vec<usize>],
        of: &[Vec<usize>],
        mut side: BTreeMap<usize, bool>,
    ) -> BTreeMap<usize, bool> {
        let n = cells.len();
        let (lo, hi) = (n / 3, n - n / 3);
        let gain = |side: &BTreeMap<usize, bool>, c: usize| -> i64 {
            let me = side[&c];
            of[c]
                .iter()
                .map(|&k| {
                    let (mut same, mut other) = (0, 0);
                    for d in &nets[k] {
                        match side.get(d) {
                            Some(x) if *x == me => same += 1,
                            Some(_) => other += 1,
                            None => {}
                        }
                    }
                    i64::from(same == 1 && other > 0) - i64::from(other == 0 && same > 1)
                })
                .sum()
        };
        let mut best_cut = ref_cut(&side, nets);
        loop {
            let start = side.clone();
            let mut locked = vec![false; n];
            let mut moves = Vec::new();
            let mut ones = side.values().filter(|x| **x).count();
            for _ in 0..n {
                let pick = (0..n)
                    .filter(|&k| !locked[k])
                    .filter(|&k| {
                        let to_one = !side[&cells[k]];
                        let o = if to_one { ones + 1 } else { ones - 1 };
                        (lo..=hi).contains(&o)
                    })
                    .max_by_key(|&k| (gain(&side, cells[k]), std::cmp::Reverse(k)));
                let Some(k) = pick else { break };
                locked[k] = true;
                let c = cells[k];
                let to = !side[&c];
                ones = if to { ones + 1 } else { ones - 1 };
                side.insert(c, to);
                moves.push((c, ref_cut(&side, nets)));
            }
            let best = moves
                .iter()
                .enumerate()
                .min_by_key(|(i, (_, c))| (*c, *i))
                .map(|(i, (_, c))| (i, *c));
            side = start;
            match best {
                Some((i, c)) if c < best_cut => {
                    for (d, _) in &moves[..=i] {
                        let x = side[d];
                        side.insert(*d, !x);
                    }
                    best_cut = c;
                }
                _ => return side,
            }
        }
    }

    fn ref_bisect(
        cells: &[usize],
        nets: &[Vec<usize>],
        of: &[Vec<usize>],
        walks: bool,
    ) -> BTreeMap<usize, bool> {
        let n = cells.len();
        let halves = |order: &[usize]| -> BTreeMap<usize, bool> {
            (order.iter().enumerate())
                .map(|(k, &c)| (c, k >= n / 2))
                .collect()
        };
        let mut best = ref_refine(cells, nets, of, halves(cells));
        let mut fewest = ref_cut(&best, nets);
        for k in (0..n).step_by((n / 8).max(1)).filter(|_| walks) {
            let side = ref_refine(cells, nets, of, halves(&ref_walk(cells, nets, of, k)));
            let c = ref_cut(&side, nets);
            if c < fewest {
                (best, fewest) = (side, c);
            }
        }
        best
    }

    #[test]
    fn dense_bisect_and_refine_match_btreemap_reference() {
        use recant_spice::lal2_chain::Op;
        let r = Rules::asap7();
        let schematics = [
            Schematic::lal2(&r, Cell::Buffer, Flavor::Sram),
            Schematic::lal2(&r, Cell::And, Flavor::Sram),
            Schematic::lal2(&r, Cell::Latch, Flavor::Sram),
            Schematic::lal2(&r, Cell::Cswap, Flavor::Sram),
            crate::stage_cell::schematic(&r, Op::And, Flavor::Sram),
            crate::stage_cell::schematic(&r, Op::Xor, Flavor::Sram),
        ];
        for s in &schematics {
            let (nets, of) = incidence(s);
            let all: Vec<usize> = (0..s.fets.len()).collect();
            let sub: Vec<usize> = (0..s.fets.len()).step_by(2).collect();
            for cells in [&all[..], &sub[..]] {
                for walks in [false, true] {
                    let got = bisect(cells, &nets, &of, walks);
                    let want = ref_bisect(cells, &nets, &of, walks);
                    for &c in cells {
                        assert_eq!(got[c], want[&c], "{} cell {c} walks={walks}", s.name);
                    }
                }
            }
        }
    }
}
