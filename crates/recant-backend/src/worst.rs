//! The PISA-T worst case of a compiled program (#394, slice 2 of #24):
//! for each target (`main`, a procedure, an inverted procedure), the most
//! instructions of each kind that any run of its code retires, forward or
//! backward, from any machine state its code starts in, its callees'
//! included. The kinds are the caller's: `weigh` gives each instruction's
//! counts (for example the Recant-Core model's EX classes, a memory
//! access, and one retired instruction).
//!
//! The rules are the R-MIR worst case's (`recant_mir::cost`, module doc),
//! over the target's R-MIR code ([`Target::code`]) with each block's pass
//! weighed by its PISA-T code ([`crate::BlockCode`]): every instruction of
//! the block's code, each at most once a pass but a call site's `SWAPBR`
//! (twice: the call jumps out from it and the callee's return lands on
//! it), and for each call its callee target's worst case. So it is the longest path in both
//! directions, a conditional on a literal goes one way, each loop runs at
//! most its proven bound (the same loop rules, on the same blocks), and a
//! loop with no proven bound or a cycle of calls is [`Unbounded`]. A
//! pass of a block retires a subset of its code (a branch skips the
//! landing it does not take), so the count is an upper bound, and equal
//! to a run's where every block's code runs whole: a program with one
//! block per target.

use crate::{Compiled, Target};
use recant_emu::encoding::decode;
use recant_emu::isa::Instr;
use recant_mir::cost::{Unbounded, worst_over, writes};
use recant_mir::interp::Site;
use recant_mir::ir::{Instr as RInstr, Module};
use std::collections::HashMap;

/// A target's worst case, or why it has none.
pub type Worst<const N: usize> = Result<[u64; N], Unbounded>;

/// The worst case of every target of `c`, compiled from `m`, in compile
/// order, with `weigh` each instruction's counts.
pub fn targets<const N: usize>(
    c: &Compiled,
    m: &Module,
    weigh: &dyn Fn(Instr) -> [u64; N],
) -> Vec<(Target, Worst<N>)> {
    let mut code: HashMap<(Target, usize), [u64; N]> = HashMap::new();
    let mut order: Vec<Target> = Vec::new();
    for b in &c.blocks {
        if !order.contains(&b.target) {
            order.push(b.target);
        }
        let words = &c.program.machine.prog[b.start as usize..(b.start + b.len) as usize];
        let sum = words.iter().fold([0u64; N], |a, w| {
            let x = weigh(decode(*w));
            std::array::from_fn(|k| a[k].saturating_add(x[k]))
        });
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
            *w = std::array::from_fn(|k| w[k].saturating_add(x[k]));
        }
    }
    let writes = writes(m);
    let mut memo: HashMap<Target, Worst<N>> = HashMap::new();
    for &t in &order {
        solve(m, t, &code, &writes, &mut memo);
    }
    order.into_iter().map(|t| (t, memo[&t].clone())).collect()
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
        let cs = calls(m, p);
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
    let mut own: Vec<[u64; N]> = (0..proc.blocks.len())
        .map(|b| code.get(&(p, b)).copied().unwrap_or([0; N]))
        .collect();
    for (site, q, callee) in calls(m, p) {
        let Site::Instr(b, _) = site else { continue };
        let w = match memo.get(&q) {
            Some(Ok(w)) => *w,
            Some(Err(_)) => return Err(Unbounded::Callee { site, callee }),
            None => [0; N],
        };
        own[b] = std::array::from_fn(|k| own[b][k].saturating_add(w[k]));
    }
    worst_over(&proc, writes, &own)
}
