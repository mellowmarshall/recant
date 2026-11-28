//! The PISA-T worst case of a compiled program (#394, slice 2 of #24):
//! for each target (`main`, a procedure, an inverted procedure), the most
//! instructions of each kind that any run of its code retires, and the
//! word it stops on decodes, forward or backward, from any machine state
//! its code starts in, its callees' included. The kinds are the caller's:
//! `weigh` gives each instruction's counts when it retires (for example
//! the Recant-Core model's EX classes, a memory access, one retired
//! instruction, and its operand reads), and `stopped` its counts when a
//! run stops on it: decoded, not retired (the core's ID operand reads),
//! at most `weigh`'s.
//!
//! The rules are the R-MIR worst case's (`recant_mir::cost`, module doc),
//! over the target's R-MIR code ([`Target::code`]) with each block's pass
//! weighed by its PISA-T code ([`crate::BlockCode`]): every instruction of
//! the block's code, each at most once a pass but a call site's `SWAPBR`
//! (twice: the call jumps out from it and the callee's return lands on
//! it), and for each call its callee target's worst case. So it is the longest path in both
//! directions, a conditional on a literal goes one way, each loop runs at
//! most its proven bound (the same loop rules, on the same blocks), and a
//! loop with no proven bound or a cycle of calls is [`Unbounded`] (but a
//! target's calls of itself, which the recursion rule bounds: #417, its
//! chain of `A` activations, each its code once, `A − 1` of them through
//! a self call: `recant_mir::cost::worst_dir`, #424). [`main_in`] gives `main`'s
//! worst case in one direction alone. A
//! pass of a block retires a subset of its code (a branch skips the
//! landing it does not take), so the count is an upper bound, and equal
//! to a run's where every block's code runs whole: a program with one
//! block per target.
//!
//! **The stop** (#940). A run that stops retires a prefix of a path
//! (`recant_mir::cost`: an assertion has no events) and decodes one word
//! more, the one it stops on. On the path that word's pass counts it
//! already (its `weigh`, at least its `stopped`). Off the path it is the
//! landing of a jump the rules cut, whose entry assertion is false (a
//! loop's return past its bound, a literal entry's other way): a branch
//! word, since each branch is a come-from the other way. So each
//! target's worst case adds, once, the most `stopped` of each kind of a
//! branch word of its code and its callees' code ([`stop`]); a callee's
//! worst case in its caller's pass does not (a run stops once). The
//! forward `HALT`, which stops a finished run, stays in its block's code.
//! `step_even.rc` backward passes its loop twice, its bound, and stops on
//! the third pass's landing `BNZ`: one operand read past its passes.

use crate::{Compiled, Target};
use recant_emu::encoding::decode;
use recant_emu::isa::Instr;
use recant_mir::cost::{Unbounded, worst_dir, worst_self, writes};
use recant_mir::interp::Site;
use recant_mir::ir::{Dir, Instr as RInstr, Module};
use std::collections::HashMap;

/// A target's worst case, or why it has none.
pub type Worst<const N: usize> = Result<[u64; N], Unbounded>;

/// The worst case of every target of `c`, compiled from `m`, in compile
/// order, with `weigh` each retired instruction's counts and `stopped`
/// the counts of the word a run stops on (module doc).
pub fn targets<const N: usize>(
    c: &Compiled,
    m: &Module,
    weigh: &dyn Fn(Instr) -> [u64; N],
    stopped: &dyn Fn(Instr) -> [u64; N],
) -> Vec<(Target, Worst<N>)> {
    let (order, _, memo) = solved(c, m, weigh);
    order
        .into_iter()
        .map(|t| (t, memo[&t].clone().and_then(|w| stops(w, c, m, t, stopped))))
        .collect()
}

/// The worst case of `main`'s runs in direction `dir` alone (its callees'
/// either way): at most its worst case in [`targets`].
pub fn main_in<const N: usize>(
    c: &Compiled,
    m: &Module,
    weigh: &dyn Fn(Instr) -> [u64; N],
    stopped: &dyn Fn(Instr) -> [u64; N],
    dir: Dir,
) -> Worst<N> {
    let (_, code, memo) = solved(c, m, weigh);
    let own = own(m, Target::Main, &code, &memo)?;
    let w = worst_dir(&m.main, None, &writes(m), &own, dir)?;
    stops(w, c, m, Target::Main, stopped)
}

/// Target `t`'s worst case `w` with its stop ([`stop`]) added:
/// [`Unbounded::Overflow`] where a count reaches 2^64 − 1, a sum that
/// saturated, as `worst_dir` reads one (at block 0's head: no loop to
/// name).
fn stops<const N: usize>(
    w: [u64; N],
    c: &Compiled,
    m: &Module,
    t: Target,
    stopped: &dyn Fn(Instr) -> [u64; N],
) -> Worst<N> {
    let w = add(w, stop(c, m, t, stopped));
    match w.contains(&u64::MAX) {
        true => Err(Unbounded::Overflow {
            site: Site::Head(0),
        }),
        false => Ok(w),
    }
}

/// The most a run of target `t` counts for the word it stops on past its
/// path (module doc, The stop): of each kind, the largest `stopped` of a
/// branch word of `t`'s code or of a target it calls, directly or not.
fn stop<const N: usize>(
    c: &Compiled,
    m: &Module,
    t: Target,
    stopped: &dyn Fn(Instr) -> [u64; N],
) -> [u64; N] {
    let mut reach = vec![t];
    let mut at = 0;
    while let Some(&p) = reach.get(at) {
        for (_, q, _) in calls(m, p) {
            if !reach.contains(&q) {
                reach.push(q);
            }
        }
        at += 1;
    }
    let prog = &c.program.machine.prog;
    c.blocks
        .iter()
        .filter(|b| reach.contains(&b.target))
        .flat_map(|b| &prog[b.start as usize..(b.start + b.len) as usize])
        .map(|w| decode(*w))
        .filter(|i| {
            matches!(
                i,
                Instr::Bnz { .. }
                    | Instr::Cbnz { .. }
                    | Instr::Bgtz { .. }
                    | Instr::Cbgtz { .. }
                    | Instr::Bra { .. }
                    | Instr::Cbra { .. }
            )
        })
        .fold([0; N], |a, i| {
            let x = stopped(i);
            std::array::from_fn(|k| a[k].max(x[k]))
        })
}

/// `a + b`, each kind saturating.
fn add<const N: usize>(a: [u64; N], b: [u64; N]) -> [u64; N] {
    std::array::from_fn(|k| a[k].saturating_add(b[k]))
}

/// Each target's code weighed by block, and every target solved.
type Solved<const N: usize> = (
    Vec<Target>,
    HashMap<(Target, usize), [u64; N]>,
    HashMap<Target, Worst<N>>,
);

/// The targets in compile order, each block's weighed code, and each
/// target's worst case.
fn solved<const N: usize>(
    c: &Compiled,
    m: &Module,
    weigh: &dyn Fn(Instr) -> [u64; N],
) -> Solved<N> {
    let mut code: HashMap<(Target, usize), [u64; N]> = HashMap::new();
    let mut order: Vec<Target> = Vec::new();
    for b in &c.blocks {
        if !order.contains(&b.target) {
            order.push(b.target);
        }
        let words = &c.program.machine.prog[b.start as usize..(b.start + b.len) as usize];
        let sum = words
            .iter()
            .fold([0u64; N], |a, w| add(a, weigh(decode(*w))));
        code.insert((b.target, b.block), sum);
    }
    // a call site's `SWAPBR` runs twice: out to the callee, and again when
    // the callee's return lands on it
    for &t in &order {
        for at in (0..).map_while(|n| c.program.labels.get(&t.site(n)).copied()) {
            let Some(b) = c
                .blocks
                .iter()
                .find(|b| b.start <= at && at < b.start + b.len)
            else {
                continue;
            };
            let x = weigh(decode(c.program.machine.prog[at as usize]));
            let w = code.entry((b.target, b.block)).or_insert([0; N]);
            *w = add(*w, x);
        }
    }
    let writes = writes(m);
    let mut memo: HashMap<Target, Worst<N>> = HashMap::new();
    for &t in &order {
        solve(m, t, &code, &writes, &mut memo);
    }
    (order, code, memo)
}

/// The calls of target `t`'s code, with their sites and callee targets.
fn calls(m: &Module, t: Target) -> Vec<(Site, Target, usize)> {
    let Some(code) = t.code(m) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (b, blk) in code.blocks.iter().enumerate() {
        for (k, i) in blk.body.iter().enumerate() {
            if let RInstr::Call { dir, proc, .. } = i {
                out.push((Site::Instr(b, k), Target::Proc(*proc, *dir), *proc));
            }
        }
    }
    out
}

/// Solve target `t` and the targets it calls, with an explicit stack.
fn solve<const N: usize>(
    m: &Module,
    t: Target,
    code: &HashMap<(Target, usize), [u64; N]>,
    writes: &[Vec<bool>],
    memo: &mut HashMap<Target, Worst<N>>,
) {
    let mut stack = vec![t];
    let mut open: Vec<Target> = Vec::new();
    while let Some(&p) = stack.last() {
        if memo.contains_key(&p) {
            stack.pop();
            continue;
        }
        if !open.contains(&p) {
            open.push(p);
        }
        // a self call (the same target) is the recursion rule's
        let cs: Vec<_> = calls(m, p).into_iter().filter(|c| c.1 != p).collect();
        let cycle = cs
            .iter()
            .find(|(_, q, _)| open.contains(q) && !memo.contains_key(q));
        let pending = cs
            .iter()
            .find(|(_, q, _)| !memo.contains_key(q) && !open.contains(q));
        let w = match (cycle, pending) {
            (Some((site, _, callee)), _) => Err(Unbounded::Recursion {
                site: *site,
                callee: *callee,
            }),
            (None, Some((_, q, _))) => {
                stack.push(*q);
                continue;
            }
            (None, None) => worst_of(m, p, code, writes, memo),
        };
        memo.insert(p, w);
        open.retain(|q| *q != p);
        stack.pop();
    }
}

/// The worst case of target `p`, its callees solved.
fn worst_of<const N: usize>(
    m: &Module,
    p: Target,
    code: &HashMap<(Target, usize), [u64; N]>,
    writes: &[Vec<bool>],
    memo: &HashMap<Target, Worst<N>>,
) -> Worst<N> {
    let Some(proc) = p.code(m) else {
        return Ok([0; N]);
    };
    let me = match p {
        Target::Main => None,
        Target::Proc(i, d) => Some((i, d)),
    };
    worst_self(&proc, me, writes, &own(m, p, code, memo)?)
}

/// Each block's pass of target `p`: its code, and each call's callee
/// target's worst case (a self call's left out: the recursion rule counts
/// each activation once).
fn own<const N: usize>(
    m: &Module,
    p: Target,
    code: &HashMap<(Target, usize), [u64; N]>,
    memo: &HashMap<Target, Worst<N>>,
) -> Result<Vec<[u64; N]>, Unbounded> {
    let blocks = p.code(m).map_or(0, |c| c.blocks.len());
    let mut own: Vec<[u64; N]> = (0..blocks)
        .map(|b| code.get(&(p, b)).copied().unwrap_or([0; N]))
        .collect();
    for (site, q, callee) in calls(m, p) {
        let Site::Instr(b, _) = site else { continue };
        let w = match memo.get(&q) {
            Some(Ok(w)) if q != p => *w,
            Some(Err(_)) if q != p => return Err(Unbounded::Callee { site, callee }),
            _ => [0; N],
        };
        own[b] = add(own[b], w);
    }
    Ok(own)
}
