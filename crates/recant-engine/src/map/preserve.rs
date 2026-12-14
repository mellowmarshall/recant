//! Condition preservation across an `if`'s arms (slice 11).
//!
//! A mapped `if` evaluates its condition `c` into a guard at the fork and
//! clears that guard by evaluating `c` again at the join, so `c` must have
//! the same value at the join as at the fork. Slices 4 to 10 proved this
//! only when no arm writes a cell `c` reads. Slice 11 also accepts an arm
//! that writes a cell `n` that `c` reads only through masks `n & K`, when
//! every write to `n` in either arm (nested `if`s and loops too) is
//! `n ^= L` with a literal `L` and `L & K == 0`. XOR with such constants
//! never changes the bits `c` observes, in any order or count, so `c` keeps
//! its value. This is the in-place reversible CRC-32 bit step of
//! `scoped/crc32_byte.rc` (`if st.reg & TOP_BIT then st.reg ^= POLY_LO`,
//! with bit 31 of `POLY_LO` clear). A condition that reads `n` bare (not
//! masked by a literal) observes every bit, and when it is the bare cell
//! the guard is that cell's own register, so any write to such a cell is
//! still refused.

use super::clean::{self, Step};
use crate::op::NREGS;
use recant_mir::ir::{BinOp, Expr, UpdateOp};

/// The bits of each cell that `e` observes, as `(cell, mask)` entries
/// (one per occurrence; a cell may appear more than once).
fn observed(e: &Expr, out: &mut Vec<(usize, u32)>) {
    match e {
        Expr::Lit(_) => {}
        Expr::Val(v) => out.push((v.0 as usize, u32::MAX)),
        Expr::Bin(BinOp::And, a, b) => match (a.as_ref(), b.as_ref()) {
            (Expr::Val(v), Expr::Lit(k)) | (Expr::Lit(k), Expr::Val(v)) => {
                out.push((v.0 as usize, *k));
            }
            _ => {
                observed(a, out);
                observed(b, out);
            }
        },
        Expr::Bin(_, a, b) => {
            observed(a, out);
            observed(b, out);
        }
        Expr::Not(a) | Expr::Shift(_, a, _) => observed(a, out),
        Expr::Wide(_, args) => args.iter().for_each(|a| observed(a, out)),
    }
}

/// The joined mask `c` observes on `cell`, if `c` reads it.
fn mask(obs: &[(usize, u32)], cell: usize) -> Option<u32> {
    obs.iter()
        .filter(|&&(n, _)| n == cell)
        .map(|&(_, k)| k)
        .reduce(|a, b| a | b)
}

/// Does every write in `steps` to a cell of `obs` leave its observed bits
/// unchanged (a literal `^=` outside a partial mask)?
fn keeps(steps: &[Step], obs: &[(usize, u32)], cells: usize) -> bool {
    steps.iter().all(|s| match s {
        Step::Update { op, d, e } => match mask(obs, *d) {
            None => true,
            Some(k) => {
                k != u32::MAX && *op == UpdateOp::Xor && matches!(e, Expr::Lit(l) if l & k == 0)
            }
        },
        Step::If { t, f, .. } => keeps(t, obs, cells) && keeps(f, obs, cells),
        Step::Loop { body, ret, .. } => keeps(body, obs, cells) && keeps(ret, obs, cells),
        other => {
            let w = clean::writes(std::slice::from_ref(other), cells);
            obs.iter()
                .all(|&(n, _)| !w.get(n).copied().unwrap_or(false))
        }
    })
}

/// Does condition `c` (on cells) keep its value across arms `t` and `f`
/// of a walk over `homes` flat cells?
pub(super) fn holds(c: &Expr, t: &[Step], f: &[Step], homes: usize) -> bool {
    let cells = (homes + 1).max(NREGS);
    let mut obs = Vec::new();
    observed(c, &mut obs);
    keeps(t, &obs, cells) && keeps(f, &obs, cells)
}
