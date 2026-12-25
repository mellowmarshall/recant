//! The walk over a checked module (S2, S3, S5, S6; slices 4 and 6 to 8):
//! `main` and every procedure it reaches, each straight-line code,
//! structured `if`s and counted fixed-bound loops ([`super::region`],
//! [`super::loops`]), selected onto the sites of a cluster
//! ([`super::cluster`]; one PE is the cluster of one site).
//!
//! A value keeps the store variable of the value it consumes: an
//! update's `dst` that of its `src`, a swap's `dst.k` that of `src.k`
//! (`SWAP` exchanges the two words, so `dst.0` holds `src.1`'s word in
//! `src.0`'s home, as R-MIR's swap defines it). `begin` defines value
//! `i` as store variable `i`, and every `end`, jump, fork, join and call
//! argument list must hold it there again ([`MapError::Order`]); a head
//! defines its values the same way. So a callee runs on the caller's
//! homes as they are: a call inlines the callee's chunks, and an `uncall`
//! runs the inverted procedure (`recant_mir::invert::proc`) so every
//! assertion and loop is verified in the backward direction as well. A
//! call or uncall inside a guarded `if` arm (slice 8) propagates the
//! active outer guard through the callee walk. Each
//! `(proc, dir, guard, depths, known)` activation is memoized (so
//! guarded walks never collide with unguarded ones or with live outer
//! temporary stacks), and every append refuses as soon as a site's
//! unique code passes [`MAX_OPS`](super::MAX_OPS) ([`MapError::TooLong`]).
//! An expression is selected on cells (cell `v + 1` is store variable
//! `v`), and the walk traces each instruction as a cell-level [`Step`]:
//! `main`'s steps and final constant state are the clean-ancilla proof
//! of `clean`, and an arm's steps give the cells it writes transitively.
//!
//! **`if`** (slices 4, 6 and 11, [`super::branch`]). Structured `if`s and
//! empty-arm assertion checks lower in `branch.rs`.
//!
//! **Counted loops** (slice 7, [`super::loops`]). A structured
//! `Region::Loop` maps when `loop_classify::classify` proves it a
//! fixed-trip-count loop and its entry assertion (and start counter) is
//! proved by `state::State`.

use super::clean::{self, Step, on_regs};
use super::cluster::{At, Chunk, Code, Sites};
use super::error::{MapError, Unsupported};
use super::loop_classify;
use super::mem;
use super::region::{self, Item};
use super::regs::Regs;
use super::state::{State, Writes};
use crate::op::Reg;
use recant_mir::ir::{Dir, Expr, Instr, Module, Proc, Value, Values};
use recant_mir::wf::Checked;
use std::collections::HashMap;

/// The code of a whole program on its sites, with their register plans.
pub(super) struct Body {
    /// The chunks of one record, in program order.
    pub(super) chunks: Vec<Chunk>,
    /// The register plan of each site (each checked to fit).
    pub(super) regs: Vec<Regs>,
    /// `main`'s instructions, one step each, on cells.
    pub(super) steps: Vec<Step>,
    /// Variables statically proved to hold a constant at the end of `main`.
    pub(super) known: Vec<Option<u32>>,
}

/// Memoization key: callee, direction, outer guard, live temporary depths
/// per site, and entry constant state.
pub(super) type MemoKey = (usize, Dir, Option<At>, Vec<usize>, Vec<Option<u32>>);

/// A memoized callee activation.
#[derive(Clone)]
pub(super) struct Memo {
    code: Code,
    known: Vec<Option<u32>>,
    writes: Vec<bool>,
    touched: Vec<usize>,
}

/// Select `main` of `c` and every procedure it reaches onto `sites`
/// sites, store cell `v` (`0..vars + msize`) at `home[v]`.
pub(super) fn body(
    c: &Checked,
    msize: usize,
    recv: &[usize],
    home: &[(usize, Reg)],
    sites: usize,
) -> Result<Body, MapError> {
    let m = c.module();
    let total = m.vars.len() + msize;
    let mut count = vec![0; sites];
    home.iter().for_each(|&(s, _)| count[s] += 1);
    let mut w = Walk {
        m,
        msize,
        sites: Sites {
            home,
            regs: count.into_iter().map(Regs::new).collect(),
        },
        stack: Vec::new(),
        memo: HashMap::new(),
        memo_log: Vec::new(),
        memo_depth: 0,
        steps: Vec::new(),
    };
    let mut st = State::entry(total, recv, msize > 0);
    let (code, _, _) = w.proc(&m.main, None, None, &mut st)?;
    for r in &w.sites.regs {
        r.check()?;
    }
    Ok(Body {
        chunks: code.chunks,
        regs: w.sites.regs,
        steps: w.steps,
        known: st.known,
    })
}

/// The walk's state: the module, promoted memory size, the sites, the
/// procedures on the call stack (table indices), each callee's memoized
/// activation and `main`'s steps.
pub(super) struct Walk<'m> {
    pub(super) m: &'m Module,
    pub(super) msize: usize,
    pub(super) sites: Sites<'m>,
    stack: Vec<usize>,
    pub(super) memo: HashMap<MemoKey, Memo>,
    pub(super) memo_log: Vec<(MemoKey, Option<Memo>)>,
    pub(super) memo_depth: usize,
    steps: Vec<Step>,
}

/// The live values and their store variables.
pub(super) type Vals = HashMap<Value, usize>;

/// Mutable walk state of one scope (procedure, `if` arm, or loop body).
pub(super) struct Ctx {
    pub(super) vals: Vals,
    pub(super) guard: Option<At>,
    pub(super) code: Code,
    pub(super) steps: Vec<Step>,
    pub(super) state: State,
    pub(super) writes: Writes,
}

impl Ctx {
    /// A fresh scope context with empty `vals` and `steps`.
    pub(super) fn fresh(guard: Option<At>, code: Code, state: State, vars: usize) -> Ctx {
        Ctx {
            vals: Vals::new(),
            guard,
            code,
            steps: Vec::new(),
            state,
            writes: Writes::new(vars),
        }
    }
}

impl Walk<'_> {
    /// Total promoted cells: store variables plus data-memory words.
    pub(super) fn total(&self) -> usize {
        self.m.vars.len() + self.msize
    }

    /// No code on the walk's sites.
    pub(super) fn code(&self) -> Code {
        Code::new(self.sites.regs.len())
    }

    fn insert_memo(&mut self, key: MemoKey, entry: Memo) {
        if self.memo_depth > 0 {
            let prev = self.memo.insert(key.clone(), entry);
            self.memo_log.push((key, prev));
        } else {
            self.memo.insert(key, entry);
        }
    }

    /// Select procedure `p` (table index `key`; `None` for `main`) under
    /// optional outer `guard`, updating `st` and returning its code,
    /// written-variable mask and touched cells.
    fn proc(
        &mut self,
        p: &Proc,
        key: Option<usize>,
        guard: Option<At>,
        st: &mut State,
    ) -> Result<(Code, Vec<bool>, Vec<usize>), MapError> {
        if let Some(k) = key {
            if self.stack.contains(&k) {
                return Err(MapError::Unsupported(Unsupported::Recursion));
            }
            self.stack.push(k);
        }
        let vars = self.m.vars.len();
        let tree = region::tree(p).ok_or_else(|| control(p))?;
        loop_classify::check_control(p, &tree.items, vars)?;
        let mut ctx = Ctx::fresh(guard, self.code(), st.clone(), self.total());
        define(tree.begin, &mut ctx.vals);
        let res = self.items(p, &tree.items, &mut ctx);
        if key.is_some() {
            self.stack.pop();
        }
        res?;
        in_order(p, tree.end, &mut ctx.vals)?;
        *st = ctx.state;
        let touched = clean::touched_cells(&ctx.steps);
        if key.is_none() {
            self.steps = ctx.steps;
        }
        Ok((ctx.code, ctx.writes.all, touched))
    }

    /// Select a sequence of `p` in `ctx`.
    pub(super) fn items(
        &mut self,
        p: &Proc,
        items: &[Item],
        ctx: &mut Ctx,
    ) -> Result<(), MapError> {
        for item in items {
            match item {
                Item::Instr(i) => self.instr(p, i, ctx)?,
                Item::Link { out, into } => {
                    in_order(p, out, &mut ctx.vals)?;
                    define(into, &mut ctx.vals);
                }
                Item::If(x) => self.branch(p, x, ctx)?,
                Item::Loop(lp) => self.loop_item(p, lp, ctx)?,
            }
        }
        Ok(())
    }

    /// Select one instruction of `p` in `ctx`.
    fn instr(&mut self, p: &Proc, instr: &Instr, ctx: &mut Ctx) -> Result<(), MapError> {
        let mut take = |v: &Value| ctx.vals.remove(v).ok_or_else(|| order(p));
        match instr {
            Instr::Update { op, dst, src, e } => {
                let d = take(src)?;
                let e = cells(p, e, &ctx.vals)?;
                let (s, r) = self.sites.home[d];
                self.sites.update(&mut ctx.code, s, r, *op, &e, ctx.guard)?;
                ctx.vals.insert(*dst, d);
                ctx.steps.push(Step::Update {
                    op: *op,
                    d: d + 1,
                    e: e.clone(),
                });
                ctx.state.step_update(d, *op, &e, ctx.steps.len());
                ctx.writes.all[d] = true;
            }
            Instr::Swap { dst, src } => {
                let (a, b) = (take(&src.0)?, take(&src.1)?);
                self.sites.swap(&mut ctx.code, a + 1, b + 1, ctx.guard)?;
                ctx.vals.insert(dst.0, a);
                ctx.vals.insert(dst.1, b);
                ctx.steps.push(Step::Swap { a: a + 1, b: b + 1 });
                ctx.state.step_swap(a, b, ctx.steps.len());
                ctx.writes.all[a] = true;
                ctx.writes.all[b] = true;
            }
            Instr::Call {
                dir,
                proc,
                args,
                results,
            } => {
                in_order(p, args, &mut ctx.vals)?;
                if self.stack.contains(proc) {
                    return Err(MapError::Unsupported(Unsupported::Recursion));
                }
                let depths = self.sites.depths();
                let mkey = (
                    *proc,
                    *dir,
                    ctx.guard,
                    depths.clone(),
                    ctx.state.known.clone(),
                );
                let entry = match self.memo.get(&mkey) {
                    Some(entry) => entry.clone(),
                    None => {
                        let mut cstate = State::from_known(ctx.state.known.clone(), self.msize > 0);
                        let (ccode, cwrites, ctouched) = match dir {
                            Dir::Forward => self.proc(
                                &self.m.procs[*proc],
                                Some(*proc),
                                ctx.guard,
                                &mut cstate,
                            )?,
                            Dir::Backward => {
                                let inv = recant_mir::invert::proc(&self.m.procs[*proc]);
                                self.proc(&inv, Some(*proc), ctx.guard, &mut cstate)?
                            }
                        };
                        debug_assert_eq!(self.sites.depths(), depths, "callee temp depths");
                        let entry = Memo {
                            code: ccode,
                            known: cstate.known,
                            writes: cwrites,
                            touched: ctouched,
                        };
                        self.insert_memo(mkey, entry.clone());
                        entry
                    }
                };
                ctx.code.append(&entry.code, Dir::Forward)?;
                let mut write_cells = Vec::new();
                for (v, &w) in entry.writes.iter().enumerate() {
                    ctx.writes.all[v] |= w;
                    ctx.writes.calls[v] |= w;
                    if w {
                        write_cells.push(v + 1);
                    }
                }
                ctx.steps.push(Step::Call {
                    proc: *proc,
                    dir: *dir,
                    touched: entry.touched,
                    writes: write_cells,
                });
                ctx.state.set_known(entry.known, ctx.steps.len());
                define(results, &mut ctx.vals);
            }
            Instr::Mem { op, dst, src, addr } => {
                if self.msize == 0 {
                    return Err(MapError::Unsupported(Unsupported::Memory));
                }
                let x = take(src)?;
                let addr = cells(p, addr, &ctx.vals)?;
                mem::lower_mem(self, p, *op, *dst, x, &addr, ctx)?;
            }
            Instr::Flag { .. } => return Err(MapError::Unsupported(Unsupported::Park)),
        }
        Ok(())
    }
}

/// Define `values`, value `i` as store variable `i`.
pub(super) fn define(values: &Values, vals: &mut Vals) {
    vals.extend(values.iter().enumerate().map(|(i, v)| (v, i)));
}

/// Take `values` out of `vals`, refusing unless value `i` is store
/// variable `i`.
pub(super) fn in_order(p: &Proc, values: &Values, vals: &mut Vals) -> Result<(), MapError> {
    for (i, v) in values.iter().enumerate() {
        if vals.remove(&v) != Some(i) {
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
pub(super) fn on_link(p: &Proc, e: &Expr, values: &Values) -> Result<Expr, MapError> {
    let mut at = Vals::new();
    define(values, &mut at);
    cells(p, e, &at)
}

/// A value not live, or out of store order, in `p`.
pub(super) fn order(p: &Proc) -> MapError {
    MapError::Order {
        proc: p.name.clone(),
    }
}

/// An unproved assertion in `p`.
pub(super) fn assert(p: &Proc) -> MapError {
    MapError::Assert {
        proc: p.name.clone(),
    }
}

/// Control flow outside the mapper's subset in `p`.
pub(super) fn control(p: &Proc) -> MapError {
    MapError::Control {
        proc: p.name.clone(),
    }
}
