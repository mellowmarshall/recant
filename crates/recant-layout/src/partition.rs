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

/// The bisection tree of `s`'s devices.
pub fn tree(s: &Schematic) -> Tree {
    let nets = nets(s);
    let mut of: Vec<Vec<usize>> = vec![Vec::new(); s.fets.len()];
    for (k, n) in nets.iter().enumerate() {
        for &d in n {
            of[d].push(k);
        }
    }
    split(&(0..s.fets.len()).collect::<Vec<_>>(), &nets, &of)
}

fn split(cells: &[usize], nets: &[Vec<usize>], of: &[Vec<usize>]) -> Tree {
    if cells.len() <= LEAF {
        return Tree::Leaf(cells.to_vec());
    }
    let side = bisect(cells, nets, of);
    let (a, b): (Vec<usize>, Vec<usize>) = cells.iter().partition(|c| !side[c]);
    Tree::Split(Box::new(split(&a, nets, of)), Box::new(split(&b, nets, of)))
}

/// The cut of a side assignment: nets of `cells` on both sides.
fn cut(side: &BTreeMap<usize, bool>, nets: &[Vec<usize>]) -> usize {
    nets.iter()
        .filter(|n| {
            let mut s = n.iter().filter_map(|d| side.get(d));
            let first = s.next();
            first.is_some_and(|f| s.any(|x| x != f))
        })
        .count()
}

/// Split `cells` in two (each side within a third of half), minimising
/// the nets cut: Fiduccia–Mattheyses passes from the halves in index
/// order (the builder's order), each pass moving every cell once by best
/// gain and keeping the best prefix. `true` = the second half.
fn bisect(cells: &[usize], nets: &[Vec<usize>], of: &[Vec<usize>]) -> BTreeMap<usize, bool> {
    let n = cells.len();
    let mut side: BTreeMap<usize, bool> = cells
        .iter()
        .enumerate()
        .map(|(k, &c)| (c, k >= n / 2))
        .collect();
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
                // alone on its side: the move uncuts the net; the net all
                // on its side: the move cuts it
                i64::from(same == 1 && other > 0) - i64::from(other == 0 && same > 1)
            })
            .sum()
    };
    let mut best_cut = cut(&side, nets);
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
            moves.push((c, cut(&side, nets)));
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
            assert_eq!(tree(&s).leaves().len(), 1, "{}", s.name);
        }
        let s = Schematic::lal2(&r, Cell::Cswap, Flavor::Sram);
        let t = tree(&s);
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
}
