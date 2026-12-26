#![doc = "Structured R-MIR CFG traversal for optical reversible synthesis (`if`, bounded loops, jumps)."]

use std::collections::HashMap;

use recant_mir::ir::{Fork, Label, Link, Proc, Region, Values};

use crate::control::{MAX_BLOCK_STEPS, MAX_LOOP_TRIPS};
use crate::gates::{Bit, Gate};
use crate::optical_builder::gate_mentions_wire;
use crate::optical_expr::WireEnv;
use crate::optical_synth::{SynthCtx, assert_known_from_cond, bind_wires, step_instr, take_wires};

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
        words: Vec<Vec<usize>>,
    },
    Done(Exit, Vec<Vec<usize>>),
}

fn if_join_fork<'a>(cfg: &'a ProcCfg<'a>, blk: usize) -> Result<&'a Fork, String> {
    match &cfg.proc.blocks[blk].head {
        Link::Fork(f) if f.region == Region::If => Ok(f),
        _ => Err(format!("{}: block {blk} is not an if join", cfg.proc.name)),
    }
}

fn run_arm(
    ctx: &mut SynthCtx<'_>,
    cfg: &ProcCfg<'_>,
    entry_label: Label,
    in_words: Vec<Vec<usize>>,
) -> Result<(usize, Label, Vec<Vec<usize>>), String> {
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

fn run_if<'a>(
    ctx: &mut SynthCtx<'_>,
    cfg: &'a ProcCfg<'a>,
    fork: &Fork,
    fork_words: Vec<Vec<usize>>,
) -> Result<(usize, &'a Values, Vec<Vec<usize>>), String> {
    let env = WireEnv::Slice(&fork.values, &fork_words);
    let (graph_c, in_wires_c, cond_c) =
        ctx.builder
            .eval_cond_graph(env, &fork.cond, "branch condition")?;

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
        let (_, _, cond_d) = ctx.builder.eval_cond_graph(
            WireEnv::Slice(&join.values, &arm_words),
            &join.cond,
            "branch exit assertion",
        )?;
        if cond_d != Bit::Const(taken) {
            if !ctx.validated_total {
                return Err(format!(
                    "{}: exit assertion is not statically proven (pass --zero for ancilla slots)",
                    cfg.proc.name
                ));
            }
            assert_known_from_cond(ctx.builder, &join.values, &arm_words, &join.cond, taken);
        }
        return Ok((join_blk, &join.values, arm_words));
    }

    if !ctx.validated_total {
        return Err(format!(
            "{}: data-dependent branch cannot be verified total in a module containing burn",
            cfg.proc.name
        ));
    }

    let mut fork_t = ctx.builder.fork_empty();
    let (join_t, via_t, words_t) = {
        let mut sub_ctx = SynthCtx {
            builder: &mut fork_t,
            procs: ctx.procs,
            stack: ctx.stack.clone(),
            block_steps: ctx.block_steps,
            validated_total: ctx.validated_total,
        };
        let r = run_arm(&mut sub_ctx, cfg, fork.labels[0], fork_words.clone())?;
        ctx.block_steps = sub_ctx.block_steps;
        r
    };
    ctx.builder.sync_scratch_from(&fork_t);

    let mut fork_f = ctx.builder.fork_empty();
    let (join_f, via_f, words_f) = {
        let mut sub_ctx = SynthCtx {
            builder: &mut fork_f,
            procs: ctx.procs,
            stack: ctx.stack.clone(),
            block_steps: ctx.block_steps,
            validated_total: ctx.validated_total,
        };
        let r = run_arm(&mut sub_ctx, cfg, fork.labels[1], fork_words.clone())?;
        ctx.block_steps = sub_ctx.block_steps;
        r
    };
    ctx.builder.sync_scratch_from(&fork_f);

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
    if words_t != words_f {
        return Err(format!(
            "{}: if arms produced mismatched physical wire layouts",
            cfg.proc.name
        ));
    }

    let direct_wire = match cond_c {
        Bit::Node { id, inv } if matches!(graph_c.nodes[id].gate, Gate::Input { .. }) => {
            in_wires_c.get(&id).copied().and_then(|w| {
                let untouched = !fork_t.gates.iter().any(|&g| gate_mentions_wire(g, w))
                    && !fork_f.gates.iter().any(|&g| gate_mentions_wire(g, w));
                untouched.then_some((w, inv))
            })
        }
        _ => None,
    };

    if let Some((ctrl_w, inv)) = direct_wire {
        if inv {
            ctx.builder.emit_not(ctrl_w)?;
        }
        ctx.builder.emit_controlled_seq(ctrl_w, &fork_t.gates)?;
        if !fork_f.gates.is_empty() {
            ctx.builder.emit_not(ctrl_w)?;
            ctx.builder.emit_controlled_seq(ctrl_w, &fork_f.gates)?;
            ctx.builder.emit_not(ctrl_w)?;
        }
        if inv {
            ctx.builder.emit_not(ctrl_w)?;
        }
    } else {
        let cond_w = ctx
            .builder
            .alloc_scratch_disjoint(&fork_t.gates, &fork_f.gates);
        let (node_wire_c, scratch_c, fwd_c) =
            ctx.builder
                .compute_graph_nodes(&graph_c, &in_wires_c, &[cond_c])?;
        ctx.builder.xor_bit_into(cond_c, &node_wire_c, cond_w)?;
        ctx.builder.uncompute_graph_nodes(scratch_c, &fwd_c)?;

        ctx.builder.emit_controlled_seq(cond_w, &fork_t.gates)?;
        if !fork_f.gates.is_empty() {
            ctx.builder.emit_not(cond_w)?;
            ctx.builder.emit_controlled_seq(cond_w, &fork_f.gates)?;
            ctx.builder.emit_not(cond_w)?;
        }

        let (graph_d, in_wires_d, cond_d) = ctx.builder.eval_cond_graph(
            WireEnv::Slice(&join.values, &words_t),
            &join.cond,
            "branch exit assertion",
        )?;
        let (node_wire_d, scratch_d, fwd_d) =
            ctx.builder
                .compute_graph_nodes(&graph_d, &in_wires_d, &[cond_d])?;
        ctx.builder.xor_bit_into(cond_d, &node_wire_d, cond_w)?;
        ctx.builder.uncompute_graph_nodes(scratch_d, &fwd_d)?;
        ctx.builder.free_scratch(cond_w);
    }

    for w in 0..ctx.builder.store_bits {
        let kt = fork_t.known.get(w).copied().flatten();
        let kf = fork_f.known.get(w).copied().flatten();
        ctx.builder.known[w] = if kt == kf { kt } else { None };
    }
    Ok((join_t, &join.values, words_t))
}

fn run_loop(
    ctx: &mut SynthCtx<'_>,
    cfg: &ProcCfg<'_>,
    loop_top: usize,
    top_fork: &Fork,
    in_words: Vec<Vec<usize>>,
) -> Result<(Label, Vec<Vec<usize>>), String> {
    let (_, _, a_entry) = ctx.builder.eval_cond_graph(
        WireEnv::Slice(&top_fork.values, &in_words),
        &top_fork.cond,
        "loop entry assertion",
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
                let (_, _, a_back) = ctx.builder.eval_cond_graph(
                    WireEnv::Slice(&top_fork.values, &back_words),
                    &top_fork.cond,
                    "loop entry assertion",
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
    ctx: &mut SynthCtx<'_>,
    cfg: &'a ProcCfg<'a>,
    mut blk: usize,
    mut head_vals: &'a Values,
    mut in_words: Vec<Vec<usize>>,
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
        let mut map = bind_wires(head_vals, in_words, &cfg.proc.name)?;
        for instr in &b.body {
            step_instr(ctx, &mut map, instr)?;
        }
        match &b.tail {
            Link::Ends(vs) => return Ok(Step::Done(Exit::End, take_wires(&mut map, vs)?)),
            Link::Jump(l, vs) => {
                return Ok(Step::Next {
                    block: cfg.target(*l)?,
                    via: *l,
                    words: take_wires(&mut map, vs)?,
                });
            }
            Link::Fork(f) if f.region == Region::Loop => {
                let (_, _, cond) = ctx.builder.eval_cond_graph(
                    WireEnv::Map(&map),
                    &f.cond,
                    "loop exit condition",
                )?;
                let words = take_wires(&mut map, &f.values)?;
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
                let fork_words = take_wires(&mut map, &f.values)?;
                let (join_blk, join_vals, merged) = run_if(ctx, cfg, f, fork_words)?;
                blk = join_blk;
                head_vals = join_vals;
                in_words = merged;
            }
            Link::Fork(_) => unreachable!(),
        }
    }
}

fn run_from(
    ctx: &mut SynthCtx<'_>,
    cfg: &ProcCfg<'_>,
    mut blk: usize,
    mut via: Option<Label>,
    mut cur_words: Vec<Vec<usize>>,
) -> Result<(Exit, Vec<Vec<usize>>), String> {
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

pub(crate) fn expand_proc(
    ctx: &mut SynthCtx<'_>,
    p: &Proc,
    start: Vec<Vec<usize>>,
) -> Result<Vec<Vec<usize>>, String> {
    let cfg = ProcCfg::build(p)?;
    let (exit, out) = run_from(ctx, &cfg, cfg.begin, None, start)?;
    match exit {
        Exit::End => Ok(out),
        _ => Err(format!("{}: procedure did not reach end", p.name)),
    }
}
