//! Operation selection for one update (S4, S7, S8; slice 2 patterns): `d ^= e`
//! ([`Sel::xor_into`]), `d += e` or `d -= e` ([`Sel::add_into`]), or a
//! constant rotation of `d`. The code changes only `d`: `e` never reads
//! `d` (core R-CHK, or `d` is a fresh temporary).
//!
//! | Expression | `d ^= e` | `d += e` (`-=`) |
//! |---|---|---|
//! | `0` | nothing | nothing |
//! | `k` | `XOR d, K` | `ADD d, K` (`SUB`) |
//! | `v` | `XOR d, v` | `ADD d, v` (`SUB`) |
//! | `a ^ b` | `a`, then `b` | via a temporary |
//! | `a & b`, `a \| b`, `a < b` | `ANDX`, `ORX`, `SLTUX` | via a temporary |
//! | `a << k`, `a >> k` | `SLLX`, `SRLX` (nothing for k ≥ 32) | via a temporary |
//! | `!a` | `SLTUX d, a, K1` (a <ᵤ 1) | via a temporary |
//! | `a == b` | `t ^= a ^ b`, `SLTUX d, t, K1` | via a temporary |
//! | `a + b`, `a - b` | via a temporary | `a`, then `b` (sign flipped for `-`) |
//! | `a * b` | via a temporary | `MAC d, a, b` (`MSUB`) |
//! | `y ^ (c * (x ^ y))`, `is_bool(c)` | `CSWAP c, X, Y`, `XOR d, Y`, `CSWAP c, X, Y` | via a temporary |
//! | `!!(a & 2^k)`, `!((a & 2^k) == 0)` | `SLLX t, a, 31-k`, `SRLX d, t, 31`, `SLLX t, a, 31-k` | via a temporary |
//!
//! The last two rows are slice 2 ([`super::patterns`]), tried before the
//! others. The select's condition `c` is used without its outer `!!` and
//! `0 ^` (`CSWAP` tests `c ≠ 0`); a literal condition selects its arm
//! directly, and equal arms are just `d ^= y`. An arm is used in its own
//! register only when it is a value not in the condition's register;
//! every other arm is computed into a temporary (`CSWAP` exchanges two
//! writable registers distinct from the condition). The bit test of bit
//! 31 is `SRLX d, a, 31` alone, and of a literal is the literal bit.
//!
//! "Via a temporary" computes `e` into a zero temporary `t`, combines `t`
//! into `d` (`XOR`, `ADD` or `SUB`) and clears `t` with the inverses of its
//! code in reverse order. An operand that is neither a value nor a literal
//! is computed into a temporary the same way, used once, and cleared.
//! `K` is the constant register of literal `k` and `K1` that of 1
//! ([`super::regs::Regs`]); literal 0 is `r0`. R-MIR shifts are by a
//! constant only, and every `Expr` form is in the table, so selection
//! itself never fails; a rotation by anything but a literal is refused.

use super::error::{MapError, Unsupported};
use super::patterns::{self, Select};
use super::regs::Regs;
use crate::op::{Op, Reg};
use recant_mir::ir::{BinOp, Expr, ShiftOp, UpdateOp, Value};
use std::collections::HashMap;

/// The selector of one procedure activation's updates.
pub(super) struct Sel<'a> {
    regs: &'a mut Regs,
    vals: &'a HashMap<Value, Reg>,
    ops: &'a mut Vec<Op>,
}

impl<'a> Sel<'a> {
    /// A selector that appends to `ops`, reading each live value's
    /// register from `vals`.
    pub(super) fn new(
        regs: &'a mut Regs,
        vals: &'a HashMap<Value, Reg>,
        ops: &'a mut Vec<Op>,
    ) -> Sel<'a> {
        Sel { regs, vals, ops }
    }

    /// `d op= e`.
    pub(super) fn update(&mut self, op: UpdateOp, d: Reg, e: &Expr) -> Result<(), MapError> {
        match op {
            UpdateOp::Xor => self.xor_into(d, e),
            UpdateOp::Add => self.add_into(d, e, true),
            UpdateOp::Sub => self.add_into(d, e, false),
            UpdateOp::Rotl | UpdateOp::Rotr => {
                let Expr::Lit(k) = e else {
                    return Err(MapError::Unsupported(Unsupported::VariableRotate));
                };
                let sh = (k & 31) as u8;
                if sh != 0 {
                    self.ops.push(if op == UpdateOp::Rotl {
                        Op::Rotl { d, sh }
                    } else {
                        Op::Rotr { d, sh }
                    });
                }
            }
        }
        Ok(())
    }

    /// The register of value `v`.
    fn val(&self, v: Value) -> Reg {
        self.vals[&v]
    }

    /// `e` into the zero temporary `t`.
    fn compute(&mut self, t: Reg, e: &Expr) {
        match e {
            Expr::Bin(BinOp::Add | BinOp::Sub | BinOp::Mul, ..) => self.add_into(t, e, true),
            _ => self.xor_into(t, e),
        }
    }

    /// Compute `e` into a zero temporary, run `then` with it, clear it.
    fn with_temp(&mut self, e: &Expr, then: impl FnOnce(&mut Self, Reg)) {
        let t = self.regs.push_temp();
        let start = self.ops.len();
        self.compute(t, e);
        let code = self.ops[start..].to_vec();
        then(self, t);
        self.ops.extend(code.iter().rev().map(|op| op.inverse()));
        self.regs.pop_temp();
    }

    /// Run `then` with a register holding `e`: a literal's constant, a
    /// value's register, or a temporary.
    fn operand(&mut self, e: &Expr, then: impl FnOnce(&mut Self, Reg)) {
        match e {
            Expr::Lit(k) => {
                let r = self.regs.konst(*k);
                then(self, r);
            }
            Expr::Val(v) => {
                let r = self.val(*v);
                then(self, r);
            }
            _ => self.with_temp(e, then),
        }
    }

    /// [`Sel::operand`] for two expressions.
    fn operands(&mut self, a: &Expr, b: &Expr, then: impl FnOnce(&mut Self, Reg, Reg)) {
        self.operand(a, |s, ra| s.operand(b, |s, rb| then(s, ra, rb)));
    }

    /// `d ^= e`.
    pub(super) fn xor_into(&mut self, d: Reg, e: &Expr) {
        if let Some(s) = patterns::select(e) {
            return self.select(d, &s);
        }
        if let Some((a, k)) = patterns::bit_test(e) {
            return self.bit(d, a, k);
        }
        match e {
            Expr::Lit(0) => {}
            Expr::Lit(k) => {
                let s = self.regs.konst(*k);
                self.ops.push(Op::Xor { d, s });
            }
            Expr::Val(v) => {
                let s = self.val(*v);
                self.ops.push(Op::Xor { d, s });
            }
            Expr::Bin(BinOp::Xor, a, b) => {
                self.xor_into(d, a);
                self.xor_into(d, b);
            }
            Expr::Bin(op @ (BinOp::And | BinOp::Or | BinOp::Lt), a, b) => {
                let op = *op;
                self.operands(a, b, |s, a, b| {
                    s.ops.push(match op {
                        BinOp::And => Op::Andx { d, a, b },
                        BinOp::Or => Op::Orx { d, a, b },
                        _ => Op::Sltux { d, a, b },
                    });
                });
            }
            Expr::Bin(BinOp::Eq, a, b) => {
                let diff = Expr::Bin(BinOp::Xor, a.clone(), b.clone());
                let one = self.regs.konst(1);
                self.with_temp(&diff, |s, t| {
                    s.ops.push(Op::Sltux { d, a: t, b: one });
                });
            }
            Expr::Bin(BinOp::Add | BinOp::Sub | BinOp::Mul, ..) => {
                self.with_temp(e, |s, t| s.ops.push(Op::Xor { d, s: t }));
            }
            Expr::Not(a) => {
                let one = self.regs.konst(1);
                self.operand(a, |s, a| s.ops.push(Op::Sltux { d, a, b: one }));
            }
            Expr::Shift(op, a, k) => {
                let Ok(sh) = u8::try_from(*k) else { return };
                if sh >= 32 {
                    return;
                }
                let op = *op;
                self.operand(a, |s, a| {
                    s.ops.push(match op {
                        ShiftOp::Left => Op::Sllx { d, a, sh },
                        ShiftOp::Right => Op::Srlx { d, a, sh },
                    });
                });
            }
        }
    }

    /// `d ^= s.x` if `s.c` is non-zero, else `d ^= s.y`.
    fn select(&mut self, d: Reg, s: &Select) {
        let same = match (s.x, s.y) {
            (Expr::Val(a), Expr::Val(b)) => self.val(*a) == self.val(*b),
            (x, y) => x == y,
        };
        match s.c {
            _ if same => self.xor_into(d, s.y),
            Expr::Lit(0) => self.xor_into(d, s.y),
            Expr::Lit(_) => self.xor_into(d, s.x),
            Expr::Val(v) => {
                let c = self.val(*v);
                self.cswap(d, c, s.x, s.y);
            }
            c => self.with_temp(c, |sel, c| sel.cswap(d, c, s.x, s.y)),
        }
    }

    /// `CSWAP c, X, Y`, `XOR d, Y`, `CSWAP c, X, Y` with the arms' registers.
    fn cswap(&mut self, d: Reg, c: Reg, x: &Expr, y: &Expr) {
        self.arm(x, c, |s, a| {
            s.arm(y, c, |s, b| {
                s.ops.push(Op::Cswap { c, a, b });
                s.ops.push(Op::Xor { d, s: b });
                s.ops.push(Op::Cswap { c, a, b });
            });
        });
    }

    /// Run `then` with a writable register holding the arm `e`: a value's
    /// own register unless it is `c`, else a temporary.
    fn arm(&mut self, e: &Expr, c: Reg, then: impl FnOnce(&mut Self, Reg)) {
        match e {
            Expr::Val(v) if self.val(*v) != c => {
                let r = self.val(*v);
                then(self, r);
            }
            _ => self.with_temp(e, then),
        }
    }

    /// `d ^= (a >> k) & 1`.
    fn bit(&mut self, d: Reg, a: &Expr, k: u32) {
        if let Expr::Lit(w) = a {
            return self.xor_into(d, &Expr::Lit((w >> k) & 1));
        }
        self.operand(a, |s, a| {
            if k >= 31 {
                s.ops.push(Op::Srlx { d, a, sh: 31 });
                return;
            }
            let sh = (31 - k) as u8;
            let t = s.regs.push_temp();
            s.ops.push(Op::Sllx { d: t, a, sh });
            s.ops.push(Op::Srlx { d, a: t, sh: 31 });
            s.ops.push(Op::Sllx { d: t, a, sh });
            s.regs.pop_temp();
        });
    }

    /// `d += e` when `plus`, else `d -= e`.
    pub(super) fn add_into(&mut self, d: Reg, e: &Expr, plus: bool) {
        let add = |s: Reg| {
            if plus {
                Op::Add { d, s }
            } else {
                Op::Sub { d, s }
            }
        };
        match e {
            Expr::Lit(0) => {}
            Expr::Lit(k) => {
                let s = self.regs.konst(*k);
                self.ops.push(add(s));
            }
            Expr::Val(v) => {
                let s = self.val(*v);
                self.ops.push(add(s));
            }
            Expr::Bin(BinOp::Add, a, b) => {
                self.add_into(d, a, plus);
                self.add_into(d, b, plus);
            }
            Expr::Bin(BinOp::Sub, a, b) => {
                self.add_into(d, a, plus);
                self.add_into(d, b, !plus);
            }
            Expr::Bin(BinOp::Mul, a, b) => self.operands(a, b, |s, a, b| {
                s.ops.push(if plus {
                    Op::Mac { d, a, b }
                } else {
                    Op::Msub { d, a, b }
                });
            }),
            _ => self.with_temp(e, |s, t| s.ops.push(add(t))),
        }
    }
}
