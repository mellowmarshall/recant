#![doc = "R-MIR instruction lowering and public optical Clements MZI synthesis entrypoints."]

use std::collections::HashMap;

use recant_mir::invert;
use recant_mir::ir::{BinOp, Dir, Expr, FlagOp, Instr, Module, Proc, UpdateOp, Value, Values};

use crate::gates::{Bit, Gate};
use crate::kernels::Kernel;
use crate::netlist::{self, Netlist};
use crate::optical::{ClementsMesh, RevCircuit};
use crate::optical_builder::RevBuilder;
use crate::optical_control::expand_proc;
use crate::optical_expr::WireEnv;

pub(crate) struct SynthCtx<'a> {
    pub(crate) builder: &'a mut RevBuilder,
    pub(crate) procs: &'a [Proc],
    pub(crate) stack: Vec<usize>,
    pub(crate) block_steps: usize,
    pub(crate) validated_total: bool,
}

fn module_has_burn(m: &Module) -> bool {
    m.procs
        .iter()
        .chain([&m.main])
        .flat_map(|p| &p.blocks)
        .flat_map(|b| &b.body)
        .any(|i| {
            matches!(
                i,
                Instr::Flag {
                    op: FlagOp::Burn | FlagOp::Unburn,
                    ..
                }
            )
        })
}

pub(crate) fn bind_wires(
    vals: &Values,
    words: Vec<Vec<usize>>,
    proc_name: &str,
) -> Result<HashMap<Value, Vec<usize>>, String> {
    if vals.len() != words.len() {
        return Err(format!(
            "{proc_name}: {} words for {} values",
            words.len(),
            vals.len()
        ));
    }
    Ok(vals.iter().zip(words).collect())
}

pub(crate) fn take_wires(
    map: &mut HashMap<Value, Vec<usize>>,
    vals: &Values,
) -> Result<Vec<Vec<usize>>, String> {
    vals.iter()
        .map(|v| {
            map.remove(&v)
                .ok_or_else(|| format!("{v:?} not live at the end"))
        })
        .collect()
}

pub(crate) fn assert_known_from_cond(
    builder: &mut RevBuilder,
    vals: &Values,
    words: &[Vec<usize>],
    expr: &Expr,
    truth: bool,
) {
    match (expr, truth) {
        (Expr::Not(inner), t) => assert_known_from_cond(builder, vals, words, inner, !t),
        (Expr::Val(v), false) => {
            if let Some(idx) = vals.position(*v) {
                for &w in &words[idx] {
                    builder.known[w] = Some(false);
                }
            }
        }
        (Expr::Bin(BinOp::Eq, a, b), true) => {
            let pair = match (a.as_ref(), b.as_ref()) {
                (Expr::Val(v), Expr::Lit(k)) | (Expr::Lit(k), Expr::Val(v)) => Some((*v, *k)),
                _ => None,
            };
            if let Some((v, k)) = pair
                && let Some(idx) = vals.position(v)
            {
                for (bit, &w) in words[idx].iter().enumerate() {
                    builder.known[w] = Some((k >> bit) & 1 == 1);
                }
            }
        }
        _ => {}
    }
}

pub(crate) fn step_instr(
    ctx: &mut SynthCtx<'_>,
    map: &mut HashMap<Value, Vec<usize>>,
    instr: &Instr,
) -> Result<(), String> {
    match instr {
        Instr::Update { op, dst, src, e } => {
            let dst_wires = map.remove(src).ok_or_else(|| format!("{src:?} not live"))?;
            match op {
                UpdateOp::Add | UpdateOp::Sub | UpdateOp::Xor => {
                    ctx.builder
                        .apply_update_expr(*op, &dst_wires, WireEnv::Map(map), e)?;
                }
                UpdateOp::Rotl | UpdateOp::Rotr => {
                    if ctx.builder.width != 32 {
                        return Err("a rotation inspects high bits: it needs width 32".into());
                    }
                    let Expr::Lit(k) = e else {
                        return Err("a rotation by a variable amount is not wiring".into());
                    };
                    let shift = (k & 31) as usize;
                    let amount = if *op == UpdateOp::Rotl {
                        shift
                    } else {
                        (32 - shift) & 31
                    };
                    ctx.builder.emit_rotl(&dst_wires, amount)?;
                }
            }
            map.insert(*dst, dst_wires);
        }
        Instr::Swap { dst, src } => {
            let wa = map.remove(&src.0).ok_or("swap of a dead value")?;
            let wb = map.remove(&src.1).ok_or("swap of a dead value")?;
            for (&a, &b) in wa.iter().zip(&wb) {
                ctx.builder.emit_swap(a, b)?;
            }
            map.insert(dst.0, wa);
            map.insert(dst.1, wb);
        }
        Instr::Call {
            dir,
            proc,
            args,
            results,
        } => {
            let callee = ctx
                .procs
                .get(*proc)
                .ok_or_else(|| format!("unknown procedure index {proc}"))?;
            if ctx.stack.contains(proc) {
                return Err(format!(
                    "recursive call to `{}` is not expanded",
                    callee.name
                ));
            }
            let mut arg_words = Vec::with_capacity(args.len());
            for v in args.iter() {
                let w = map
                    .remove(&v)
                    .ok_or_else(|| format!("{v:?} not live at call to `{}`", callee.name))?;
                arg_words.push(w);
            }
            ctx.stack.push(*proc);
            let out = match dir {
                Dir::Forward => expand_proc(ctx, callee, arg_words),
                Dir::Backward => {
                    let inv = invert::proc(callee);
                    expand_proc(ctx, &inv, arg_words)
                }
            };
            ctx.stack.pop();
            let out = out?;
            if out.len() != results.len() {
                return Err(format!(
                    "{}: {} results for {} values",
                    callee.name,
                    out.len(),
                    results.len()
                ));
            }
            for (dst, w) in results.iter().zip(out) {
                map.insert(dst, w);
            }
        }
        Instr::Mem { .. } => return Err("memory accesses are not expanded".into()),
        Instr::Flag { op, dst, src } => {
            let wires = map.remove(src).ok_or_else(|| format!("{src:?} not live"))?;
            match op {
                FlagOp::Park { .. } | FlagOp::Wake { .. } => {
                    return Err("park flags are not expanded".into());
                }
                FlagOp::Burn => {
                    for &w in &wires {
                        ctx.builder.emit_oeo_absorb(w)?;
                    }
                }
                FlagOp::Unburn => {
                    return Err("unburn horizon cannot be synthesized into an optical mesh".into());
                }
                _ => return Err("I/O horizon instructions are not expanded".into()),
            }
            map.insert(*dst, wires);
        }
    }
    Ok(())
}

#[doc = "Synthesize an R-MIR module at `width` bits with `zero` ancilla indices into a reversible gate circuit."]
pub fn synthesize_module(m: &Module, width: usize, zero: &[usize]) -> Result<RevCircuit, String> {
    let validated_total = validate_module(m, width, zero)?.is_some();
    synthesize_gates(m, width, zero, validated_total, false)
}

#[doc = "Synthesize both staged and direct reversible gate circuits after one validation pass."]
pub(crate) fn synthesize_staged_and_direct(
    m: &Module,
    width: usize,
    zero: &[usize],
) -> Result<(RevCircuit, RevCircuit), String> {
    let validated_total = validate_module(m, width, zero)?.is_some();
    let staged = synthesize_gates(m, width, zero, validated_total, true)?;
    let direct = synthesize_gates(m, width, zero, validated_total, false)?;
    Ok((staged, direct))
}

/// Retain the validation graph for comparisons. Absorption and its inverse
/// have no reversible graph, even if an optical-only run can model a sink.
pub(crate) fn synthesize_with_netlist(
    m: &Module,
    width: usize,
    zero: &[usize],
) -> Result<Option<(RevCircuit, Netlist)>, String> {
    let Some(net) = validate_module(m, width, zero)? else {
        return Ok(None);
    };
    Ok(Some((synthesize_gates(m, width, zero, true, false)?, net)))
}

fn validate_module(m: &Module, width: usize, zero: &[usize]) -> Result<Option<Netlist>, String> {
    if width == 0 || width > 32 {
        return Err(format!("width {width} is out of range 1..=32"));
    }
    for (idx, &z) in zero.iter().enumerate() {
        if z >= m.vars.len() {
            return Err(format!(
                "zero variable index {z} out of range (0..{})",
                m.vars.len()
            ));
        }
        if zero[..idx].contains(&z) {
            return Err(format!("duplicate zero variable index {z}"));
        }
    }
    (!module_has_burn(m))
        .then(|| netlist::generate(m, width, zero))
        .transpose()
}

fn synthesize_gates(
    m: &Module,
    width: usize,
    zero: &[usize],
    validated_total: bool,
    staged: bool,
) -> Result<RevCircuit, String> {
    let mut builder = RevBuilder::new(m.vars.clone(), width, zero.to_vec());
    builder.staged = staged;
    let start: Vec<Vec<usize>> = (0..m.vars.len())
        .map(|v| (0..width).map(|b| v * width + b).collect())
        .collect();
    let mut ctx = SynthCtx {
        builder: &mut builder,
        procs: &m.procs,
        stack: Vec::new(),
        block_steps: 0,
        validated_total,
    };
    let _ = expand_proc(&mut ctx, &m.main, start)?;
    builder.finish()
}

#[doc = "Synthesize an R-MIR module directly into a scheduled Clements rectangular MZI mesh."]
pub fn synthesize_mesh(m: &Module, width: usize, zero: &[usize]) -> Result<ClementsMesh, String> {
    let circuit = synthesize_module(m, width, zero)?;
    ClementsMesh::from_circuit(&circuit)
}

#[doc = "Synthesize a built-in `recant-netlist` kernel into its R-MIR module and Clements MZI mesh."]
pub fn synthesize_kernel(k: &Kernel) -> Result<(Module, ClementsMesh), String> {
    let m = k.module()?;
    let zero = k.zero_vars(&m)?;
    let mesh = synthesize_mesh(&m, k.width, &zero)?;
    Ok((m, mesh))
}

#[doc = "Lower the forward half of an existing `Netlist` into a zero-garbage Bennett compute-copy-uncompute circuit."]
pub fn synthesize_netlist_forward(net: &Netlist) -> Result<RevCircuit, String> {
    let mut vars = net.vars.clone();
    let mut zero_vars = Vec::new();
    for (v, word) in net.start.iter().enumerate() {
        if word.iter().all(|b| matches!(b, Bit::Const(false))) {
            zero_vars.push(v);
        }
    }
    let out_offset = vars.len();
    for (v, name) in net.vars.iter().enumerate() {
        vars.push(format!("{name}_out"));
        zero_vars.push(out_offset + v);
    }
    let mut builder = RevBuilder::new(vars, net.width, zero_vars);
    let mut in_wires = HashMap::new();
    for (id, node) in net.graph.nodes.iter().enumerate() {
        if let Gate::Input { var, bit } = node.gate {
            in_wires.insert(id, var * net.width + bit);
        }
    }
    let roots: Vec<Bit> = net.mid.iter().flatten().copied().collect();
    let (node_wire, scratch_used, fwd_gates) =
        builder.compute_graph_nodes(&net.graph, &in_wires, &roots)?;
    for (v, word) in net.mid.iter().enumerate() {
        for (b, &bit) in word.iter().enumerate() {
            let dst = (out_offset + v) * net.width + b;
            builder.xor_bit_into(bit, &node_wire, dst)?;
        }
    }
    builder.uncompute_graph_nodes(scratch_used, &fwd_gates)?;
    builder.finish()
}
