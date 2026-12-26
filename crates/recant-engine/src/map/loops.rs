//! Counted fixed-bound reversible loops (slice 7): entry-assertion proof,
//! trip-count resolution, and lowering onto repeated chunks (structural
//! classification lives in [`super::loop_classify`]).

use super::clean::Step;
use super::error::MapError;
use super::loop_classify::{Form, advance, classify, trips_body};
use super::mem;
use super::region::Loop;
use super::state::State;
use super::walk::{Ctx, Walk, assert, control, define, in_order};
use recant_mir::ir::{Dir, Proc};
use std::collections::HashMap;
use std::hash::Hash;

fn rollback_journal<K: Eq + Hash, V>(
    map: &mut HashMap<K, V>,
    log: &mut Vec<(K, Option<V>)>,
    mark: usize,
) {
    for (key, prev) in log.drain(mark..).rev() {
        if let Some(old) = prev {
            map.insert(key, old);
        } else {
            map.remove(&key);
        }
    }
}

/// Resolved bounds and post-loop constant values for one loop activation.
pub(super) struct Plan {
    pub(super) trips: u32,
    pub(super) entry_var: usize,
    pub(super) exit_var: usize,
    pub(super) post: Vec<(usize, u32)>,
    pub(super) has_ret: bool,
}

/// Prove entry assertions and resolve trip count + post-loop constants.
fn resolve(p: &Proc, form: Form, state: &mut State, steps: &[Step]) -> Result<Plan, MapError> {
    match form {
        Form::Return { idx, lo, hi, trips } => {
            if !state.prove_const(idx, lo, steps) {
                return Err(assert(p));
            }
            Ok(Plan {
                trips,
                entry_var: idx,
                exit_var: idx,
                post: vec![(idx, hi)],
                has_ret: true,
            })
        }
        Form::Body {
            entry_var,
            entry_lo,
            entry_op,
            exit_var,
            exit_hi,
            exit_op,
        } => {
            if !state.prove_const(entry_var, entry_lo, steps) {
                return Err(assert(p));
            }
            let exit_lo = if exit_var == entry_var {
                entry_lo
            } else {
                state.prove_zero(exit_var, steps);
                state.known[exit_var].ok_or_else(|| assert(p))?
            };
            let trips = trips_body(exit_lo, exit_hi, exit_op).ok_or_else(|| control(p))?;
            let entry_end = advance(entry_lo, entry_op, trips).ok_or_else(|| control(p))?;
            let post = if entry_var == exit_var {
                vec![(exit_var, exit_hi)]
            } else {
                vec![(exit_var, exit_hi), (entry_var, entry_end)]
            };
            Ok(Plan {
                trips,
                entry_var,
                exit_var,
                post,
                has_ret: false,
            })
        }
    }
}

impl Walk<'_> {
    fn begin_memo_scope(&mut self) -> usize {
        self.memo_depth += 1;
        self.memo_log.len()
    }

    fn rollback_memo(&mut self, mark: usize) {
        rollback_journal(&mut self.memo, &mut self.memo_log, mark);
    }

    fn end_memo_scope(&mut self) {
        self.memo_depth -= 1;
        if self.memo_depth == 0 {
            self.memo_log.clear();
        }
    }

    /// Select the counted fixed-bound loop `lp` of `p` in `ctx`.
    pub(super) fn loop_item(&mut self, p: &Proc, lp: &Loop, ctx: &mut Ctx) -> Result<(), MapError> {
        let vars = self.m.vars.len();
        let total = self.total();
        let form = classify(p, lp, vars)?;
        in_order(p, lp.enter, &mut ctx.vals)?;
        let plan = resolve(p, form, &mut ctx.state, &ctx.steps)?;
        if mem::loop_needs_unroll(self.m, p, lp, &plan, self.msize)? {
            return mem::unroll_loop(self, p, lp, &plan, ctx);
        }
        let mut body = self.loop_body(p, lp, ctx, &plan)?;
        if plan.has_ret && body.writes.all[plan.entry_var] {
            return Err(control(p));
        }
        if !plan.has_ret && (body.writes.calls[plan.entry_var] || body.writes.calls[plan.exit_var])
        {
            return Err(control(p));
        }
        let mut ret_steps = Vec::new();
        if plan.has_ret && plan.trips > 1 {
            let mut rctx = Ctx::fresh(
                ctx.guard,
                self.code(),
                State::from_known(vec![None; total], self.msize > 0),
                total,
            );
            define(lp.ret.head, &mut rctx.vals);
            self.items(p, &lp.ret.items, &mut rctx)?;
            in_order(p, lp.ret.tail, &mut rctx.vals)?;
            let mut iter = body.code.clone();
            iter.append(&rctx.code, Dir::Forward)?;
            ctx.code.append_repeat(&iter, plan.trips - 1)?;
            ctx.code.append(&body.code, Dir::Forward)?;
            ctx.writes.merge(&rctx.writes);
            ret_steps = rctx.steps;
        } else if plan.has_ret {
            ctx.code.append(&body.code, Dir::Forward)?;
        } else {
            ctx.code.append_repeat(&body.code, plan.trips)?;
        }
        ctx.writes.merge(&body.writes);
        ctx.steps.push(Step::Loop {
            n: plan.trips,
            body: body.steps,
            ret: ret_steps,
        });
        for (v, end) in plan.post {
            body.state.known[v] = Some(end);
        }
        ctx.state.set_known(body.state.known, ctx.steps.len());
        define(lp.after, &mut ctx.vals);
        Ok(())
    }

    /// Select `lp.body` once (`trips == 1`) or to a constant-invariant fixed
    /// point (`trips > 1`, rolling back `regs` and `memo` on each narrowing pass).
    fn loop_body(
        &mut self,
        p: &Proc,
        lp: &Loop,
        ctx: &mut Ctx,
        plan: &Plan,
    ) -> Result<Ctx, MapError> {
        let total = self.total();
        if plan.trips == 1 {
            let mut bctx = Ctx::fresh(
                ctx.guard,
                self.code(),
                State::from_known(ctx.state.known.clone(), self.msize > 0),
                total,
            );
            bctx.vals = std::mem::take(&mut ctx.vals);
            define(lp.head, &mut bctx.vals);
            self.items(p, &lp.body, &mut bctx)?;
            in_order(p, lp.exit, &mut bctx.vals)?;
            ctx.vals = std::mem::take(&mut bctx.vals);
            return Ok(bctx);
        }
        let mut inv = ctx.state.known.clone();
        inv[plan.entry_var] = None;
        inv[plan.exit_var] = None;
        let saved_regs = self.sites.regs.clone();
        let saved_vals = std::mem::take(&mut ctx.vals);
        let memo_mark = self.begin_memo_scope();
        loop {
            let mut bctx = Ctx::fresh(
                ctx.guard,
                self.code(),
                State::from_known(inv.clone(), self.msize > 0),
                total,
            );
            bctx.vals = saved_vals.clone();
            define(lp.head, &mut bctx.vals);
            let res = self
                .items(p, &lp.body, &mut bctx)
                .and_then(|()| in_order(p, lp.exit, &mut bctx.vals));
            if let Err(err) = res {
                self.rollback_memo(memo_mark);
                self.end_memo_scope();
                return Err(err);
            }
            let mut changed = false;
            for v in 0..total {
                if inv[v] == Some(0) {
                    bctx.state.prove_zero(v, &bctx.steps);
                }
                if inv[v].is_some() && bctx.state.known[v] != inv[v] {
                    inv[v] = None;
                    changed = true;
                }
            }
            if !changed {
                self.end_memo_scope();
                ctx.vals = std::mem::take(&mut bctx.vals);
                return Ok(bctx);
            }
            self.sites.regs = saved_regs.clone();
            self.rollback_memo(memo_mark);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::rollback_journal;
    use std::collections::HashMap;

    #[test]
    fn rollback_journal_handles_inserts_overwrites_and_nested_scopes() {
        let mut map = HashMap::from([(1u32, 10u32), (2, 20)]);
        let mut log = Vec::new();
        let outer = log.len();
        log.push((3, map.insert(3, 30)));
        log.push((1, map.insert(1, 11)));
        let inner = log.len();
        log.push((1, map.insert(1, 12)));
        log.push((4, map.insert(4, 40)));
        rollback_journal(&mut map, &mut log, inner);
        assert_eq!(map, HashMap::from([(1, 11), (2, 20), (3, 30)]));
        log.push((2, map.insert(2, 21)));
        rollback_journal(&mut map, &mut log, outer);
        assert_eq!(map, HashMap::from([(1, 10), (2, 20)]));
        assert!(log.is_empty());
    }
}
