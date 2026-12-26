//! Bounded self-recursive functions and call trees (#483).
//!
//! Recognizes pure scalar functions that call themselves with a strictly
//! decreasing bounded integer parameter (either subtracting a positive
//! constant under dominating lower and upper bounds, or logically right
//! shifting under a non-zero guard) and lifts them via stratified depth
//! layering (`d0 .. d{D-1}` plus `main` at depth `D`).
//!
//! Layer `0` replaces every self-call block with an explicit horizon guard
//! (`Term::Stop` -> `SAssert`) so any execution exceeding depth `D` halts
//! cleanly without producing a wrong word. Each layer `d > 0` rewrites its
//! self-calls to call layer `d - 1`, giving `O(D)` procedures and linear
//! code size even for binary or multi-way recursive call trees. Any
//! unbounded, non-decreasing, or mutually-recursive function returns `None`
//! so `crate::scall_module` refuses it by name.

use crate::bound_facts::{Ranges, ValueFacts, dec_step};
use crate::consume::Contract;
use crate::embed::Lifted;
use crate::error::Error;
use crate::llvm::{Bin, Block, Function, Op, Operand, Term};
use crate::position::Positions;
use crate::scall::{Callee, proc_name};
use std::collections::{BTreeSet, HashMap, HashSet};

/// Maximum recursion depth lifted into stratified layers.
pub(crate) const MAX_RECUR_DEPTH: usize = 16;

/// Whether `f` directly calls itself and is eligible for bounded
/// self-recursion lifting (pure scalar, single return, not already in
/// `stack`).
pub(crate) fn is_self_recursive(f: &Function, stack: &[String]) -> bool {
    if f.memory.is_some() || !f.slices.is_empty() || f.rets.len() != 1 {
        return false;
    }
    if stack
        .iter()
        .any(|s| crate::parse::names(s, &f.name) || crate::parse::names(&f.name, s))
    {
        return false;
    }
    f.blocks
        .iter()
        .flat_map(|b| &b.insts)
        .any(|i| matches!(&i.op, Op::Call(sym, _) if crate::parse::names(sym, &f.name)))
}

/// The symbol `f` uses to call itself, if any.
fn self_symbol(f: &Function) -> Option<String> {
    f.blocks
        .iter()
        .flat_map(|b| &b.insts)
        .find_map(|i| match &i.op {
            Op::Call(sym, _) if crate::parse::names(sym, &f.name) => Some(sym.clone()),
            _ => None,
        })
}

/// All self-call sites `(block_idx, args)` of `f`.
fn self_calls<'a>(f: &'a Function, sym: &str) -> Vec<(usize, &'a [Operand])> {
    let mut out = Vec::new();
    for (bi, b) in f.blocks.iter().enumerate() {
        for inst in &b.insts {
            if let Op::Call(s, args) = &inst.op
                && s == sym
            {
                out.push((bi, args.as_slice()));
            }
        }
    }
    out
}

/// Whether `name` is parameter `param` itself, or a non-increasing loop
/// header phi initialized from `param` and stepped down safely on every back
/// edge (e.g. LLVM tail-call elimination of a recursive call).
fn tracks_param(f: &Function, vf: &ValueFacts<'_>, name: &str, param: &str, width: u32) -> bool {
    if name == param {
        return true;
    }
    for (bi, blk) in f.blocks.iter().enumerate() {
        let Some(phi) = blk.phis.iter().find(|p| p.name == name) else {
            continue;
        };
        if phi.width != width {
            return false;
        }
        let mut saw_param = false;
        let mut ok = true;
        for (op, from) in &phi.incoming {
            let Some(fi) = f.blocks.iter().position(|b| b.label == *from) else {
                return false;
            };
            if !vf.dom[fi][bi] {
                if matches!(op, Operand::Local(n) if n == param) {
                    saw_param = true;
                } else {
                    ok = false;
                }
            } else {
                let Operand::Local(next) = op else {
                    return false;
                };
                let Some(ni) = vf.def(next) else {
                    return false;
                };
                let Some(step) = dec_step(&ni.op, name, width) else {
                    return false;
                };
                let bf = vf.at_block(fi);
                if bf.min_u.get(name).copied().unwrap_or(0) < step {
                    ok = false;
                }
            }
        }
        return saw_param && ok;
    }
    false
}

enum Measure {
    Sub { step: u32, lower: u32, upper: u32 },
    Shift { shift: u32, upper: Option<u32> },
}

fn site_measure(
    f: &Function,
    vf: &ValueFacts<'_>,
    bi: usize,
    arg: &Operand,
    param: &str,
    width: u32,
) -> Option<Measure> {
    let Operand::Local(a_name) = arg else {
        return None;
    };
    let inst = vf.def(a_name)?;
    let bf = vf.at_block(bi);
    match &inst.op {
        Op::Bin(Bin::Add, Operand::Local(x), Operand::Const(_))
        | Op::Bin(Bin::Add, Operand::Const(_), Operand::Local(x))
        | Op::Bin(Bin::Sub, Operand::Local(x), Operand::Const(_))
            if tracks_param(f, vf, x, param, width) =>
        {
            let step = dec_step(&inst.op, x, width)?;
            let lower = bf.min_u.get(x).copied()?;
            let upper = bf.max_u.get(x).copied()?;
            (lower >= step).then_some(Measure::Sub { step, lower, upper })
        }
        Op::Bin(Bin::Lshr, Operand::Local(x), Operand::Const(k))
            if *k >= 1 && *k < width && tracks_param(f, vf, x, param, width) =>
        {
            let lower = bf.min_u.get(x).copied()?;
            (lower >= 1).then_some(Measure::Shift {
                shift: *k,
                upper: bf.max_u.get(x).copied(),
            })
        }
        _ => None,
    }
}

/// Prove a sound finite recursion depth `1 <= D <= MAX_RECUR_DEPTH` for `f`.
pub(crate) fn depth_bound(f: &Function, ranges: &Ranges) -> Option<usize> {
    let sym = self_symbol(f)?;
    let calls = self_calls(f, &sym);
    if calls.is_empty() || calls.iter().any(|(_, a)| a.len() != f.params.len()) {
        return None;
    }
    if !layer_zero(f, &sym)
        .blocks
        .iter()
        .any(|b| matches!(b.term, Term::Ret(_)))
    {
        return None;
    }
    let vf = ValueFacts::without_param_min(f, ranges);
    for (p_idx, (p_name, p_width)) in f.params.iter().enumerate() {
        if *p_width > 32 {
            continue;
        }
        let measures: Option<Vec<Measure>> = calls
            .iter()
            .map(|&(bi, args)| site_measure(f, &vf, bi, &args[p_idx], p_name, *p_width))
            .collect();
        let Some(ms) = measures else { continue };
        if ms.iter().all(|m| matches!(m, Measure::Sub { .. })) {
            let mut min_step = u32::MAX;
            let mut min_lower = u32::MAX;
            let mut max_upper = 0u32;
            for m in ms {
                if let Measure::Sub { step, lower, upper } = m {
                    min_step = min_step.min(step);
                    min_lower = min_lower.min(lower);
                    max_upper = max_upper.max(upper);
                }
            }
            if min_step == 0 || min_lower < min_step {
                continue;
            }
            let d = if max_upper < min_lower {
                1usize
            } else {
                ((max_upper - min_lower) / min_step + 1) as usize
            };
            if (1..=MAX_RECUR_DEPTH).contains(&d) {
                return Some(d);
            }
        } else if ms.iter().all(|m| matches!(m, Measure::Shift { .. })) {
            let mut min_shift = u32::MAX;
            let mut max_bits = 0u32;
            for m in ms {
                if let Measure::Shift { shift, upper } = m {
                    min_shift = min_shift.min(shift);
                    let bits = match upper {
                        Some(0) => 1,
                        Some(u) => 32 - u.leading_zeros(),
                        None => *p_width,
                    };
                    max_bits = max_bits.max(bits);
                }
            }
            if min_shift == 0 {
                continue;
            }
            let d = max_bits.div_ceil(min_shift) as usize;
            if (1..=MAX_RECUR_DEPTH).contains(&d) {
                return Some(d);
            }
        }
    }
    None
}

/// Layer 0 function: truncate every block containing a self-call at that call
/// with `Term::Stop`, prune unreachable blocks, and drop dead phi edges.
fn layer_zero(f: &Function, sym: &str) -> Function {
    let mut g = f.clone();
    for b in &mut g.blocks {
        if let Some(pos) = b
            .insts
            .iter()
            .position(|i| matches!(&i.op, Op::Call(s, _) if s == sym))
        {
            b.term_line = b.insts[pos].line;
            b.insts.truncate(pos);
            b.term = Term::Stop;
        }
    }
    prune_cfg(&mut g);
    g
}

fn prune_cfg(f: &mut Function) {
    let idx: HashMap<String, usize> = f
        .blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.label.clone(), i))
        .collect();
    let mut reach = vec![false; f.blocks.len()];
    if !f.blocks.is_empty() {
        let mut stack = vec![0usize];
        reach[0] = true;
        while let Some(u) = stack.pop() {
            for s in f.blocks[u].succs() {
                if let Some(&v) = idx.get(s)
                    && !reach[v]
                {
                    reach[v] = true;
                    stack.push(v);
                }
            }
        }
    }
    let mut edges: HashSet<(String, String)> = HashSet::new();
    for (i, b) in f.blocks.iter().enumerate() {
        if reach[i] {
            for s in b.succs() {
                edges.insert((b.label.clone(), s.to_string()));
            }
        }
    }
    let mut kept: Vec<Block> = f
        .blocks
        .iter()
        .enumerate()
        .filter(|(i, _)| reach[*i])
        .map(|(_, b)| b.clone())
        .collect();
    for b in &mut kept {
        for p in &mut b.phis {
            p.incoming
                .retain(|(_, from)| edges.contains(&(from.clone(), b.label.clone())));
        }
    }
    f.blocks = kept;
}

/// Clone `f` rewriting every self-call `@sym` to call `@target_sym`.
fn rewrite_calls(f: &Function, sym: &str, target_sym: &str) -> Function {
    let mut g = f.clone();
    for b in &mut g.blocks {
        for inst in &mut b.insts {
            if let Op::Call(s, _) = &mut inst.op
                && s == sym
            {
                *s = target_sym.to_string();
            }
        }
    }
    g
}

/// Lift bounded self-recursive function `f` into `depth` stratified helper
/// layers plus `main`.
pub(crate) fn lift(
    f: &Function,
    depth: usize,
    ranges: &Ranges,
    pos: &Positions,
    non_self: &[Callee],
    guarded: bool,
) -> Result<Lifted, Error> {
    let sym = self_symbol(f).ok_or_else(|| Error::Internal("missing self-call".into()))?;
    let mut layers: Vec<Callee> = non_self.to_vec();
    let keep = BTreeSet::new();

    let f0 = layer_zero(f, &sym);
    let sym0 = format!("{sym}__rec_d0");
    let l0 =
        crate::embed::attempt_layer(&f0, &keep, (pos, &layers), Contract::Copy, guarded, ranges)?;
    layers.push(Callee {
        proc: proc_name(&sym0),
        symbol: sym0,
        lifted: l0,
    });

    for d in 1..depth {
        let prev = format!("{sym}__rec_d{}", d - 1);
        let cur = format!("{sym}__rec_d{d}");
        let fd = rewrite_calls(f, &sym, &prev);
        let ld = crate::embed::attempt_layer(
            &fd,
            &keep,
            (pos, &layers),
            Contract::Copy,
            guarded,
            ranges,
        )?;
        layers.push(Callee {
            proc: proc_name(&cur),
            symbol: cur,
            lifted: ld,
        });
    }

    let last = format!("{sym}__rec_d{}", depth - 1);
    let top = rewrite_calls(f, &sym, &last);
    crate::embed::attempt_layer(&top, &keep, (pos, &layers), Contract::Copy, guarded, ranges)
}
