//! The walk over a checked module (S2, S3, S5, S6; slices 4 and 6):
//! `main` and every procedure it reaches, each straight-line code and
//! structured `if`s ([`super::region`]), selected onto the sites of a
//! cluster ([`super::cluster`]; one PE is the cluster of one site).
//!
//! A value keeps the store variable of the value it consumes: an
//! update's `dst` that of its `src`, a swap's `dst.k` that of `src.k`
//! (`SWAP` exchanges the two words, so `dst.0` holds `src.1`'s word in
//! `src.0`'s home, as R-MIR's swap defines it). `begin` defines value
//! `i` as store variable `i`, and every `end`, jump, fork, join and call
//! argument list must hold it there again ([`MapError::Order`]); a head
//! defines its values the same way. So a callee runs on the caller's
//! homes as they are: a call inlines the callee's code, and an `uncall`
//! its inverse (in reverse order, each operation's [`Op::inverse`] and
//! each move back: [`Code::append`]). Each callee's forward code is
//! selected once and reused (memoized by table index; a call is never
//! inside a guarded arm, so it is always selected with no temporary live
//! on any site), and every append refuses as soon as a site's code
//! passes [`MAX_OPS`](super::MAX_OPS) ([`MapError::TooLong`]). An
//! expression is selected on cells (cell `v + 1` is store variable `v`),
//! and the walk traces each instruction as a cell-level [`Step`]:
//! `main`'s steps are the clean-ancilla proof of `clean`, and an arm's
//! steps give the cells it writes.
//!
//! **`if`** (slices 4 and 6). An `if` maps when its join assertion is
//! its condition `c` on cells and no arm writes a cell `c` reads
//! ([`MapError::Assert`] otherwise): then `c` has the same value at the
//! join as at the fork, so the assertion holds on every run, and both
//! arms run as guarded code ([`super::guard`]), the true arm active when
//! `c ≠ 0` and the false one when `c = 0`. Outside every arm, a value
//! condition is its own home and any other condition is computed once
//! into a zero temporary (on the site of the first cell it reads, else
//! site 0), kept over both arms and cleared after the join. Inside an
//! arm guarded by `g`, the true arm of `if c` gets a fresh temporary
//! `h ^= c` guarded by `g` (so `h ≠ 0` exactly when `g` is active and
//! `c ≠ 0`, with no `&` of two words that are not 0 or 1), cleared after
//! the arm, and then the false arm one with `h ^= !c`. A temporary is
//! cleared by the inverse of its fill's events, in reverse order. A
//! literal condition runs its live arm with the outer guard and selects
//! the other into code that is dropped. A call inside a guarded arm is
//! refused ([`Unsupported::GuardedCall`]).

use super::clean::{self, Step, on_regs};
use super::cluster::{At, Code, Sites};
use super::error::{MapError, Unsupported};
use super::mesh::Ev;
use super::region::{self, Arm, If, Item};
use super::regs::Regs;
use crate::op::{NREGS, Reg};
use recant_mir::ir::{Dir, Expr, Instr, Module, Proc, UpdateOp, Value};
use recant_mir::wf::Checked;
use std::collections::HashMap;

/// The code of a whole program on its sites, with their register plans.
pub(super) struct Body {
    /// The events, in program order.
    pub(super) evs: Vec<Ev>,
    /// The register plan of each site (each checked to fit).
    pub(super) regs: Vec<Regs>,
    /// `main`'s instructions, one step each, on cells.
    pub(super) steps: Vec<Step>,
}

/// Select `main` of `c` and every procedure it reaches onto `sites`
/// sites, store variable `v` at `home[v]`.
pub(super) fn body(c: &Checked, home: &[(usize, Reg)], sites: usize) -> Result<Body, MapError> {
    let m = c.module();
    let mut count = vec![0; sites];
    home.iter().for_each(|&(s, _)| count[s] += 1);
    let mut w = Walk {
        m,
        sites: Sites {
            home,
            regs: count.into_iter().map(Regs::new).collect(),
        },
        stack: Vec::new(),
        memo: HashMap::new(),
        steps: Vec::new(),
    };
    let code = w.proc(&m.main, None)?;
    for r in &w.sites.regs {
        r.check()?;
    }
    Ok(Body {
        evs: code.evs,
        regs: w.sites.regs,
        steps: w.steps,
    })
}

/// The walk's state: the module, the sites, the procedures on the call
/// stack (table indices), each callee's forward code and `main`'s steps.
struct Walk<'m> {
    m: &'m Module,
    sites: Sites<'m>,
    stack: Vec<usize>,
    memo: HashMap<usize, Code>,
    steps: Vec<Step>,
}

/// The live values and their store variables.
type Vals = HashMap<Value, usize>;

impl Walk<'_> {
    /// No code on the walk's sites.
    fn code(&self) -> Code {
        Code::new(self.sites.regs.len())
    }

    /// The forward code of procedure `p` (table index `key`; `None` for
    /// `main`).
    fn proc(&mut self, p: &Proc, key: Option<usize>) -> Result<Code, MapError> {
        if let Some(k) = key {
            if self.stack.contains(&k) {
                return Err(MapError::Unsupported(Unsupported::Recursion));
            }
            self.stack.push(k);
        }
        let tree = region::tree(p).ok_or_else(|| MapError::Control {
            proc: p.name.clone(),
        })?;
        let mut vals = Vals::new();
        define(tree.begin, &mut vals);
        let (mut code, mut steps) = (self.code(), Vec::new());
        self.items(p, &tree.items, &mut vals, None, &mut code, &mut steps)?;
        in_order(p, tree.end, &mut vals)?;
        match key {
            Some(_) => drop(self.stack.pop()),
            None => self.steps = steps,
        }
        Ok(code)
    }

    /// Select a sequence of `p` under `guard`, tracing it into `steps`.
    fn items(
        &mut self,
        p: &Proc,
        items: &[Item],
        vals: &mut Vals,
        guard: Option<At>,
        code: &mut Code,
        steps: &mut Vec<Step>,
    ) -> Result<(), MapError> {
        for item in items {
            match item {
                Item::Instr(i) => {
                    steps.push(step(i, vals));
                    self.instr(p, i, vals, guard, code)?;
                }
                Item::Link { out, into } => {
                    in_order(p, out, vals)?;
                    define(into, vals);
                }
                Item::If(x) => self.branch(p, x, vals, guard, code, steps)?,
            }
        }
        Ok(())
    }

    /// Select one arm of `p` under `guard`.
    fn arm(
        &mut self,
        p: &Proc,
        arm: &Arm,
        vals: &mut Vals,
        guard: Option<At>,
        code: &mut Code,
        steps: &mut Vec<Step>,
    ) -> Result<(), MapError> {
        define(arm.head, vals);
        self.items(p, &arm.items, vals, guard, code, steps)?;
        in_order(p, arm.tail, vals)
    }

    /// Run `body` with a zero temporary `h ^= e` (under `parent`), on the
    /// site of the first cell `e` reads (else site 0), then clear `h`
    /// with the inverse of its fill's events in reverse order.
    fn with_guard(
        &mut self,
        code: &mut Code,
        e: &Expr,
        parent: Option<At>,
        body: impl FnOnce(&mut Self, At, &mut Code) -> Result<(), MapError>,
    ) -> Result<(), MapError> {
        let mut first = None;
        e.each_value(&mut |v| {
            first.get_or_insert(v.0 as usize);
        });
        let site = first.map_or(0, |n| self.sites.cell(n).0);
        let h = self.sites.regs[site].push_temp();
        let depths = self.sites.depths();
        let start = code.evs.len();
        self.sites.update(code, site, h, UpdateOp::Xor, e, parent)?;
        let fill = code.since(start);
        let at = At {
            site,
            reg: h,
            cell: None,
            on: true,
        };
        body(self, at, code)?;
        debug_assert_eq!(self.sites.depths(), depths, "the fill's depths");
        code.append(&fill, Dir::Backward)?;
        self.sites.regs[site].pop_temp();
        Ok(())
    }

    /// Select the structured `if` `x` of `p` under `guard`.
    fn branch(
        &mut self,
        p: &Proc,
        x: &If,
        vals: &mut Vals,
        guard: Option<At>,
        code: &mut Code,
        steps: &mut Vec<Step>,
    ) -> Result<(), MapError> {
        let c = on_link(p, x.cond, x.out)?;
        if on_link(p, x.assert, x.join)? != c {
            return Err(assert(p));
        }
        in_order(p, x.out, vals)?;
        let [t, f] = &x.arms;
        let (mut ts, mut fs) = (Vec::new(), Vec::new());
        let on = |g: At, on| Some(At { on, ..g });
        match (&c, guard) {
            (Expr::Lit(k), _) => {
                let mut dead = self.code();
                let (to_t, to_f) = match *k {
                    0 => (&mut dead, &mut *code),
                    _ => (&mut *code, &mut dead),
                };
                self.arm(p, t, vals, guard, to_t, &mut ts)?;
                self.arm(p, f, vals, guard, to_f, &mut fs)?;
            }
            (Expr::Val(v), None) => {
                let n = v.0 as usize;
                let (site, reg) = self.sites.cell(n);
                let g = At {
                    site,
                    reg,
                    cell: Some(n),
                    on: true,
                };
                self.arm(p, t, vals, on(g, true), code, &mut ts)?;
                self.arm(p, f, vals, on(g, false), code, &mut fs)?;
            }
            (_, None) => self.with_guard(code, &c, None, |w, h, code| {
                w.arm(p, t, vals, on(h, true), code, &mut ts)?;
                w.arm(p, f, vals, on(h, false), code, &mut fs)
            })?,
            (_, Some(g)) => {
                let not = Expr::Not(Box::new(c.clone()));
                for (arm, e, trace) in [(t, &c, &mut ts), (f, &not, &mut fs)] {
                    self.with_guard(code, e, Some(g), |w, h, code| {
                        w.arm(p, arm, vals, Some(h), code, trace)
                    })?;
                }
            }
        }
        let cells = (self.sites.home.len() + 1).max(NREGS);
        let (wt, wf) = (clean::writes(&ts, cells), clean::writes(&fs, cells));
        let mut clobbered = false;
        c.each_value(&mut |v| clobbered |= wt[v.0 as usize] || wf[v.0 as usize]);
        if clobbered {
            return Err(assert(p));
        }
        define(x.join, vals);
        steps.push(Step::If { c, t: ts, f: fs });
        Ok(())
    }

    /// Select one instruction of `p` under `guard`.
    fn instr(
        &mut self,
        p: &Proc,
        instr: &Instr,
        vals: &mut Vals,
        guard: Option<At>,
        code: &mut Code,
    ) -> Result<(), MapError> {
        let mut take = |v: &Value| vals.remove(v).ok_or_else(|| order(p));
        match instr {
            Instr::Update { op, dst, src, e } => {
                let d = take(src)?;
                let e = cells(p, e, vals)?;
                let (s, r) = self.sites.home[d];
                self.sites.update(code, s, r, *op, &e, guard)?;
                vals.insert(*dst, d);
            }
            Instr::Swap { dst, src } => {
                let (a, b) = (take(&src.0)?, take(&src.1)?);
                self.sites.swap(code, a + 1, b + 1, guard)?;
                vals.insert(dst.0, a);
                vals.insert(dst.1, b);
            }
            Instr::Call { .. } if guard.is_some() => {
                return Err(MapError::Unsupported(Unsupported::GuardedCall));
            }
            Instr::Call {
                dir,
                proc,
                args,
                results,
            } => {
                in_order(p, args, vals)?;
                let callee = match self.memo.get(proc) {
                    Some(callee) => callee.clone(),
                    None => {
                        let callee = self.proc(&self.m.procs[*proc], Some(*proc))?;
                        self.memo.insert(*proc, callee.clone());
                        callee
                    }
                };
                code.append(&callee, *dir)?;
                define(results, vals);
            }
            Instr::Mem { .. } => return Err(MapError::Unsupported(Unsupported::Memory)),
            Instr::Flag { .. } => return Err(MapError::Unsupported(Unsupported::Park)),
        }
        Ok(())
    }
}

/// Define `values`, value `i` as store variable `i`.
fn define(values: &[Value], vals: &mut Vals) {
    vals.extend(values.iter().enumerate().map(|(i, &v)| (v, i)));
}

/// Take `values` out of `vals`, refusing unless value `i` is store
/// variable `i`.
fn in_order(p: &Proc, values: &[Value], vals: &mut Vals) -> Result<(), MapError> {
    for (i, v) in values.iter().enumerate() {
        if vals.remove(v) != Some(i) {
            return Err(order(p));
        }
    }
    Ok(())
}

/// `e` on cells, every value of it live in `vals`.
fn cells(p: &Proc, e: &Expr, vals: &Vals) -> Result<Expr, MapError> {
    let mut live = true;
    e.each_value(&mut |v| live &= vals.contains_key(&v));
    if !live {
        return Err(order(p));
    }
    Ok(on_regs(e, &|v| vals.get(&v).map_or(0, |&i| i + 1)))
}

/// `e`, over the values of a link, on cells (value `i` of the link is
/// store variable `i`).
fn on_link(p: &Proc, e: &Expr, values: &[Value]) -> Result<Expr, MapError> {
    let mut at = Vals::new();
    define(values, &mut at);
    cells(p, e, &at)
}

/// A value not live, or out of store order, in `p`.
fn order(p: &Proc) -> MapError {
    MapError::Order {
        proc: p.name.clone(),
    }
}

/// An `if` of `p` whose assertion is not proved.
fn assert(p: &Proc) -> MapError {
    MapError::Assert {
        proc: p.name.clone(),
    }
}

/// The cell-level step of `instr`, with `vals` as before it.
fn step(instr: &Instr, vals: &Vals) -> Step {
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
