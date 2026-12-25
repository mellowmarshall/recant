//! Structured R-MIR control-flow expansion for [`crate::bits`]:
//! - Single-block and sequential multi-block procedures (`Link::Jump`).
//! - Statically total `Region::If` diamonds (`if c then t else f fi d`,
//!   including desugared `assert`, `local`/`delocal`, and `for` zero checks).
//! - Statically constant-folded bounded `Region::Loop` regions (up to
//!   [`MAX_LOOP_TRIPS`] trips per loop and [`MAX_BLOCK_STEPS`] block steps per
//!   expansion).
//!
//! Works symmetrically on both forward procedures and [`recant_mir::invert::proc`]
//! reverse halves, including arbitrary nesting and acyclic `call`/`uncall`.

use std::collections::HashMap;

use recant_mir::ir::{Expr, Fork, Label, Link, Proc, Region, Values};

use crate::bits::{ExpandCtx, Word};
use crate::gates::Bit;

/// Maximum body iterations allowed when unrolling a statically bounded loop.
pub const MAX_LOOP_TRIPS: usize = 64;

/// Maximum basic-block executions across one expansion (guards against zero-gate
/// deeply nested loops).
pub const MAX_BLOCK_STEPS: usize = 16_384;

struct ProcCfg<'a> {
    proc: &'a Proc,
    heads: HashMap<Label, usize>,
    begin: usize,
}

impl<'a> ProcCfg<'a> {
    fn build(proc: &'a Proc) -> Result<Self, String> {
        if proc.blocks.is_empty() {
            return Err(format!("{}: procedure has no blocks", proc.name));
        }
        let mut heads = HashMap::new();
        let mut begin = None;
        for (idx, b) in proc.blocks.iter().enumerate() {
            match &b.head {
                Link::Ends(_) => {
                    if begin.replace(idx).is_some() {
                        return Err(format!("{}: multiple begin blocks", proc.name));
                    }
                }
                Link::Jump(l, _) => {
                    if heads.insert(*l, idx).is_some() {
                        return Err(format!("{}: duplicate label L{}", proc.name, l.0));
                    }
                }
                Link::Fork(f) => {
                    for l in f.labels {
                        if heads.insert(l, idx).is_some() {
                            return Err(format!("{}: duplicate label L{}", proc.name, l.0));
                        }
                    }
                }
            }
        }
        let begin = begin.ok_or_else(|| format!("{}: missing begin block", proc.name))?;
        Ok(Self { proc, heads, begin })
    }

    fn target(&self, label: Label) -> Result<usize, String> {
        self.heads
            .get(&label)
            .copied()
            .ok_or_else(|| format!("{}: unknown label L{}", self.proc.name, label.0))
    }
}

enum Exit {
    End,
    IfJoin { block: usize, via: Label },
    LoopCheck { out: Label, ret: Label, cond: Bit },
    LoopBack { block: usize, via: Label },
}

enum Step {
    Next {
        block: usize,
        via: Label,
        words: Vec<Word>,
    },
    Done(Exit, Vec<Word>),
}

fn bind_words(
    vals: &Values,
    words: Vec<Word>,
    proc_name: &str,
) -> Result<HashMap<recant_mir::ir::Value, Word>, String> {
    if vals.len() != words.len() {
        return Err(format!(
            "{proc_name}: {} words for {} values",
            words.len(),
            vals.len()
        ));
    }
    Ok(vals.iter().zip(words).collect())
}

fn take_words(
    map: &mut HashMap<recant_mir::ir::Value, Word>,
    vals: &Values,
) -> Result<Vec<Word>, String> {
    vals.iter()
        .map(|v| {
            map.remove(&v)
                .ok_or_else(|| format!("{v:?} not live at the end"))
        })
        .collect()
}

fn eval_cond_on(
    ctx: &mut ExpandCtx<'_>,
    vals: &Values,
    words: &[Word],
    expr: &Expr,
    what: &str,
    proc_name: &str,
) -> Result<Bit, String> {
    if vals.len() != words.len() {
        return Err(format!(
            "{proc_name}: {} words for {} values",
            words.len(),
            vals.len()
        ));
    }
    ctx.eval_cond_slice(vals, words, expr, what)
}

fn run_arm(
    ctx: &mut ExpandCtx<'_>,
    cfg: &ProcCfg<'_>,
    entry_label: Label,
    in_words: Vec<Word>,
) -> Result<(usize, Label, Vec<Word>), String> {
    let blk = cfg.target(entry_label)?;
    let (exit, words) = run_from(ctx, cfg, blk, Some(entry_label), in_words)?;
    match exit {
        Exit::IfJoin { block, via } => Ok((block, via, words)),
        _ => Err(format!(
            "{}: if arm did not reach an if join",
            cfg.proc.name
        )),
    }
}

fn if_join_fork<'a>(cfg: &'a ProcCfg<'a>, blk: usize) -> Result<&'a Fork, String> {
    match &cfg.proc.blocks[blk].head {
        Link::Fork(f) if f.region == Region::If => Ok(f),
        _ => Err(format!("{}: block {blk} is not an if join", cfg.proc.name)),
    }
}

fn run_if<'a>(
    ctx: &mut ExpandCtx<'_>,
    cfg: &'a ProcCfg<'a>,
    fork: &Fork,
    cond_c: Bit,
    fork_words: Vec<Word>,
) -> Result<(usize, &'a Values, Vec<Word>), String> {
    if let Bit::Const(taken) = cond_c {
        let arm_label = if taken {
            fork.labels[0]
        } else {
            fork.labels[1]
        };
        let (join_blk, via, arm_words) = run_arm(ctx, cfg, arm_label, fork_words)?;
        let join = if_join_fork(cfg, join_blk)?;
        let want_via = if taken {
            join.labels[0]
        } else {
            join.labels[1]
        };
        if via != want_via {
            return Err(format!(
                "{}: if arm landed on wrong join label",
                cfg.proc.name
            ));
        }
        let cond_d = eval_cond_on(
            ctx,
            &join.values,
            &arm_words,
            &join.cond,
            "branch exit assertion",
            &cfg.proc.name,
        )?;
        if cond_d != Bit::Const(taken) {
            return Err(format!(
                "{}: exit assertion is not statically proven (pass --zero for ancilla slots)",
                cfg.proc.name
            ));
        }
        return Ok((join_blk, &join.values, arm_words));
    }

    let (join_t, via_t, words_t) = run_arm(ctx, cfg, fork.labels[0], fork_words.clone())?;
    let (join_f, via_f, words_f) = run_arm(ctx, cfg, fork.labels[1], fork_words)?;
    if join_t != join_f {
        return Err(format!(
            "{}: if arms reached different join blocks",
            cfg.proc.name
        ));
    }
    let join = if_join_fork(cfg, join_t)?;
    if via_t != join.labels[0] || via_f != join.labels[1] {
        return Err(format!(
            "{}: if arms landed on mismatched join labels",
            cfg.proc.name
        ));
    }
    let d_t = eval_cond_on(
        ctx,
        &join.values,
        &words_t,
        &join.cond,
        "branch exit assertion",
        &cfg.proc.name,
    )?;
    let d_f = eval_cond_on(
        ctx,
        &join.values,
        &words_f,
        &join.cond,
        "branch exit assertion",
        &cfg.proc.name,
    )?;
    let total =
        (d_t == Bit::Const(true) || d_t == cond_c) && (d_f == Bit::Const(false) || d_f == cond_c);
    if !total {
        return Err(format!(
            "{}: if exit assertion is not statically proven equivalent to entry condition",
            cfg.proc.name
        ));
    }
    let mut merged = Vec::with_capacity(words_t.len());
    for (wt, wf) in words_t.iter().zip(&words_f) {
        let mut word = Vec::with_capacity(wt.len());
        for (&bt, &bf) in wt.iter().zip(wf) {
            word.push(ctx.g.mux(cond_c, bt, bf));
        }
        merged.push(word);
    }
    ctx.check_nodes()?;
    Ok((join_t, &join.values, merged))
}

fn run_loop(
    ctx: &mut ExpandCtx<'_>,
    cfg: &ProcCfg<'_>,
    loop_top: usize,
    top_fork: &Fork,
    in_words: Vec<Word>,
) -> Result<(Label, Vec<Word>), String> {
    let a_entry = eval_cond_on(
        ctx,
        &top_fork.values,
        &in_words,
        &top_fork.cond,
        "loop entry assertion",
        &cfg.proc.name,
    )?;
    if a_entry != Bit::Const(true) {
        return Err(format!(
            "{}: loop entry assertion is not statically proven true (pass --zero for loop slots)",
            cfg.proc.name
        ));
    }
    let mut iter_words = in_words;
    let mut trips = 1usize;
    loop {
        let (exit, exit_words) =
            match run_block_body(ctx, cfg, loop_top, &top_fork.values, iter_words)? {
                Step::Done(e, w) => (e, w),
                Step::Next { block, via, words } => run_from(ctx, cfg, block, Some(via), words)?,
            };
        let Exit::LoopCheck { out, ret, cond } = exit else {
            return Err(format!("{}: malformed loop body exit", cfg.proc.name));
        };
        match cond {
            Bit::Const(true) => return Ok((out, exit_words)),
            Bit::Const(false) => {
                if trips >= MAX_LOOP_TRIPS {
                    return Err(format!(
                        "{}: loop exceeded static unroll limit ({MAX_LOOP_TRIPS} trips)",
                        cfg.proc.name
                    ));
                }
                trips += 1;
                let ret_blk = cfg.target(ret)?;
                let (back_exit, back_words) = run_from(ctx, cfg, ret_blk, Some(ret), exit_words)?;
                match back_exit {
                    Exit::LoopBack { block, via }
                        if block == loop_top && via == top_fork.labels[1] => {}
                    _ => return Err(format!("{}: malformed loop return edge", cfg.proc.name)),
                }
                let a_back = eval_cond_on(
                    ctx,
                    &top_fork.values,
                    &back_words,
                    &top_fork.cond,
                    "loop entry assertion",
                    &cfg.proc.name,
                )?;
                if a_back != Bit::Const(false) {
                    return Err(format!(
                        "{}: loop re-entry assertion is not statically proven false",
                        cfg.proc.name
                    ));
                }
                iter_words = back_words;
            }
            Bit::Node { .. } => {
                return Err(format!(
                    "{}: loop exit condition is data-dependent; only statically bounded loops are expanded",
                    cfg.proc.name
                ));
            }
        }
    }
}

fn run_block_body<'a>(
    ctx: &mut ExpandCtx<'_>,
    cfg: &'a ProcCfg<'a>,
    mut blk: usize,
    mut head_vals: &'a Values,
    mut in_words: Vec<Word>,
) -> Result<Step, String> {
    loop {
        ctx.block_steps += 1;
        if ctx.block_steps > MAX_BLOCK_STEPS {
            return Err(format!(
                "{}: expansion exceeded {MAX_BLOCK_STEPS} block steps",
                cfg.proc.name
            ));
        }
        let b = &cfg.proc.blocks[blk];
        let mut map = bind_words(head_vals, in_words, &cfg.proc.name)?;
        for instr in &b.body {
            ctx.step_instr(&mut map, instr)?;
        }
        match &b.tail {
            Link::Ends(vs) => return Ok(Step::Done(Exit::End, take_words(&mut map, vs)?)),
            Link::Jump(l, vs) => {
                return Ok(Step::Next {
                    block: cfg.target(*l)?,
                    via: *l,
                    words: take_words(&mut map, vs)?,
                });
            }
            Link::Fork(f) if f.region == Region::Loop => {
                let cond = ctx.eval_cond(&map, &f.cond, "loop exit condition")?;
                let words = take_words(&mut map, &f.values)?;
                return Ok(Step::Done(
                    Exit::LoopCheck {
                        out: f.labels[0],
                        ret: f.labels[1],
                        cond,
                    },
                    words,
                ));
            }
            Link::Fork(f) if f.region == Region::If => {
                let cond_c = ctx.eval_cond(&map, &f.cond, "branch condition")?;
                let fork_words = take_words(&mut map, &f.values)?;
                let (join_blk, join_vals, merged) = run_if(ctx, cfg, f, cond_c, fork_words)?;
                blk = join_blk;
                head_vals = join_vals;
                in_words = merged;
            }
            Link::Fork(_) => unreachable!(),
        }
    }
}

fn run_from(
    ctx: &mut ExpandCtx<'_>,
    cfg: &ProcCfg<'_>,
    mut blk: usize,
    mut via: Option<Label>,
    mut cur_words: Vec<Word>,
) -> Result<(Exit, Vec<Word>), String> {
    loop {
        let b = &cfg.proc.blocks[blk];
        let head_vals = match (&b.head, via) {
            (Link::Ends(vs), None) => vs,
            (Link::Jump(l, vs), Some(v)) if *l == v => vs,
            (Link::Fork(f), Some(v)) if f.region == Region::If => {
                return Ok((Exit::IfJoin { block: blk, via: v }, cur_words));
            }
            (Link::Fork(f), Some(v)) if f.region == Region::Loop && v == f.labels[1] => {
                return Ok((Exit::LoopBack { block: blk, via: v }, cur_words));
            }
            (Link::Fork(f), Some(v)) if f.region == Region::Loop && v == f.labels[0] => {
                let (next_label, out_words) = run_loop(ctx, cfg, blk, f, cur_words)?;
                blk = cfg.target(next_label)?;
                via = Some(next_label);
                cur_words = out_words;
                continue;
            }
            _ => {
                return Err(format!(
                    "{}: block {blk} head does not match incoming link",
                    cfg.proc.name
                ));
            }
        };
        match run_block_body(ctx, cfg, blk, head_vals, cur_words)? {
            Step::Next {
                block,
                via: v,
                words,
            } => {
                blk = block;
                via = Some(v);
                cur_words = words;
            }
            Step::Done(exit, words) => return Ok((exit, words)),
        }
    }
}

/// Expand structured procedure `p` from `start` words to its exit words.
pub(crate) fn expand_proc(
    ctx: &mut ExpandCtx<'_>,
    p: &Proc,
    start: Vec<Word>,
) -> Result<Vec<Word>, String> {
    let cfg = ProcCfg::build(p)?;
    let (exit, out) = run_from(ctx, &cfg, cfg.begin, None, start)?;
    match exit {
        Exit::End => Ok(out),
        _ => Err(format!("{}: procedure did not reach end", p.name)),
    }
}
