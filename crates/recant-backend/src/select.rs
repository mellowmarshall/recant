//! Instruction selection for updates and expressions (spec/lang/README.md,
//! the PISA-T column; spec/core/README.md for the rotation by a variable).
//!
//! Each function emits code that changes only its target register: `d ^=
//! e` ([`Sel::xor_into`]), `d += e` or `d -= e` ([`Sel::add_into`]), or a
//! rotation of `d` ([`Sel::rotate`]). `e` never reads `d` (core R-CHK, or
//! `d` is a fresh temporary). Every temporary is computed into a register
//! that holds 0, used, and uncomputed by the inverse of its code, so it
//! holds 0 again when the code ends.
//!
//! | Update | Selection |
//! |---|---|
//! | `x += y`, `x -= y` | `ADD`, `SUB` |
//! | `x += k`, `x -= k` | `ADDI x, ±k` when ±k is in -32767..=32767 (nothing for 0) |
//! | `x += y * z`, `x -= y * z` | `MAC x, y, z`; `NEG x; MAC x, y, z; NEG x` |
//! | `x += a + b`, `x += a - b` | the two parts in turn (also for `-=`) |
//! | `x ^= y`, `x ^= k` | `XOR`; `XORI` (k < 2^16), else `ROTL x, 16; XORI x, k >> 16; ROTR x, 16; XORI x, k & 0xffff` |
//! | `x ^= a ^ b` | the two parts in turn |
//! | `x ^= y & z`, `y \| z`, `y < z` | `ANDX`, `ORX`, `SLTUX` |
//! | `x ^= y << k`, `y >> k` | `SLLX`, `SRLX` (k < 32; nothing for k ≥ 32) |
//! | `x ^= !y` | `XORI w, 1; SLTUX x, y, w; XORI w, 1` (y <ᵤ 1) |
//! | `x ^= a == b` | `u := a ^ b`, then as `!u` |
//! | `x ^= !!a`, `x ^= !(a == b)` | `SLTUX x, r0, u` (0 <ᵤ u) |
//! | `x rotl= k`, `x rotr= k` | `ROTL x, k mod 32`, `ROTR` (nothing for k mod 32 = 0) |
//! | `x rotl= e` | per amount bit i: `XORI m, 2^i; ANDX c, a, m; XOR c, m; BNZ c, 2; ROTL x, 2^i; CBNZ c, 2; XOR c, m; ANDX c, a, m; XORI m, 2^i` |
//!
//! An operand that is not a variable is computed into a temporary first;
//! any other `x += e` computes `e` into a temporary and adds it.

use crate::Error;
use crate::op::{Op, inverse};
use crate::regs::Temps;
use recant_emu::isa::Reg;
use recant_mir::ir::{BinOp, Expr, ShiftOp, UpdateOp, Value};

type R = Result<(), Error>;

/// An `ADDI` immediate for `v`, if it fits with its negation.
fn imm(v: u32) -> Option<i16> {
    let s = v as i32;
    match (-32767..=32767).contains(&s) {
        true => Some(s as i16),
        false => None,
    }
}

/// The selector: emits operations for one statement or condition.
pub struct Sel<'a> {
    temps: &'a mut Temps,
    reg: &'a dyn Fn(Value) -> Reg,
    /// The operations so far.
    pub out: Vec<Op>,
}

impl<'a> Sel<'a> {
    /// A selector that reads value `v` from register `reg(v)`.
    pub fn new(temps: &'a mut Temps, reg: &'a dyn Fn(Value) -> Reg) -> Sel<'a> {
        Sel {
            temps,
            reg,
            out: Vec::new(),
        }
    }

    fn push(&mut self, o: Op) {
        self.out.push(o);
    }

    /// The update `d := d op e`.
    pub fn update(&mut self, op: UpdateOp, d: Reg, e: &Expr) -> R {
        match op {
            UpdateOp::Add => self.add_into(d, e, false),
            UpdateOp::Sub => self.add_into(d, e, true),
            UpdateOp::Xor => self.xor_into(d, e),
            UpdateOp::Rotl => self.rotate(d, e, true),
            UpdateOp::Rotr => self.rotate(d, e, false),
        }
    }

    /// Compute into a fresh temporary with `compute`, run `then` on it, and
    /// uncompute it.
    fn with_temp(
        &mut self,
        compute: impl FnOnce(&mut Self, Reg) -> R,
        then: impl FnOnce(&mut Self, Reg) -> R,
    ) -> R {
        let t = self.temps.alloc()?;
        let start = self.out.len();
        compute(self, t)?;
        let code = self.out[start..].to_vec();
        then(self, t)?;
        self.out.extend(inverse(&code));
        self.temps.free();
        Ok(())
    }

    /// Run `then` on a register holding the value of `e`: the variable's
    /// own register, or a temporary.
    fn with1(&mut self, e: &Expr, then: impl FnOnce(&mut Self, Reg) -> R) -> R {
        match e {
            Expr::Val(v) => then(self, (self.reg)(*v)),
            _ => self.with_temp(|s, t| s.fresh(t, e), then),
        }
    }

    /// `t := e` for a register `t` that holds 0: a sum, difference or
    /// product is added into it, anything else exclusive-ored.
    fn fresh(&mut self, t: Reg, e: &Expr) -> R {
        match e {
            Expr::Bin(BinOp::Add | BinOp::Sub | BinOp::Mul, ..) => self.add_into(t, e, false),
            _ => self.xor_into(t, e),
        }
    }

    fn with2(&mut self, a: &Expr, b: &Expr, then: impl FnOnce(&mut Self, Reg, Reg) -> R) -> R {
        self.with1(a, |s, ra| s.with1(b, |s, rb| then(s, ra, rb)))
    }

    /// `d ^= k`.
    fn xor_lit(&mut self, d: Reg, k: u32) {
        let (hi, lo) = ((k >> 16) as u16, k as u16);
        if hi != 0 {
            self.push(Op::Rot {
                d,
                left: true,
                sh: 16,
            });
            self.push(Op::Xori(d, hi));
            self.push(Op::Rot {
                d,
                left: false,
                sh: 16,
            });
        }
        if lo != 0 {
            self.push(Op::Xori(d, lo));
        }
    }

    /// `d ^= (u == 0)`, as `d ^= u <ᵤ 1`.
    fn not_into(&mut self, d: Reg, u: Reg) -> R {
        let w = self.temps.alloc()?;
        self.push(Op::Xori(w, 1));
        self.push(Op::Sltux(d, u, w));
        self.push(Op::Xori(w, 1));
        self.temps.free();
        Ok(())
    }

    /// `d ^= e`.
    pub fn xor_into(&mut self, d: Reg, e: &Expr) -> R {
        match e {
            Expr::Lit(k) => self.xor_lit(d, *k),
            Expr::Val(v) => self.push(Op::Xor(d, (self.reg)(*v))),
            Expr::Bin(BinOp::Xor, a, b) => {
                self.xor_into(d, a)?;
                self.xor_into(d, b)?;
            }
            Expr::Bin(op @ (BinOp::And | BinOp::Or | BinOp::Lt), a, b) => {
                let op = *op;
                self.with2(a, b, |s, ra, rb| {
                    s.push(match op {
                        BinOp::And => Op::Andx(d, ra, rb),
                        BinOp::Or => Op::Orx(d, ra, rb),
                        _ => Op::Sltux(d, ra, rb),
                    });
                    Ok(())
                })?;
            }
            Expr::Bin(BinOp::Eq, a, b) => {
                self.with_temp(|s, u| s.xor_diff(u, a, b), |s, u| s.not_into(d, u))?;
            }
            Expr::Bin(BinOp::Add | BinOp::Sub | BinOp::Mul, ..) => {
                self.with_temp(
                    |s, t| s.fresh(t, e),
                    |s, t| {
                        s.push(Op::Xor(d, t));
                        Ok(())
                    },
                )?;
            }
            Expr::Not(a) => self.xor_not(d, a)?,
            Expr::Shift(op, a, k) => {
                if *k < 32 {
                    let (left, sh) = (*op == ShiftOp::Left, *k);
                    self.with1(a, |s, ra| {
                        s.push(Op::Shift { d, a: ra, left, sh });
                        Ok(())
                    })?;
                }
            }
        }
        Ok(())
    }

    /// `u ^= a ^ b` (`u` holds 0, so it becomes `a ^ b`, 0 exactly when
    /// `a == b`).
    fn xor_diff(&mut self, u: Reg, a: &Expr, b: &Expr) -> R {
        self.xor_into(u, a)?;
        self.xor_into(u, b)
    }

    /// `d ^= !a`.
    fn xor_not(&mut self, d: Reg, a: &Expr) -> R {
        let nonzero = |s: &mut Self, u: Reg| {
            s.push(Op::Sltux(d, Reg::ZERO, u));
            Ok(())
        };
        match a {
            Expr::Not(z) => self.with1(z, nonzero),
            Expr::Bin(BinOp::Eq, x, y) => self.with_temp(|s, u| s.xor_diff(u, x, y), nonzero),
            _ => self.with1(a, |s, u| s.not_into(d, u)),
        }
    }

    /// `d += e` (`neg` false) or `d -= e` (`neg` true).
    pub fn add_into(&mut self, d: Reg, e: &Expr, neg: bool) -> R {
        let add = move |s: &mut Self, t: Reg| {
            s.push(match neg {
                true => Op::Sub(d, t),
                false => Op::Add(d, t),
            });
            Ok(())
        };
        match e {
            Expr::Lit(k) => {
                let v = if neg { k.wrapping_neg() } else { *k };
                match imm(v) {
                    Some(0) => {}
                    Some(i) => self.push(Op::Addi(d, i)),
                    None => {
                        let k = *k;
                        self.with_temp(
                            |s, t| {
                                s.xor_lit(t, k);
                                Ok(())
                            },
                            add,
                        )?
                    }
                }
            }
            Expr::Val(v) => add(self, (self.reg)(*v))?,
            Expr::Bin(BinOp::Add, a, b) => {
                self.add_into(d, a, neg)?;
                self.add_into(d, b, neg)?;
            }
            Expr::Bin(BinOp::Sub, a, b) => {
                self.add_into(d, a, neg)?;
                self.add_into(d, b, !neg)?;
            }
            Expr::Bin(BinOp::Mul, a, b) => self.with2(a, b, |s, ra, rb| {
                if neg {
                    s.push(Op::Neg(d));
                }
                s.push(Op::Mac(d, ra, rb));
                if neg {
                    s.push(Op::Neg(d));
                }
                Ok(())
            })?,
            _ => self.with_temp(|s, t| s.xor_into(t, e), add)?,
        }
        Ok(())
    }

    /// Rotate `d` left (`left`) or right by the low 5 bits of `e`.
    pub fn rotate(&mut self, d: Reg, e: &Expr, left: bool) -> R {
        if let Expr::Lit(k) = e {
            if k & 31 != 0 {
                self.push(Op::Rot {
                    d,
                    left,
                    sh: k & 31,
                });
            }
            return Ok(());
        }
        self.with1(e, |s, a| {
            let m = s.temps.alloc()?;
            let c = s.temps.alloc()?;
            for i in 0..5 {
                let bit = 1u16 << i;
                // c = 0 exactly when bit i of the amount is set
                let mark = [Op::Xori(m, bit), Op::Andx(c, a, m), Op::Xor(c, m)];
                s.out.extend(mark);
                s.push(Op::CondRot {
                    c,
                    d,
                    left,
                    sh: u32::from(bit),
                });
                s.out.extend(inverse(&mark));
            }
            s.temps.free();
            s.temps.free();
            Ok(())
        })
    }
}
