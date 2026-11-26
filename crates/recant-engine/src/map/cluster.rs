//! The cluster walk (slice 5): a straight-line `main` selected onto a
//! cluster of `K` PEs (sites) joined in a chain by mesh links, for a
//! program whose registers do not fit one PE.
//!
//! Store variable `v` has a home `(site, register)` for the whole
//! program (`spread::homes`), and each site has its own register plan
//! ([`Regs`]: its homed variables, its constants, its temporaries down
//! from `r31`). A value keeps the home of the value it consumes, as on
//! one PE, and `begin` and `end` hold store variable `i` in its home
//! ([`MapError::Order`] otherwise).
//!
//! - **Update** `d op= e` runs on the site of `d`. Each distinct value
//!   of `e` homed on another site is borrowed: its word moves over the
//!   chain into a fresh zero temporary of `d`'s site (a site between
//!   passes it through one relay temporary, 0 again at once), so the
//!   unchanged selector ([`Sel`]) reads it as a local register. After
//!   the update each borrowed word goes back the same way into its home
//!   (which its move left at 0), newest first, so the temporaries unwind
//!   as a stack.
//! - **Swap** of two values on one site is `SWAP`. Across sites, the
//!   second word is borrowed into a temporary of the first's site, `SWAP`
//!   exchanges it with the first, and the temporary (now the first's old
//!   word) goes back into the second's home.
//!
//! Only `main` with one straight-line block maps on a cluster: an `if`,
//! a call or a second block is [`Unsupported::Spread`]; `EXCH`/`MXOR`
//! and park flags stay [`Unsupported::Memory`] and [`Unsupported::Park`],
//! and a loop [`MapError::Control`]. Every site's plan must fit its PE
//! ([`Regs::check`]). The walk traces `main` as the steps of `clean` on
//! cells (cell `v + 1` is the home of store variable `v`).

use super::MAX_OPS;
use super::clean::{Step, on_regs};
use super::error::{MapError, Unsupported};
use super::mesh::Ev;
use super::region::{self, Item};
use super::regs::Regs;
use super::select::Sel;
use crate::op::{Op, Reg};
use recant_mir::ir::{Expr, Instr, Proc, UpdateOp, Value};
use recant_mir::wf::Checked;
use std::collections::HashMap;

/// The cluster code of `main`.
pub(super) struct Body {
    /// The events, in program order.
    pub(super) evs: Vec<Ev>,
    /// The register plan of each site (each checked to fit).
    pub(super) regs: Vec<Regs>,
    /// `main`'s instructions, one step each, on cells.
    pub(super) steps: Vec<Step>,
}

/// The walk's state: the homes, each site's plan and operation count,
/// and the events so far.
struct Walk<'h> {
    home: &'h [(usize, Reg)],
    regs: Vec<Regs>,
    len: Vec<usize>,
    evs: Vec<Ev>,
}

/// Select `main` of `c` onto `sites` sites with store variable `v` at
/// `home[v]`.
pub(super) fn body(c: &Checked, home: &[(usize, Reg)], sites: usize) -> Result<Body, MapError> {
    let p = &c.module().main;
    let tree = region::tree(p).ok_or_else(|| MapError::Control {
        proc: p.name.clone(),
    })?;
    let mut count = vec![0; sites];
    home.iter().for_each(|&(s, _)| count[s] += 1);
    let mut w = Walk {
        home,
        regs: count.into_iter().map(Regs::new).collect(),
        len: vec![0; sites],
        evs: Vec::new(),
    };
    let mut vals: HashMap<Value, usize> = tree
        .begin
        .iter()
        .enumerate()
        .map(|(i, &v)| (v, i))
        .collect();
    let mut steps = Vec::new();
    for item in &tree.items {
        let Item::Instr(i) = item else {
            return Err(MapError::Unsupported(Unsupported::Spread));
        };
        steps.push(step(i, &vals));
        w.instr(p, i, &mut vals)?;
    }
    for (i, v) in tree.end.iter().enumerate() {
        if vals.remove(v) != Some(i) {
            return Err(order(p));
        }
    }
    for r in &w.regs {
        r.check()?;
    }
    Ok(Body {
        evs: w.evs,
        regs: w.regs,
        steps,
    })
}

impl Walk<'_> {
    /// Select one instruction of `p`.
    fn instr(
        &mut self,
        p: &Proc,
        instr: &Instr,
        vals: &mut HashMap<Value, usize>,
    ) -> Result<(), MapError> {
        let mut take = |v: &Value| vals.remove(v).ok_or_else(|| order(p));
        match instr {
            Instr::Update { op, dst, src, e } => {
                let d = take(src)?;
                self.update(p, *op, d, e, vals)?;
                vals.insert(*dst, d);
            }
            Instr::Swap { dst, src } => {
                let (a, b) = (take(&src.0)?, take(&src.1)?);
                self.swap(a, b)?;
                vals.insert(dst.0, a);
                vals.insert(dst.1, b);
            }
            Instr::Call { .. } => return Err(MapError::Unsupported(Unsupported::Spread)),
            Instr::Mem { .. } => return Err(MapError::Unsupported(Unsupported::Memory)),
            Instr::Flag { .. } => return Err(MapError::Unsupported(Unsupported::Park)),
        }
        Ok(())
    }

    /// `d op= e` on the site of store variable `d`, borrowing the values
    /// of `e` homed elsewhere.
    fn update(
        &mut self,
        p: &Proc,
        op: UpdateOp,
        d: usize,
        e: &Expr,
        vals: &HashMap<Value, usize>,
    ) -> Result<(), MapError> {
        let (ds, dr) = self.home[d];
        let mut used: Vec<(Value, usize)> = Vec::new();
        let mut live = true;
        e.each_value(&mut |v| match vals.get(&v) {
            Some(&i) if !used.contains(&(v, i)) => used.push((v, i)),
            Some(_) => {}
            None => live = false,
        });
        if !live {
            return Err(order(p));
        }
        let mut local = HashMap::new();
        let mut guests = Vec::new();
        for (v, i) in used {
            let (vs, vr) = self.home[i];
            if vs == ds {
                local.insert(v, vr);
            } else {
                let t = self.regs[ds].push_temp();
                self.carry(vs, vr, ds, t);
                local.insert(v, t);
                guests.push((vs, vr, t));
            }
        }
        let mut code = Vec::new();
        Sel::new(&mut self.regs[ds], &local, &mut code).update(op, dr, e)?;
        self.local(ds, code)?;
        for &(vs, vr, t) in guests.iter().rev() {
            self.carry(ds, t, vs, vr);
            self.regs[ds].pop_temp();
        }
        self.bounded()
    }

    /// Exchange the words of store variables `a` and `b`.
    fn swap(&mut self, a: usize, b: usize) -> Result<(), MapError> {
        let ((sa, ra), (sb, rb)) = (self.home[a], self.home[b]);
        if sa == sb {
            return self.local(sa, vec![Op::Swap { a: ra, b: rb }]);
        }
        let t = self.regs[sa].push_temp();
        self.carry(sb, rb, sa, t);
        self.local(sa, vec![Op::Swap { a: ra, b: t }])?;
        self.carry(sa, t, sb, rb);
        self.regs[sa].pop_temp();
        self.bounded()
    }

    /// Append `code` as operations of site `s`.
    fn local(&mut self, s: usize, code: Vec<Op>) -> Result<(), MapError> {
        self.len[s] += code.len();
        self.evs.extend(code.into_iter().map(|op| Ev::Op(s, op)));
        self.bounded()
    }

    /// Move the word in register `fr` of site `from` into the zero
    /// register `tr` of site `to`, through one relay temporary on each
    /// site between.
    fn carry(&mut self, from: usize, fr: Reg, to: usize, tr: Reg) {
        let (mut at, mut r) = (from, fr);
        while at != to {
            let next = if to > at { at + 1 } else { at - 1 };
            let into = if next == to {
                tr
            } else {
                self.regs[next].push_temp()
            };
            self.evs.push(Ev::Move {
                from: at,
                to: next,
                s: r,
                d: into,
            });
            self.len[at] += 1;
            self.len[next] += 1;
            if at != from {
                self.regs[at].pop_temp();
            }
            (at, r) = (next, into);
        }
    }

    /// Refuse once a site's code passes [`MAX_OPS`].
    fn bounded(&self) -> Result<(), MapError> {
        match self.len.iter().copied().max() {
            Some(ops) if ops > MAX_OPS => Err(MapError::TooLong { ops }),
            _ => Ok(()),
        }
    }
}

/// A value not live, or out of store order, in `p`.
fn order(p: &Proc) -> MapError {
    MapError::Order {
        proc: p.name.clone(),
    }
}

/// The cell-level step of `instr` (cell `v + 1` for store variable `v`),
/// with `vals` as before it.
fn step(instr: &Instr, vals: &HashMap<Value, usize>) -> Step {
    let cell = |v: Value| vals.get(&v).map_or(0, |&i| i + 1);
    match instr {
        Instr::Update { op, src, e, .. } => Step::Update {
            op: *op,
            d: cell(*src),
            e: on_regs(e, &cell),
        },
        Instr::Swap { src, .. } => Step::Swap {
            a: cell(src.0),
            b: cell(src.1),
        },
        _ => Step::Opaque,
    }
}
