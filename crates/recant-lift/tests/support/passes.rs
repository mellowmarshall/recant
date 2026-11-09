//! The passes of each in-place loop of a lifted program in one forward
//! run on the R-MIR interpreter (#447): the lifter emits each loop as
//! `from k == 0 do k += 1; … loop skip until c`, so a pass runs the
//! loop's `k += 1` once ([`recant_lift::relation::Header::counter`]).
//! The uncompute half's mirror runs `k -= 1` instead, so the count is of
//! the compute half, the forward plan's loop. Shared with recant-smt's
//! `lift_trips` test, which runs a counterexample's inputs here.

use recant_lift::Lifted;
use recant_mir::interp::{Ran, Site, State, run_seen};
use recant_mir::invert::Oriented;
use recant_mir::ir::{Dir, Expr, Instr, Link, Region, UpdateOp};
use std::collections::HashMap;

/// For each in-place loop of `l` (each header with no iteration, in
/// order): its block and the passes of a forward run on the inputs
/// `args` of `main`, each loop entry's passes added up. `None` when the
/// run does not end.
pub fn passes(l: &Lifted, args: &[u32]) -> Option<Vec<(String, u64)>> {
    let c = l.checked().expect("a checked module");
    let main = &c.module().main;
    // the site of each counter's `k += 1`: the top block of a loop, its
    // head's values the store in order
    let mut at: HashMap<(usize, usize), usize> = HashMap::new();
    for (b, blk) in main.blocks.iter().enumerate() {
        let Link::Fork(f) = &blk.head else { continue };
        if f.region != Region::Loop {
            continue;
        }
        for (k, i) in blk.body.iter().enumerate() {
            if let Instr::Update {
                op: UpdateOp::Add,
                src,
                e: Expr::Lit(1),
                ..
            } = i
                && let Some(var) = f.values.iter().position(|v| v == src)
            {
                at.insert((b, k), var);
            }
        }
    }
    let mut by_var: HashMap<usize, u64> = HashMap::new();
    let start = State::flat(l.module.vars.len(), &l.store(args)).expect("a store");
    let end = run_seen(&c, Dir::Forward, recant_lift::FUEL, u32::MAX, start, |s| {
        if let (
            Site::Instr(b, k),
            Ran::Instr(Oriented::Update {
                op: UpdateOp::Add, ..
            }),
        ) = (s.site, s.ran)
            && let Some(var) = at.get(&(b, k))
        {
            *by_var.entry(*var).or_default() += 1;
        }
    });
    end.ok()?;
    let loops = l.headers.iter().filter(|h| h.iteration.is_none());
    Some(
        loops
            .map(|h| {
                (
                    h.block.clone(),
                    by_var.get(&h.counter).copied().unwrap_or(0),
                )
            })
            .collect(),
    )
}
