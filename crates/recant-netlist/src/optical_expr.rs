#![doc = "Graph-backed read-only expression lowering and Bennett uncomputation for optical synthesis."]

use std::collections::HashMap;

use recant_mir::ir::{BinOp, Expr, ShiftOp, UpdateOp, Value, Values};
use recant_spice::lal2_chain::Op;

use crate::bits::{Word, narrow};
use crate::gates::{Bit, Gate, Graph, MAX_NODES};
use crate::optical::RevGate;
use crate::optical_builder::RevBuilder;
use crate::prefix;

pub(crate) type LoweredGraph = (Vec<Option<usize>>, Vec<usize>, Vec<RevGate>);

#[derive(Clone, Copy)]
pub(crate) enum WireEnv<'a> {
    Map(&'a HashMap<Value, Vec<usize>>),
    Slice(&'a Values, &'a [Vec<usize>]),
}

impl<'a> WireEnv<'a> {
    fn get(self, v: Value) -> Option<&'a [usize]> {
        match self {
            WireEnv::Map(m) => m.get(&v).map(Vec::as_slice),
            WireEnv::Slice(vals, words) => vals
                .position(v)
                .and_then(|i| words.get(i))
                .map(Vec::as_slice),
        }
    }
}

impl RevBuilder {
    fn full(&self, what: &str) -> Result<(), String> {
        if self.width == 32 {
            Ok(())
        } else {
            Err(format!("{what} inspects high bits: it needs width 32"))
        }
    }

    fn eval_expr_into(
        &self,
        g: &mut Graph,
        in_wires: &mut HashMap<usize, usize>,
        val_bits: &mut HashMap<Value, Word>,
        env: WireEnv<'_>,
        e: &Expr,
    ) -> Result<Word, String> {
        if g.nodes.len() > MAX_NODES {
            return Err(format!("netlist exceeded {MAX_NODES} gate nodes"));
        }
        Ok(match e {
            Expr::Lit(v) => (0..self.width)
                .map(|i| Bit::Const((v >> i) & 1 == 1))
                .collect(),
            Expr::Val(v) => {
                if let Some(w) = val_bits.get(v) {
                    return Ok(w.clone());
                }
                let wires = env.get(*v).ok_or_else(|| format!("{v:?} not live"))?;
                let mut word = Vec::with_capacity(self.width);
                for (bit_idx, &wire) in wires.iter().enumerate() {
                    if let Some(b) = self.known[wire] {
                        word.push(Bit::Const(b));
                    } else {
                        let bit = g.input(v.0 as usize, bit_idx);
                        if let Bit::Node { id, .. } = bit {
                            in_wires.insert(id, wire);
                        }
                        word.push(bit);
                    }
                }
                val_bits.insert(*v, word.clone());
                word
            }
            Expr::Bin(op, a_expr, b_expr) => {
                if matches!(op, BinOp::Eq | BinOp::Lt)
                    && !(narrow(a_expr, self.width) && narrow(b_expr, self.width))
                {
                    let what = match op {
                        BinOp::Eq => "equality",
                        _ => "unsigned less-than",
                    };
                    self.full(what)?;
                }
                let a = self.eval_expr_into(g, in_wires, val_bits, env, a_expr)?;
                let b = self.eval_expr_into(g, in_wires, val_bits, env, b_expr)?;
                match op {
                    BinOp::Add => prefix::add(g, &a, &b, false),
                    BinOp::Sub => {
                        let nb: Word = b.iter().map(|x| !*x).collect();
                        prefix::add(g, &a, &nb, true)
                    }
                    BinOp::Xor => a.iter().zip(&b).map(|(x, y)| g.xor(*x, *y)).collect(),
                    BinOp::And => a.iter().zip(&b).map(|(x, y)| g.and(*x, *y)).collect(),
                    BinOp::Or => a.iter().zip(&b).map(|(x, y)| g.or(*x, *y)).collect(),
                    BinOp::Eq => prefix::equal(g, &a, &b),
                    BinOp::Lt => prefix::less_than(g, &a, &b),
                    BinOp::Mul => prefix::mul(g, &a, &b)?,
                    BinOp::Shl
                    | BinOp::Shr
                    | BinOp::Sar
                    | BinOp::Div
                    | BinOp::Rem
                    | BinOp::SDiv
                    | BinOp::SRem => {
                        return Err(format!("operator {op:?} is not expanded"));
                    }
                }
            }
            Expr::Shift(op, a, k) => {
                if *op == ShiftOp::Right && !narrow(a, self.width) {
                    self.full("a right shift")?;
                }
                let bits = self.eval_expr_into(g, in_wires, val_bits, env, a)?;
                let n = bits.len();
                let shift_k = *k as usize;
                (0..n)
                    .map(|i| match op {
                        ShiftOp::Left if i >= shift_k => bits[i - shift_k],
                        ShiftOp::Right if shift_k < n && i < n - shift_k => bits[i + shift_k],
                        _ => Bit::Const(false),
                    })
                    .collect()
            }
            Expr::Not(a) => {
                if !narrow(a, self.width) {
                    self.full("logical not")?;
                }
                let bits = self.eval_expr_into(g, in_wires, val_bits, env, a)?;
                prefix::is_zero(g, &bits)
            }
            Expr::Wide(..) => return Err("a 64-bit lane operation is not expanded".into()),
        })
    }

    pub(crate) fn eval_expr_graph(
        &self,
        env: WireEnv<'_>,
        e: &Expr,
    ) -> Result<(Graph, HashMap<usize, usize>, Word), String> {
        let mut g = Graph::default();
        let mut in_wires = HashMap::new();
        let mut val_bits = HashMap::new();
        let word = self.eval_expr_into(&mut g, &mut in_wires, &mut val_bits, env, e)?;
        Ok((g, in_wires, word))
    }

    pub(crate) fn eval_cond_graph(
        &self,
        env: WireEnv<'_>,
        e: &Expr,
        what: &str,
    ) -> Result<(Graph, HashMap<usize, usize>, Bit), String> {
        if !narrow(e, self.width) {
            self.full(what)?;
        }
        let (mut g, in_wires, word) = self.eval_expr_graph(env, e)?;
        let bit = prefix::or_tree(&mut g, &word);
        if g.nodes.len() > MAX_NODES {
            return Err(format!("netlist exceeded {MAX_NODES} gate nodes"));
        }
        Ok((g, in_wires, bit))
    }

    pub(crate) fn compute_graph_nodes(
        &mut self,
        g: &Graph,
        in_wires: &HashMap<usize, usize>,
        roots: &[Bit],
    ) -> Result<LoweredGraph, String> {
        let live = g.live(roots);
        let mut node_wire = vec![None; g.nodes.len()];
        let mut scratch_used = Vec::new();
        let start_len = self.gates.len();
        for (id, node) in g.nodes.iter().enumerate() {
            if !live[id] {
                continue;
            }
            match &node.gate {
                Gate::Input { .. } => {
                    let w = *in_wires
                        .get(&id)
                        .ok_or_else(|| format!("missing wire for graph input {id}"))?;
                    node_wire[id] = Some(w);
                }
                Gate::Op { op, ins } => {
                    let dst = self.alloc_scratch_for(ins.iter().filter_map(|b| match b {
                        Bit::Node { id, .. } => node_wire[*id],
                        Bit::Const(_) => None,
                    }));
                    scratch_used.push(dst);
                    node_wire[id] = Some(dst);
                    self.emit_graph_op(*op, ins, &node_wire, dst)?;
                }
            }
        }
        let fwd_gates = self.gates[start_len..].to_vec();
        Ok((node_wire, scratch_used, fwd_gates))
    }

    fn emit_graph_op(
        &mut self,
        op: Op,
        ins: &[Bit],
        node_wire: &[Option<usize>],
        dst: usize,
    ) -> Result<(), String> {
        let resolve = |b: Bit| -> Result<(usize, bool), String> {
            match b {
                Bit::Node { id, inv } => {
                    let w = node_wire[id].ok_or_else(|| format!("unresolved graph node {id}"))?;
                    Ok((w, inv))
                }
                Bit::Const(_) => Err("unexpected constant input inside graph op".into()),
            }
        };
        match (op, ins) {
            (Op::Buf, [a]) => {
                let (wa, inv) = resolve(*a)?;
                self.emit_cnot(wa, dst)?;
                if inv {
                    self.emit_not(dst)?;
                }
            }
            (Op::Xor, [a, b]) => {
                let (wa, ia) = resolve(*a)?;
                let (wb, ib) = resolve(*b)?;
                self.emit_cnot(wa, dst)?;
                self.emit_cnot(wb, dst)?;
                if ia != ib {
                    self.emit_not(dst)?;
                }
            }
            (Op::And, [a, b]) => {
                let (wa, ia) = resolve(*a)?;
                let (wb, ib) = resolve(*b)?;
                match (ia, ib) {
                    (false, false) => self.emit_toffoli(wa, wb, dst)?,
                    (true, false) => {
                        self.emit_cnot(wb, dst)?;
                        self.emit_toffoli(wa, wb, dst)?;
                    }
                    (false, true) => {
                        self.emit_cnot(wa, dst)?;
                        self.emit_toffoli(wa, wb, dst)?;
                    }
                    (true, true) => {
                        self.emit_not(dst)?;
                        self.emit_cnot(wa, dst)?;
                        self.emit_cnot(wb, dst)?;
                        self.emit_toffoli(wa, wb, dst)?;
                    }
                }
            }
            (Op::Mux, [s, x, y]) => {
                let (ws, is_s) = resolve(*s)?;
                let (mut wx, mut ix) = resolve(*x)?;
                let (mut wy, mut iy) = resolve(*y)?;
                if is_s {
                    std::mem::swap(&mut wx, &mut wy);
                    std::mem::swap(&mut ix, &mut iy);
                }
                if wx == wy {
                    self.emit_cnot(ws, dst)?;
                    self.emit_cnot(wy, dst)?;
                    if iy {
                        self.emit_not(dst)?;
                    }
                } else if ix == iy {
                    self.emit_fredkin(ws, wx, wy)?;
                    self.emit_cnot(wy, dst)?;
                    self.emit_fredkin(ws, wx, wy)?;
                    if ix {
                        self.emit_not(dst)?;
                    }
                } else if ix {
                    self.emit_not(wx)?;
                    self.emit_fredkin(ws, wx, wy)?;
                    self.emit_cnot(wy, dst)?;
                    self.emit_fredkin(ws, wx, wy)?;
                    self.emit_not(wx)?;
                } else {
                    self.emit_not(wy)?;
                    self.emit_fredkin(ws, wx, wy)?;
                    self.emit_cnot(wy, dst)?;
                    self.emit_fredkin(ws, wx, wy)?;
                    self.emit_not(wy)?;
                }
            }
            _ => return Err(format!("unsupported graph op {op:?} for optical lowering")),
        }
        Ok(())
    }

    pub(crate) fn uncompute_graph_nodes(
        &mut self,
        scratch_used: Vec<usize>,
        fwd_gates: &[RevGate],
    ) -> Result<(), String> {
        for &g in fwd_gates.iter().rev() {
            self.push_raw(g)?;
        }
        for w in scratch_used.into_iter().rev() {
            self.free_scratch(w);
        }
        Ok(())
    }

    pub(crate) fn xor_bit_into(
        &mut self,
        bit: Bit,
        node_wire: &[Option<usize>],
        dst: usize,
    ) -> Result<(), String> {
        match bit {
            Bit::Const(false) => Ok(()),
            Bit::Const(true) => self.emit_not(dst),
            Bit::Node { id, inv } => {
                let src = node_wire[id].ok_or_else(|| format!("missing node wire {id}"))?;
                self.emit_cnot(src, dst)?;
                if inv {
                    self.emit_not(dst)?;
                }
                Ok(())
            }
        }
    }

    pub(crate) fn apply_update_expr(
        &mut self,
        op: UpdateOp,
        dst_wires: &[usize],
        env: WireEnv<'_>,
        e: &Expr,
    ) -> Result<(), String> {
        if let Expr::Val(v) = e {
            let src_wires = env
                .get(*v)
                .ok_or_else(|| format!("{v:?} not live"))?
                .to_vec();
            return match op {
                UpdateOp::Xor => {
                    for (&s, &d) in src_wires.iter().zip(dst_wires) {
                        self.emit_cnot(s, d)?;
                    }
                    Ok(())
                }
                UpdateOp::Add => self.emit_add_inplace(&src_wires, dst_wires),
                UpdateOp::Sub => self.emit_sub_inplace(&src_wires, dst_wires),
                UpdateOp::Rotl | UpdateOp::Rotr => unreachable!(),
            };
        }
        if let Expr::Shift(ShiftOp::Left, inner, shift) = e
            && let Expr::Val(v) = inner.as_ref()
        {
            let k = *shift as usize;
            if k >= self.width {
                return Ok(());
            }
            let src_wires = env
                .get(*v)
                .ok_or_else(|| format!("{v:?} not live"))?
                .to_vec();
            let src_slice = &src_wires[..self.width - k];
            let dst_slice = &dst_wires[k..];
            return match op {
                UpdateOp::Xor => {
                    for (&s, &d) in src_slice.iter().zip(dst_slice) {
                        self.emit_cnot(s, d)?;
                    }
                    Ok(())
                }
                UpdateOp::Add => self.emit_add_inplace(src_slice, dst_slice),
                UpdateOp::Sub => self.emit_sub_inplace(src_slice, dst_slice),
                UpdateOp::Rotl | UpdateOp::Rotr => unreachable!(),
            };
        }
        if op == UpdateOp::Xor
            && let Expr::Lit(lit) = e
        {
            for (i, &d) in dst_wires.iter().enumerate() {
                if (lit >> i) & 1 == 1 {
                    self.emit_not(d)?;
                }
            }
            return Ok(());
        }
        if matches!(op, UpdateOp::Add | UpdateOp::Sub)
            && let Expr::Bin(BinOp::Mul, a_expr, b_expr) = e
            && let (Expr::Val(va), Expr::Val(vb)) = (a_expr.as_ref(), b_expr.as_ref())
        {
            let wa = env
                .get(*va)
                .ok_or_else(|| format!("{va:?} not live"))?
                .to_vec();
            let wb = env
                .get(*vb)
                .ok_or_else(|| format!("{vb:?} not live"))?
                .to_vec();
            return self.emit_mul_inplace(op == UpdateOp::Sub, &wa, &wb, dst_wires);
        }
        if op == UpdateOp::Xor
            && let Expr::Bin(BinOp::And, a_expr, b_expr) = e
            && let (Expr::Val(va), Expr::Val(vb)) = (a_expr.as_ref(), b_expr.as_ref())
            && va != vb
        {
            let wa = env
                .get(*va)
                .ok_or_else(|| format!("{va:?} not live"))?
                .to_vec();
            let wb = env
                .get(*vb)
                .ok_or_else(|| format!("{vb:?} not live"))?
                .to_vec();
            for i in 0..self.width {
                self.emit_toffoli(wa[i], wb[i], dst_wires[i])?;
            }
            return Ok(());
        }
        let (g, in_wires, out_word) = self.eval_expr_graph(env, e)?;
        let (node_wire, scratch_used, fwd_gates) =
            self.compute_graph_nodes(&g, &in_wires, &out_word)?;
        match op {
            UpdateOp::Xor => {
                for (i, &bit) in out_word.iter().enumerate() {
                    self.xor_bit_into(bit, &node_wire, dst_wires[i])?;
                }
            }
            UpdateOp::Add | UpdateOp::Sub => {
                let const_val = out_word
                    .iter()
                    .enumerate()
                    .try_fold(0u32, |acc, (i, &bit)| match bit {
                        Bit::Const(b) => Some(acc | (u32::from(b) << i)),
                        Bit::Node { .. } => None,
                    });
                if let (Some(ev), Some(dv)) = (const_val, self.known_word(dst_wires)) {
                    let mask = if self.width >= 32 {
                        u32::MAX
                    } else {
                        (1u32 << self.width) - 1
                    };
                    let new_v = match op {
                        UpdateOp::Add => dv.wrapping_add(ev) & mask,
                        _ => dv.wrapping_sub(ev) & mask,
                    };
                    self.emit_const_update(dst_wires, dv, new_v)?;
                } else {
                    let copy_start = self.gates.len();
                    let (op_wires, copies) =
                        self.operand_lanes(&out_word, &node_wire, &scratch_used)?;
                    let copy_gates = self.gates[copy_start..].to_vec();
                    match op {
                        UpdateOp::Add => self.emit_add_inplace(&op_wires, dst_wires)?,
                        _ => self.emit_sub_inplace(&op_wires, dst_wires)?,
                    }
                    for &cg in copy_gates.iter().rev() {
                        self.push_raw(cg)?;
                    }
                    for w in copies.into_iter().rev() {
                        self.free_scratch(w);
                    }
                }
            }
            UpdateOp::Rotl | UpdateOp::Rotr => unreachable!(),
        }
        self.uncompute_graph_nodes(scratch_used, &fwd_gates)
    }
}
