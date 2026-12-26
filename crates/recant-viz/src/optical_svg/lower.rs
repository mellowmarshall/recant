#![doc = "Direct R-MIR and Recant source lowering into scheduled dual-rail Clements MZI mesh specs."]

use std::collections::HashMap;

use recant_mir::invert;
use recant_mir::ir::{Dir, Expr, FlagOp, Instr, Link, Module, Proc, UpdateOp, Value};
use recant_mir::wf;

use super::schedule::{GateOp, GateProgram, schedule_gates};
use super::{MAX_VIZ_WAVEGUIDES, OpticalMeshSpec};

const MAX_VIZ_GATES: usize = 200_000;

pub(super) struct OpticalLowerer {
    pub(super) width: usize,
    pub(super) vars: Vec<String>,
    pub(super) zero_vars: Vec<usize>,
    pub(super) total_bits: usize,
    pub(super) gates: Vec<GateOp>,
}

impl OpticalLowerer {
    fn new(vars: Vec<String>, width: usize, zero_vars: Vec<usize>) -> Result<Self, String> {
        let total_bits = vars
            .len()
            .checked_mul(width)
            .ok_or("store bit count overflow")?;
        if total_bits > MAX_VIZ_WAVEGUIDES / 2 {
            return Err(format!(
                "optical waveguide count {} exceeds limit {MAX_VIZ_WAVEGUIDES}",
                total_bits.saturating_mul(2)
            ));
        }
        Ok(Self {
            width,
            vars,
            zero_vars,
            total_bits,
            gates: Vec::new(),
        })
    }

    pub(super) fn alloc_scratch(&mut self) -> Result<usize, String> {
        if self.total_bits >= MAX_VIZ_WAVEGUIDES / 2 {
            return Err(format!(
                "optical waveguide count exceeded limit {MAX_VIZ_WAVEGUIDES}"
            ));
        }
        let bit = self.total_bits;
        self.total_bits += 1;
        Ok(bit)
    }

    pub(super) fn alloc_scratch_word(&mut self) -> Result<Vec<usize>, String> {
        let mut word = Vec::with_capacity(self.width);
        for _ in 0..self.width {
            word.push(self.alloc_scratch()?);
        }
        Ok(word)
    }

    pub(super) fn push_gate(&mut self, gate: GateOp) -> Result<(), String> {
        if self.gates.len() >= MAX_VIZ_GATES {
            return Err(format!("optical gate count exceeded {MAX_VIZ_GATES}"));
        }
        self.gates.push(gate);
        Ok(())
    }

    pub(super) fn emit_not(&mut self, t: usize) -> Result<(), String> {
        self.push_gate(GateOp::Not(t))
    }

    fn emit_swap(&mut self, a: usize, b: usize) -> Result<(), String> {
        if a != b {
            self.push_gate(GateOp::Swap(a, b))?;
        }
        Ok(())
    }

    pub(super) fn emit_cnot(&mut self, c: usize, t: usize) -> Result<(), String> {
        self.push_gate(GateOp::Cnot(c, t))
    }

    pub(super) fn emit_toffoli(&mut self, c1: usize, c2: usize, t: usize) -> Result<(), String> {
        self.push_gate(GateOp::Toffoli(c1, c2, t))
    }

    fn emit_absorb(&mut self, t: usize) -> Result<(), String> {
        self.push_gate(GateOp::Absorb(t))
    }

    fn lower_proc(
        &mut self,
        procs: &[Proc],
        proc: &Proc,
        args: Vec<Vec<usize>>,
        stack: &mut Vec<usize>,
    ) -> Result<Vec<Vec<usize>>, String> {
        if proc.blocks.len() != 1 {
            return Err(format!(
                "procedure `{}` has {} blocks; optical_svg lowering expects straight-line blocks",
                proc.name,
                proc.blocks.len()
            ));
        }
        let block = &proc.blocks[0];
        let head_vals = block.head.values();
        if head_vals.len() != args.len() {
            return Err(format!(
                "procedure `{}` arity mismatch ({} vs {})",
                proc.name,
                head_vals.len(),
                args.len()
            ));
        }
        let mut env: HashMap<Value, Vec<usize>> = head_vals.iter().zip(args).collect();
        for instr in &block.body {
            match instr {
                Instr::Update { op, dst, src, e } => {
                    let dst_bits = env
                        .remove(src)
                        .ok_or_else(|| format!("dead source value {src:?}"))?;
                    match op {
                        UpdateOp::Xor => self.eval_expr_xor(&dst_bits, &env, e)?,
                        UpdateOp::Add | UpdateOp::Sub => match e {
                            Expr::Val(v) => {
                                let rhs = env
                                    .get(v)
                                    .ok_or_else(|| format!("unbound value {v:?}"))?
                                    .clone();
                                if *op == UpdateOp::Add {
                                    self.emit_cuccaro_add(&dst_bits, &rhs)?;
                                } else {
                                    self.emit_cuccaro_sub(&dst_bits, &rhs)?;
                                }
                            }
                            other => {
                                let tmp = self.alloc_scratch_word()?;
                                let start = self.gates.len();
                                self.eval_expr_xor(&tmp, &env, other)?;
                                let end = self.gates.len();
                                if *op == UpdateOp::Add {
                                    self.emit_cuccaro_add(&dst_bits, &tmp)?;
                                } else {
                                    self.emit_cuccaro_sub(&dst_bits, &tmp)?;
                                }
                                self.uncompute_range(start, end)?;
                            }
                        },
                        UpdateOp::Rotl | UpdateOp::Rotr => {
                            let Expr::Lit(k) = e else {
                                return Err("variable rotation amount is not supported".into());
                            };
                            let shift = ((*k & 31) as usize) % self.width;
                            let left = if *op == UpdateOp::Rotl {
                                shift
                            } else {
                                (self.width - shift) % self.width
                            };
                            if left > 0 {
                                let mut perm: Vec<usize> = (0..self.width).collect();
                                let want: Vec<usize> = (0..self.width)
                                    .map(|i| (i + self.width - left) % self.width)
                                    .collect();
                                for i in 0..self.width {
                                    if perm[i] != want[i] {
                                        let j = perm
                                            .iter()
                                            .position(|&p| p == want[i])
                                            .expect("permutation element present");
                                        self.emit_swap(dst_bits[i], dst_bits[j])?;
                                        perm.swap(i, j);
                                    }
                                }
                            }
                        }
                    }
                    env.insert(*dst, dst_bits);
                }
                Instr::Swap { dst, src } => {
                    let wa = env.remove(&src.0).ok_or("dead swap lhs")?;
                    let wb = env.remove(&src.1).ok_or("dead swap rhs")?;
                    for (&a, &b) in wa.iter().zip(&wb) {
                        self.emit_swap(a, b)?;
                    }
                    env.insert(dst.0, wa);
                    env.insert(dst.1, wb);
                }
                Instr::Call {
                    dir,
                    proc: callee_idx,
                    args: call_args,
                    results,
                } => {
                    if stack.contains(callee_idx) {
                        return Err("recursive call is not supported in optical_svg".into());
                    }
                    let callee = procs
                        .get(*callee_idx)
                        .ok_or_else(|| format!("unknown proc {callee_idx}"))?;
                    let mut in_words = Vec::with_capacity(call_args.len());
                    for v in call_args.iter() {
                        in_words.push(env.remove(&v).ok_or("dead call arg")?);
                    }
                    stack.push(*callee_idx);
                    let out_words = match dir {
                        Dir::Forward => self.lower_proc(procs, callee, in_words, stack),
                        Dir::Backward => {
                            let inv = invert::proc(callee);
                            self.lower_proc(procs, &inv, in_words, stack)
                        }
                    }?;
                    stack.pop();
                    if out_words.len() != results.len() {
                        return Err(format!(
                            "callee `{}` returned {} values for {} results",
                            callee.name,
                            out_words.len(),
                            results.len()
                        ));
                    }
                    for (r, w) in results.iter().zip(out_words) {
                        env.insert(r, w);
                    }
                }
                Instr::Flag {
                    op: FlagOp::Burn,
                    dst,
                    src,
                } => {
                    let bits = env.remove(src).ok_or("dead burn source")?;
                    for &b in &bits {
                        self.emit_absorb(b)?;
                    }
                    env.insert(*dst, bits);
                }
                Instr::Flag { op, .. } => {
                    return Err(format!("flag {op:?} is not supported in optical_svg"));
                }
                Instr::Mem { .. } => {
                    return Err("memory instructions are not supported in optical_svg".into());
                }
            }
        }
        let Link::Ends(tail_vals) = &block.tail else {
            return Err("non-terminal block link is not supported in optical_svg".into());
        };
        tail_vals
            .iter()
            .map(|v| env.remove(&v).ok_or_else(|| format!("dead tail {v:?}")))
            .collect()
    }
}

#[doc = "Lower a well-formed `R-MIR` module into a scheduled Clements MZI mesh specification. Choosing `width < 32` narrows rotations, right shifts, and logical NOT to `width` bits for compact visualization."]
pub fn mesh_from_rmir(
    name: &str,
    m: &Module,
    width: usize,
    zero: &[usize],
) -> Result<OpticalMeshSpec, String> {
    if width == 0 || width > 32 {
        return Err(format!("width {width} is out of range 1..=32"));
    }
    wf::check(m).map_err(|e| format!("{name}: ill-formed R-MIR: {e:?}"))?;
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
    let mut lowerer = OpticalLowerer::new(m.vars.clone(), width, zero.to_vec())?;
    let start: Vec<Vec<usize>> = (0..m.vars.len())
        .map(|v| (0..width).map(|b| v * width + b).collect())
        .collect();
    let mut stack = Vec::new();
    let _ = lowerer.lower_proc(&m.procs, &m.main, start, &mut stack)?;
    schedule_gates(
        GateProgram {
            vars: lowerer.vars,
            width: lowerer.width,
            zero_vars: lowerer.zero_vars,
            total_bits: lowerer.total_bits,
            gates: lowerer.gates,
        },
        name,
    )
}

#[doc = "Parse, check, lower, and schedule a Recant `.rc` source program into a Clements MZI mesh spec. Choosing `width < 32` narrows rotations, right shifts, and logical NOT to `width` bits for compact visualization."]
pub fn mesh_from_source(
    name: &str,
    source: &str,
    width: usize,
    zero: &[&str],
) -> Result<OpticalMeshSpec, String> {
    let ast = recant_syntax::parse_checked(source).map_err(|d| format!("{name}: {d:?}"))?;
    let m = recant_mir::lower::lower(&ast).map_err(|d| format!("{name}: {d:?}"))?;
    let mut zero_idx = Vec::with_capacity(zero.len());
    for &z in zero {
        let pos = m
            .vars
            .iter()
            .position(|v| v == z)
            .ok_or_else(|| format!("{name}: unknown zero variable `{z}`"))?;
        if zero_idx.contains(&pos) {
            return Err(format!("{name}: duplicate zero variable `{z}`"));
        }
        zero_idx.push(pos);
    }
    mesh_from_rmir(name, &m, width, &zero_idx)
}
