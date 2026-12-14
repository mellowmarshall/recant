//! Operation selection for one update (S4, S7, S8; slice 2 patterns): `d ^= e`
//! ([`Sel::xor_into`]), `d += e` or `d -= e` ([`Sel::add_into`]), or a
//! rotation of `d` (slice 3: by a literal, or by any expression in five
//! conditional stages). The code changes only `d`: `e` never reads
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
//! never fails except with [`MapError::TooLong`].
//!
//! `d rotl= k` is `ROTL d, k & 31` (nothing for 0; `rotr=` is `ROTR`).
//! `d rotl= e` for any other `e` reads `e`'s register `n` (a value's, or
//! a temporary that holds `e`) and rotates `d` by `2^k` when bit `k` of
//! `n` is 1, for `k` in 0..5 ([`Sel::rotate_by`]): 5 stages of 9
//! operations (3 + 1 + 1 + 1 + 3: bit test, `CSWAP`, rotation, `CSWAP`,
//! bit test), 45 in all, with two more zero temporaries and no constant.
//! `e` never reads `d`, so `n ≠ d`.
//!
//! `a | b` with [`patterns::disjoint_or`] (no bit can be 1 in both) is
//! `a ^ b`, so `d ^= a | b` is `d ^= a`, then `d ^= b`: no temporary, and
//! code linear in a chain of disjoint `|`s (a lifted `llvm.bitreverse`).
//!
//! Every operation goes through [`Sel::push`], which refuses as soon as
//! the code passes [`MAX_OPS`] ([`MapError::TooLong`]): an expression
//! tree whose temporaries nest deep (each level doubles its code) stops
//! at the limit instead of growing without bound.

use super::MAX_OPS;
use super::error::MapError;
use super::patterns::{self, Select};
use super::regs::Regs;
use crate::op::{Op, Reg};
use recant_mir::ir::{BinOp, Expr, ShiftOp, UpdateOp, Value};
use std::collections::HashMap;

/// The result of selection: `Err` only for [`MapError::TooLong`].
pub(super) type Res = Result<(), MapError>;

/// The selector of one procedure activation's updates.
pub(super) struct Sel<'a> {
    pub(super) regs: &'a mut Regs,
    vals: &'a HashMap<Value, Reg>,
    ops: &'a mut Vec<Op>,
    base: usize,
}

impl<'a> Sel<'a> {
    /// A selector that appends to `ops`, reading each live value's
    /// register from `vals`, on a site that has `base` operations before
    /// `ops`.
    pub(super) fn new(
        regs: &'a mut Regs,
        vals: &'a HashMap<Value, Reg>,
        ops: &'a mut Vec<Op>,
        base: usize,
    ) -> Sel<'a> {
        Sel {
            regs,
            vals,
            ops,
            base,
        }
    }

    /// `d op= e`; refused only when the code passes [`MAX_OPS`].
    pub(super) fn update(&mut self, op: UpdateOp, d: Reg, e: &Expr) -> Res {
        match op {
            UpdateOp::Xor => self.xor_into(d, e),
            UpdateOp::Add => self.add_into(d, e, true),
            UpdateOp::Sub => self.add_into(d, e, false),
            UpdateOp::Rotl | UpdateOp::Rotr => {
                let left = op == UpdateOp::Rotl;
                match e {
                    Expr::Lit(k) => self.rotate(d, (k & 31) as u8, left),
                    Expr::Val(v) => {
                        let n = self.val(*v);
                        self.rotate_by(d, n, left)
                    }
                    _ => self.with_temp(e, |s, n| s.rotate_by(d, n, left)),
                }
            }
        }
    }

    /// Append `op`, refusing once the code passes [`MAX_OPS`].
    pub(super) fn push(&mut self, op: Op) -> Res {
        self.extend([op])
    }

    /// Append `ops`, refusing (before it grows) if the site's code would
    /// pass [`MAX_OPS`].
    pub(super) fn extend(
        &mut self,
        ops: impl IntoIterator<Item = Op, IntoIter: ExactSizeIterator>,
    ) -> Res {
        let ops = ops.into_iter();
        let total = (self.base + self.ops.len()).saturating_add(ops.len());
        if total > MAX_OPS {
            return Err(MapError::TooLong { ops: total });
        }
        self.ops.extend(ops);
        Ok(())
    }

    /// `d op= s` for a register `s ≠ d` (a rotation by its low 5 bits).
    pub(super) fn apply_reg(&mut self, op: UpdateOp, d: Reg, s: Reg) -> Res {
        match op {
            UpdateOp::Xor => self.push(Op::Xor { d, s }),
            UpdateOp::Add => self.push(Op::Add { d, s }),
            UpdateOp::Sub => self.push(Op::Sub { d, s }),
            UpdateOp::Rotl | UpdateOp::Rotr => self.rotate_by(d, s, op == UpdateOp::Rotl),
        }
    }

    /// `ROTL d, sh` (`ROTR` unless `left`); nothing for 0.
    pub(super) fn rotate(&mut self, d: Reg, sh: u8, left: bool) -> Res {
        if sh == 0 {
            return Ok(());
        }
        self.push(if left {
            Op::Rotl { d, sh }
        } else {
            Op::Rotr { d, sh }
        })
    }

    /// Rotate `d` by the low 5 bits of register `n` (`n ≠ d`): for each
    /// bit `k`, `c` gets bit `k` of `n` (the bit test, `w` the scratch),
    /// `CSWAP c, d, w`, `w` rotates by `2^k`, `CSWAP c, d, w` (so `d`
    /// rotates when the bit is 1, and the zero in `w` rotates when it is
    /// 0), and the bit test again clears `c`: 9 operations a stage. `c`
    /// and `w` are zero temporaries, 0 again after each stage.
    fn rotate_by(&mut self, d: Reg, n: Reg, left: bool) -> Res {
        let c = self.regs.push_temp();
        let w = self.regs.push_temp();
        let mut r = Ok(());
        for k in 0..5u8 {
            let sh = 31 - k;
            let test = [
                Op::Sllx { d: w, a: n, sh },
                Op::Srlx { d: c, a: w, sh: 31 },
                Op::Sllx { d: w, a: n, sh },
            ];
            r = self
                .extend(test)
                .and_then(|()| self.push(Op::Cswap { c, a: d, b: w }))
                .and_then(|()| self.rotate(w, 1 << k, left))
                .and_then(|()| self.push(Op::Cswap { c, a: d, b: w }))
                .and_then(|()| self.extend(test));
            if r.is_err() {
                break;
            }
        }
        self.regs.pop_temp();
        self.regs.pop_temp();
        r
    }

    /// The register of value `v`.
    pub(super) fn val(&self, v: Value) -> Reg {
        self.vals[&v]
    }

    /// `e` into the zero temporary `t`.
    fn compute(&mut self, t: Reg, e: &Expr) -> Res {
        match e {
            Expr::Bin(BinOp::Add | BinOp::Sub | BinOp::Mul, ..) => self.add_into(t, e, true),
            _ => self.xor_into(t, e),
        }
    }

    /// Compute `e` into a zero temporary, run `then` with it, clear it.
    pub(super) fn with_temp(&mut self, e: &Expr, then: impl FnOnce(&mut Self, Reg) -> Res) -> Res {
        let t = self.regs.push_temp();
        let start = self.ops.len();
        let r = self.compute(t, e).and_then(|()| {
            let undo: Vec<Op> = self.ops[start..].iter().map(|op| op.inverse()).collect();
            then(self, t)?;
            self.extend(undo.into_iter().rev())
        });
        self.regs.pop_temp();
        r
    }

    /// Run `then` with a register holding `e`: a literal's constant, a
    /// value's register, or a temporary.
    fn operand(&mut self, e: &Expr, then: impl FnOnce(&mut Self, Reg) -> Res) -> Res {
        match e {
            Expr::Lit(k) => {
                let r = self.regs.konst(*k);
                then(self, r)
            }
            Expr::Val(v) => {
                let r = self.val(*v);
                then(self, r)
            }
            _ => self.with_temp(e, then),
        }
    }

    /// [`Sel::operand`] for two expressions.
    fn operands(
        &mut self,
        a: &Expr,
        b: &Expr,
        then: impl FnOnce(&mut Self, Reg, Reg) -> Res,
    ) -> Res {
        self.operand(a, |s, ra| s.operand(b, |s, rb| then(s, ra, rb)))
    }

    /// `d ^= e`.
    pub(super) fn xor_into(&mut self, d: Reg, e: &Expr) -> Res {
        if let Some(s) = patterns::select(e) {
            return self.select(d, &s);
        }
        if let Some((a, k)) = patterns::bit_test(e) {
            return self.bit(d, a, k);
        }
        match e {
            Expr::Lit(0) => Ok(()),
            Expr::Lit(k) => {
                let s = self.regs.konst(*k);
                self.push(Op::Xor { d, s })
            }
            Expr::Val(v) => {
                let s = self.val(*v);
                self.push(Op::Xor { d, s })
            }
            Expr::Bin(BinOp::Xor, a, b) => {
                self.xor_into(d, a)?;
                self.xor_into(d, b)
            }
            Expr::Bin(BinOp::Or, a, b) if patterns::disjoint_or(a, b) => {
                self.xor_into(d, a)?;
                self.xor_into(d, b)
            }
            Expr::Bin(op @ (BinOp::And | BinOp::Or | BinOp::Lt), a, b) => {
                let op = *op;
                self.operands(a, b, |s, a, b| {
                    s.push(match op {
                        BinOp::And => Op::Andx { d, a, b },
                        BinOp::Or => Op::Orx { d, a, b },
                        _ => Op::Sltux { d, a, b },
                    })
                })
            }
            Expr::Bin(BinOp::Eq, a, b) => {
                let diff = Expr::Bin(BinOp::Xor, a.clone(), b.clone());
                let one = self.regs.konst(1);
                self.with_temp(&diff, |s, t| s.push(Op::Sltux { d, a: t, b: one }))
            }
            Expr::Bin(BinOp::Add | BinOp::Sub | BinOp::Mul, ..) => {
                self.with_temp(e, |s, t| s.push(Op::Xor { d, s: t }))
            }
            Expr::Bin(..) | Expr::Wide(..) => {
                Err(MapError::Unsupported(super::Unsupported::Arithmetic))
            }
            Expr::Not(a) => {
                let one = self.regs.konst(1);
                self.operand(a, |s, a| s.push(Op::Sltux { d, a, b: one }))
            }
            Expr::Shift(op, a, k) => {
                let Ok(sh) = u8::try_from(*k) else {
                    return Ok(());
                };
                if sh >= 32 {
                    return Ok(());
                }
                let op = *op;
                self.operand(a, |s, a| {
                    s.push(match op {
                        ShiftOp::Left => Op::Sllx { d, a, sh },
                        ShiftOp::Right => Op::Srlx { d, a, sh },
                    })
                })
            }
        }
    }

    /// `d ^= s.x` if `s.c` is non-zero, else `d ^= s.y`.
    fn select(&mut self, d: Reg, s: &Select) -> Res {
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
                self.cswap(d, c, s.x, s.y)
            }
            c => self.with_temp(c, |sel, c| sel.cswap(d, c, s.x, s.y)),
        }
    }

    /// `CSWAP c, X, Y`, `XOR d, Y`, `CSWAP c, X, Y` with the arms' registers.
    fn cswap(&mut self, d: Reg, c: Reg, x: &Expr, y: &Expr) -> Res {
        self.arm(x, c, |s, a| {
            s.arm(y, c, |s, b| {
                s.extend([
                    Op::Cswap { c, a, b },
                    Op::Xor { d, s: b },
                    Op::Cswap { c, a, b },
                ])
            })
        })
    }

    /// Run `then` with a writable register holding the arm `e`: a value's
    /// own register unless it is `c`, else a temporary.
    fn arm(&mut self, e: &Expr, c: Reg, then: impl FnOnce(&mut Self, Reg) -> Res) -> Res {
        match e {
            Expr::Val(v) if self.val(*v) != c => {
                let r = self.val(*v);
                then(self, r)
            }
            _ => self.with_temp(e, then),
        }
    }

    /// `d ^= (a >> k) & 1`.
    fn bit(&mut self, d: Reg, a: &Expr, k: u32) -> Res {
        if let Expr::Lit(w) = a {
            return self.xor_into(d, &Expr::Lit((w >> k) & 1));
        }
        self.operand(a, |s, a| {
            if k >= 31 {
                return s.push(Op::Srlx { d, a, sh: 31 });
            }
            let sh = (31 - k) as u8;
            let t = s.regs.push_temp();
            let r = s.extend([
                Op::Sllx { d: t, a, sh },
                Op::Srlx { d, a: t, sh: 31 },
                Op::Sllx { d: t, a, sh },
            ]);
            s.regs.pop_temp();
            r
        })
    }

    /// `d += e` when `plus`, else `d -= e`.
    pub(super) fn add_into(&mut self, d: Reg, e: &Expr, plus: bool) -> Res {
        let add = |s: Reg| {
            if plus {
                Op::Add { d, s }
            } else {
                Op::Sub { d, s }
            }
        };
        match e {
            Expr::Lit(0) => Ok(()),
            Expr::Lit(k) => {
                let s = self.regs.konst(*k);
                self.push(add(s))
            }
            Expr::Val(v) => {
                let s = self.val(*v);
                self.push(add(s))
            }
            Expr::Bin(BinOp::Add, a, b) => {
                self.add_into(d, a, plus)?;
                self.add_into(d, b, plus)
            }
            Expr::Bin(BinOp::Sub, a, b) => {
                self.add_into(d, a, plus)?;
                self.add_into(d, b, !plus)
            }
            Expr::Bin(BinOp::Mul, a, b) => self.operands(a, b, |s, a, b| {
                s.push(if plus {
                    Op::Mac { d, a, b }
                } else {
                    Op::Msub { d, a, b }
                })
            }),
            _ => self.with_temp(e, |s, t| s.push(add(t))),
        }
    }
}
