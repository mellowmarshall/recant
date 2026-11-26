//! The site layer of the walk (slices 5 and 6): the store on a cluster
//! of `K` PEs (sites) joined in a chain by mesh links, and the code of
//! one procedure as events on those sites. One PE is the cluster of
//! `K = 1`, on which no word ever moves.
//!
//! Store variable `v` has a home `(site, register)` for the whole
//! program (`spread::homes`), and each site has its own register plan
//! ([`Regs`]: its homed variables, its constants, its temporaries down
//! from `r31`). An expression names each store variable by its cell
//! (cell `v + 1`, as `clean` does).
//!
//! - **Update** `d op= e` under an optional guard runs on the site of
//!   `d` (a store cell or a guard temporary). A guard on another site
//!   is borrowed first, then each distinct cell of `e` homed elsewhere,
//!   in first-occurrence order (a cell that is also the guard's is
//!   borrowed once): its word moves over the chain into a fresh zero
//!   temporary of `d`'s site (a site between passes it through one
//!   relay temporary, 0 again at once), so the selector ([`Sel`]) reads
//!   it as a local register. After the update each borrowed word goes
//!   back the same way into its home (which its move left at 0), newest
//!   first, so the temporaries unwind as a stack.
//! - **Swap** of two cells on one site is `SWAP` (guarded: `CSWAP`).
//!   Across sites, the second word is borrowed into a temporary of the
//!   first's site, then the guard if it is elsewhere; the (guarded) swap
//!   runs there, the guard goes back, and the temporary (the first's old
//!   word when the swap ran, else the second's own) goes back into the
//!   second's home.
//!
//! [`Code`] counts each site's operations (a move is one on each of its
//! two sites) and refuses as soon as one passes [`MAX_OPS`]
//! ([`MapError::TooLong`]). Its events invert as a whole: in reverse
//! order, each operation by its [`Op::inverse`] and each move by the
//! move back.

use super::MAX_OPS;
use super::error::MapError;
use super::guard::Guard;
use super::mesh::Ev;
use super::regs::Regs;
use super::select::{Res, Sel};
use crate::op::{Op, Reg};
use recant_mir::ir::{Dir, Expr, UpdateOp, Value};
use std::collections::HashMap;

/// The code of one procedure (or one dropped arm): events in program
/// order, and each site's operation count.
#[derive(Clone, Debug)]
pub(super) struct Code {
    /// The events.
    pub(super) evs: Vec<Ev>,
    len: Vec<usize>,
}

impl Code {
    /// No code, on `sites` sites.
    pub(super) fn new(sites: usize) -> Code {
        Code {
            evs: Vec::new(),
            len: vec![0; sites],
        }
    }

    /// Refuse once a site's code passes [`MAX_OPS`].
    fn bounded(&self) -> Res {
        match self.len.iter().copied().max() {
            Some(ops) if ops > MAX_OPS => Err(MapError::TooLong { ops }),
            _ => Ok(()),
        }
    }

    /// Append `ops` as operations of site `s`.
    fn ops(&mut self, s: usize, ops: Vec<Op>) -> Res {
        self.len[s] += ops.len();
        self.evs.extend(ops.into_iter().map(|op| Ev::Op(s, op)));
        self.bounded()
    }

    /// Append one move.
    fn mv(&mut self, from: usize, to: usize, s: Reg, d: Reg) -> Res {
        self.evs.push(Ev::Move { from, to, s, d });
        self.len[from] += 1;
        self.len[to] += 1;
        self.bounded()
    }

    /// The events from `start` on, as code of their own.
    pub(super) fn since(&self, start: usize) -> Code {
        let mut tail = Code::new(self.len.len());
        for &ev in &self.evs[start..] {
            match ev {
                Ev::Op(s, _) => tail.len[s] += 1,
                Ev::Move { from, to, .. } => {
                    tail.len[from] += 1;
                    tail.len[to] += 1;
                }
            }
            tail.evs.push(ev);
        }
        tail
    }

    /// Append `body` (`Forward`), or its inverse (`Backward`), refusing
    /// before it grows if a site would pass [`MAX_OPS`].
    pub(super) fn append(&mut self, body: &Code, dir: Dir) -> Res {
        let total = (self.len.iter().zip(&body.len))
            .map(|(&a, &b)| a.saturating_add(b))
            .max()
            .unwrap_or(0);
        if total > MAX_OPS {
            return Err(MapError::TooLong { ops: total });
        }
        for &ev in &body.evs {
            if let Ev::Op(_, op) = ev {
                debug_assert!(!matches!(
                    op,
                    Op::Send { .. } | Op::Recv { .. } | Op::Unsend { .. } | Op::Unrecv { .. }
                ));
            }
        }
        self.len
            .iter_mut()
            .zip(&body.len)
            .for_each(|(a, b)| *a += b);
        match dir {
            Dir::Forward => self.evs.extend_from_slice(&body.evs),
            Dir::Backward => self.evs.extend(body.evs.iter().rev().map(|&ev| match ev {
                Ev::Op(s, op) => Ev::Op(s, op.inverse()),
                Ev::Move { from, to, s, d } => Ev::Move {
                    from: to,
                    to: from,
                    s: d,
                    d: s,
                },
            })),
        }
        Ok(())
    }
}

/// Where an arm's guard is: a register of a site, which is a store cell
/// or (`None`) a guard temporary, and when it is active.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct At {
    /// The site.
    pub(super) site: usize,
    /// The register on it.
    pub(super) reg: Reg,
    /// The store cell it is, if any.
    pub(super) cell: Option<usize>,
    /// Active on a non-zero word.
    pub(super) on: bool,
}

/// The store's homes and each site's register plan.
pub(super) struct Sites<'h> {
    /// Store variable `v`'s home.
    pub(super) home: &'h [(usize, Reg)],
    /// Each site's plan.
    pub(super) regs: Vec<Regs>,
}

/// Borrowed words: (home site, home register, temporary).
type Guests = Vec<(usize, Reg, Reg)>;

impl Sites<'_> {
    /// The home of cell `n` (store variable `n - 1`).
    pub(super) fn cell(&self, n: usize) -> (usize, Reg) {
        self.home[n - 1]
    }

    /// Each site's temporary depth.
    pub(super) fn depths(&self) -> Vec<usize> {
        self.regs.iter().map(Regs::depth).collect()
    }

    /// Borrow the word in `(from, fr)` into a fresh temporary of `to`.
    fn borrow(
        &mut self,
        code: &mut Code,
        from: usize,
        fr: Reg,
        to: usize,
    ) -> Result<Reg, MapError> {
        let t = self.regs[to].push_temp();
        self.carry(code, from, fr, to, t)?;
        Ok(t)
    }

    /// Return the borrowed words of site `s`, newest first.
    fn give_back(&mut self, code: &mut Code, s: usize, guests: Guests) -> Res {
        for &(hs, hr, t) in guests.iter().rev() {
            self.carry(code, s, t, hs, hr)?;
            self.regs[s].pop_temp();
        }
        Ok(())
    }

    /// The guard `g` as a register of site `s` (borrowed if it is
    /// elsewhere).
    fn guard_on(
        &mut self,
        code: &mut Code,
        s: usize,
        g: At,
        guests: &mut Guests,
    ) -> Result<Reg, MapError> {
        if g.site == s {
            return Ok(g.reg);
        }
        let t = self.borrow(code, g.site, g.reg, s)?;
        guests.push((g.site, g.reg, t));
        Ok(t)
    }

    /// `d op= e` (`e` on cells) on site `s`, when `guard` is active.
    pub(super) fn update(
        &mut self,
        code: &mut Code,
        s: usize,
        d: Reg,
        op: UpdateOp,
        e: &Expr,
        guard: Option<At>,
    ) -> Res {
        let mut guests = Guests::new();
        let mut local: HashMap<Value, Reg> = HashMap::new();
        let g = match guard {
            Some(g) => {
                let reg = self.guard_on(code, s, g, &mut guests)?;
                if let Some(n) = g.cell {
                    local.insert(Value(n as u32), reg);
                }
                Some(Guard { reg, on: g.on })
            }
            None => None,
        };
        let mut cells = Vec::new();
        e.each_value(&mut |v| cells.push(v));
        for v in cells {
            if local.contains_key(&v) {
                continue;
            }
            let (hs, hr) = self.cell(v.0 as usize);
            let reg = if hs == s {
                hr
            } else {
                let t = self.borrow(code, hs, hr, s)?;
                guests.push((hs, hr, t));
                t
            };
            local.insert(v, reg);
        }
        let mut ops = Vec::new();
        let base = code.len[s];
        let mut sel = Sel::new(&mut self.regs[s], &local, &mut ops, base);
        match g {
            None => sel.update(op, d, e)?,
            Some(g) => sel.guarded(g, op, d, e)?,
        }
        code.ops(s, ops)?;
        self.give_back(code, s, guests)
    }

    /// Exchange cells `a` and `b` when `guard` is active.
    pub(super) fn swap(&mut self, code: &mut Code, a: usize, b: usize, guard: Option<At>) -> Res {
        let ((sa, ra), (sb, rb)) = (self.cell(a), self.cell(b));
        let mut guests = Guests::new();
        let rb = if sb == sa {
            rb
        } else {
            let t = self.borrow(code, sb, rb, sa)?;
            guests.push((sb, rb, t));
            t
        };
        let g = match guard {
            None => None,
            Some(g) if g.cell == Some(b) => Some(Guard { reg: rb, on: g.on }),
            Some(g) => {
                let reg = self.guard_on(code, sa, g, &mut guests)?;
                Some(Guard { reg, on: g.on })
            }
        };
        let (mut ops, none) = (Vec::new(), HashMap::new());
        let base = code.len[sa];
        let mut sel = Sel::new(&mut self.regs[sa], &none, &mut ops, base);
        match g {
            None => sel.push(Op::Swap { a: ra, b: rb })?,
            Some(g) => sel.guarded_swap(g, ra, rb)?,
        }
        code.ops(sa, ops)?;
        self.give_back(code, sa, guests)
    }

    /// Move the word in register `fr` of site `from` into the zero
    /// register `tr` of site `to`, through one relay temporary on each
    /// site between.
    fn carry(&mut self, code: &mut Code, from: usize, fr: Reg, to: usize, tr: Reg) -> Res {
        let (mut at, mut r) = (from, fr);
        while at != to {
            let next = if to > at { at + 1 } else { at - 1 };
            let into = if next == to {
                tr
            } else {
                self.regs[next].push_temp()
            };
            code.mv(at, next, r, into)?;
            if at != from {
                self.regs[at].pop_temp();
            }
            (at, r) = (next, into);
        }
        Ok(())
    }
}
