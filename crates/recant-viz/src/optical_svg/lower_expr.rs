#![doc = "Reversible expression, logical NOT, and Cuccaro ripple-carry adder lowering for `optical_svg`."]

use std::collections::HashMap;

use recant_mir::ir::{BinOp, Expr, ShiftOp, Value};

use super::lower::OpticalLowerer;

impl OpticalLowerer {
    pub(super) fn emit_cuccaro_add(&mut self, dst: &[usize], src: &[usize]) -> Result<(), String> {
        let n = dst.len();
        if n == 0 {
            return Ok(());
        }
        if n == 1 {
            return self.emit_cnot(src[0], dst[0]);
        }
        let c0 = self.alloc_scratch()?;
        let maj = |this: &mut Self, a: usize, b: usize, c: usize| -> Result<(), String> {
            this.emit_cnot(c, b)?;
            this.emit_cnot(c, a)?;
            this.emit_toffoli(a, b, c)
        };
        let uma = |this: &mut Self, a: usize, b: usize, c: usize| -> Result<(), String> {
            this.emit_toffoli(a, b, c)?;
            this.emit_cnot(c, a)?;
            this.emit_cnot(a, b)
        };
        maj(self, c0, dst[0], src[0])?;
        for i in 1..n {
            maj(self, src[i - 1], dst[i], src[i])?;
        }
        for i in (1..n).rev() {
            uma(self, src[i - 1], dst[i], src[i])?;
        }
        uma(self, c0, dst[0], src[0])
    }

    pub(super) fn emit_cuccaro_sub(&mut self, dst: &[usize], src: &[usize]) -> Result<(), String> {
        let start = self.gates.len();
        self.emit_cuccaro_add(dst, src)?;
        self.gates[start..].reverse();
        Ok(())
    }

    pub(super) fn uncompute_range(&mut self, start: usize, end: usize) -> Result<(), String> {
        for idx in (start..end).rev() {
            let g = self.gates[idx];
            self.push_gate(g)?;
        }
        Ok(())
    }

    pub(super) fn eval_expr_xor(
        &mut self,
        dst: &[usize],
        env: &HashMap<Value, Vec<usize>>,
        e: &Expr,
    ) -> Result<(), String> {
        match e {
            Expr::Lit(k) => {
                for (i, &t) in dst.iter().enumerate() {
                    if (k >> i) & 1 == 1 {
                        self.emit_not(t)?;
                    }
                }
                Ok(())
            }
            Expr::Val(v) => {
                let src = env
                    .get(v)
                    .ok_or_else(|| format!("unbound value {v:?}"))?
                    .clone();
                for (&s, &t) in src.iter().zip(dst) {
                    self.emit_cnot(s, t)?;
                }
                Ok(())
            }
            Expr::Not(inner) => self.eval_logical_not(dst, env, inner),
            Expr::Shift(op, inner, amt) => {
                let shift = *amt as usize;
                let tmp = self.alloc_scratch_word()?;
                let start = self.gates.len();
                self.eval_expr_xor(&tmp, env, inner)?;
                let end = self.gates.len();
                match op {
                    ShiftOp::Left => {
                        for i in shift..self.width {
                            self.emit_cnot(tmp[i - shift], dst[i])?;
                        }
                    }
                    ShiftOp::Right => {
                        for i in 0..self.width.saturating_sub(shift) {
                            self.emit_cnot(tmp[i + shift], dst[i])?;
                        }
                    }
                }
                self.uncompute_range(start, end)
            }
            Expr::Bin(BinOp::Xor, a, b) => {
                self.eval_expr_xor(dst, env, a)?;
                self.eval_expr_xor(dst, env, b)
            }
            Expr::Bin(BinOp::And, a, b) => {
                if let (Expr::Val(va), Expr::Val(vb)) = (a.as_ref(), b.as_ref())
                    && va != vb
                {
                    let wa = env
                        .get(va)
                        .ok_or_else(|| format!("unbound value {va:?}"))?
                        .clone();
                    let wb = env
                        .get(vb)
                        .ok_or_else(|| format!("unbound value {vb:?}"))?
                        .clone();
                    for i in 0..self.width {
                        self.emit_toffoli(wa[i], wb[i], dst[i])?;
                    }
                    return Ok(());
                }
                let ta = self.alloc_scratch_word()?;
                let tb = self.alloc_scratch_word()?;
                let start = self.gates.len();
                self.eval_expr_xor(&ta, env, a)?;
                self.eval_expr_xor(&tb, env, b)?;
                let end = self.gates.len();
                for i in 0..self.width {
                    self.emit_toffoli(ta[i], tb[i], dst[i])?;
                }
                self.uncompute_range(start, end)
            }
            Expr::Bin(BinOp::Or, a, b) => {
                let ta = self.alloc_scratch_word()?;
                let tb = self.alloc_scratch_word()?;
                let start = self.gates.len();
                self.eval_expr_xor(&ta, env, a)?;
                self.eval_expr_xor(&tb, env, b)?;
                for i in 0..self.width {
                    self.emit_not(ta[i])?;
                    self.emit_not(tb[i])?;
                }
                let end = self.gates.len();
                for i in 0..self.width {
                    self.emit_not(dst[i])?;
                    self.emit_toffoli(ta[i], tb[i], dst[i])?;
                }
                self.uncompute_range(start, end)
            }
            _ => Err(format!(
                "expression {e:?} is not supported by optical_svg direct R-MIR lowering"
            )),
        }
    }

    fn eval_logical_not(
        &mut self,
        dst: &[usize],
        env: &HashMap<Value, Vec<usize>>,
        inner: &Expr,
    ) -> Result<(), String> {
        let tmp = self.alloc_scratch_word()?;
        let start = self.gates.len();
        self.eval_expr_xor(&tmp, env, inner)?;
        let end = self.gates.len();
        if self.width == 1 {
            self.emit_not(tmp[0])?;
            self.emit_cnot(tmp[0], dst[0])?;
            self.emit_not(tmp[0])?;
        } else {
            let chain_start = self.gates.len();
            for &bit in &tmp {
                self.emit_not(bit)?;
            }
            let mut acc = Vec::with_capacity(self.width - 1);
            for _ in 0..(self.width - 1) {
                acc.push(self.alloc_scratch()?);
            }
            self.emit_toffoli(tmp[0], tmp[1], acc[0])?;
            for i in 2..self.width {
                self.emit_toffoli(acc[i - 2], tmp[i], acc[i - 1])?;
            }
            let chain_end = self.gates.len();
            self.emit_cnot(acc[self.width - 2], dst[0])?;
            self.uncompute_range(chain_start, chain_end)?;
        }
        self.uncompute_range(start, end)
    }
}
