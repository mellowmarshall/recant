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
//! leave two dummies between their actives). The NMOS runs fill
//! the columns from the left; each PMOS run takes the free offset and
//! orientation where most of its gates share a column with an NMOS of the
//! same gate net, so that column's gate stripe is not cut.

use crate::schematic::{Fet, Schematic};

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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
/// module notes).
pub fn place(s: &Schematic, breaks: usize) -> Plan {
    let idx = |nmos: bool| -> Vec<usize> {
        (0..s.fets.len())
            .filter(|&i| s.fets[i].nmos == nmos)
            .collect()
    };
    let mut n: Vec<Option<Placed>> = vec![None];
    for run in runs(&s.fets, &idx(true)) {
        if n.len() > 1 {
            n.extend(std::iter::repeat_n(None, breaks));
        }
        n.extend(run.into_iter().map(Some));
    }
    let mut p: Vec<Option<Placed>> = Vec::new();
    for run in runs(&s.fets, &idx(false)) {
        let mut best: Option<(i64, usize, Vec<Placed>)> = None;
        for cand in [run.clone(), reversed(&run)] {
            let len = cand.len();
            for start in 1..n.len() + len + breaks + 1 {
                let free = |c: usize| p.get(c).is_none_or(Option::is_none);
                let lo = start.saturating_sub(breaks);
                if !(lo..start + len + breaks).all(free) {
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
                let score = 4 * matches - 4 * overhang - start as i64 / 64;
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
    let cols = n.len().max(p.len()) + 1;
    n.resize(cols, None);
    p.resize(cols, None);
    Plan { n, p }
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
}
