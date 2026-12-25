use super::Sel;
use super::patterns::{
    Andn, BoolAndLt, disjoint_or, imm, is_bool, is_neg_bool, match_andn, match_bool_and_lt,
    match_bool_mul, match_const_offset, match_eq_zero, match_select, strip_xor_zero,
    unwrap_bool_cond,
};
use crate::op::Op;
use crate::spill::V;
use recant_mir::ir::{BinOp, Expr, FlagOp, MemOp, ShiftOp};

impl Sel<'_> {
    /// If `e` is a direct variable read, its register; `None` when [`Sel::with1`]
    /// allocates a fresh temporary.
    fn var_reg(&self, e: &Expr) -> Option<V> {
        match e {
            Expr::Val(v) => Some((self.reg)(*v)),
            _ => None,
        }
    }

    /// `t := e` for a register `t` that holds 0: a sum, difference or
    /// product is added into it, anything else exclusive-ored. A negation
    /// `0 - b` or constant offset `k + x` / `x + k` / `x - k` (for non-trivial
    /// `x` and `ADDI`-fitting `±k`) is computed into `t` and adjusted in place,
    /// saving a temporary and its uncompute.
    pub(super) fn fresh(&mut self, t: V, e: &Expr) {
        if let Expr::Bin(BinOp::Sub, a, b) = e
            && matches!(a.as_ref(), Expr::Lit(0))
            && !matches!(
                b.as_ref(),
                Expr::Lit(_) | Expr::Val(_) | Expr::Bin(BinOp::Add | BinOp::Sub, ..)
            )
        {
            self.fresh(t, b);
            self.push(Op::Neg(t));
            return;
        }
        if let Some((x, i)) = match_const_offset(e) {
            self.fresh(t, x);
            if i != 0 {
                self.push(Op::Addi(t, i));
            }
            return;
        }
        match e {
            Expr::Bin(BinOp::Add | BinOp::Sub, ..) => self.add_into(t, e, false),
            Expr::Bin(BinOp::Mul, a, b) => {
                if !self.try_bool_mul(t, a, b) {
                    self.add_into(t, e, false);
                }
            }
            _ => self.xor_into(t, e),
        }
    }

    /// Lower `d ^= c * x` (or `d += c * x` when `d` is fresh zero) for a
    /// non-literal boolean factor `c` via `CSWAP` (for `!!`-wrapped non-bool
    /// `c` with distinct operands, or negated-bool `x`) or `NEG` + `ANDX`.
    /// Returns `false` when callers must fall back to `MAC`.
    fn try_bool_mul(&mut self, d: V, a: &Expr, b: &Expr) -> bool {
        let Some((c, sc, x)) = match_bool_mul(a, b) else {
            return false;
        };
        if !is_bool(sc) || is_neg_bool(x) {
            let (rc_v, ra_v) = (self.var_reg(sc), self.var_reg(x));
            if rc_v.is_none() || rc_v != ra_v {
                self.with1(sc, |s, rc| {
                    s.with1(x, |s, ra| {
                        let z = s.alloc();
                        debug_assert!(z != ra && rc != z && rc != ra);
                        s.push(Op::Cswap(z, ra, rc));
                        s.push(Op::Xor(d, z));
                        s.push(Op::Cswap(z, ra, rc));
                        s.free();
                    });
                });
                return true;
            }
        }
        if !is_neg_bool(x) {
            let cond = if is_bool(sc) { sc } else { c };
            self.with_temp(
                |s, m| {
                    s.fresh(m, cond);
                    s.push(Op::Neg(m));
                },
                |s, m| {
                    s.with1(x, |s, rx| s.push(Op::Andx(d, m, rx)));
                },
            );
            return true;
        }
        false
    }

    /// `d ^= e`.
    pub fn xor_into(&mut self, d: V, e: &Expr) {
        match e {
            Expr::Lit(k) => self.xor_lit(d, *k),
            Expr::Val(v) => self.push(Op::Xor(d, (self.reg)(*v))),
            Expr::Bin(BinOp::Xor, a, b) => {
                if let Some((c, x, y)) = match_select(e) {
                    let (sc, sx, sy) = (unwrap_bool_cond(c), strip_xor_zero(x), strip_xor_zero(y));
                    if !matches!(sc, Expr::Lit(_)) && !matches!(sy, Expr::Lit(0)) {
                        let (rc_v, ra_v, rb_v) =
                            (self.var_reg(sc), self.var_reg(sx), self.var_reg(sy));
                        let diff = |u: Option<V>, v: Option<V>| u.is_none() || u != v;
                        if matches!(sx, Expr::Lit(0)) {
                            if diff(rc_v, rb_v) {
                                self.with1(sc, |s, rc| {
                                    s.with1(sy, |s, rb| {
                                        let z = s.alloc();
                                        debug_assert!(z != rb && rc != z && rc != rb);
                                        s.push(Op::Cswap(z, rb, rc));
                                        s.push(Op::Xor(d, rb));
                                        s.push(Op::Cswap(z, rb, rc));
                                        s.free();
                                    });
                                });
                                return;
                            }
                        } else if diff(ra_v, rb_v) && diff(rc_v, ra_v) && diff(rc_v, rb_v) {
                            self.with1(sc, |s, rc| {
                                s.with2(sx, sy, |s, ra, rb| {
                                    debug_assert!(ra != rb && rc != ra && rc != rb);
                                    s.push(Op::Cswap(ra, rb, rc));
                                    s.push(Op::Xor(d, rb));
                                    s.push(Op::Cswap(ra, rb, rc));
                                });
                            });
                            return;
                        }
                    }
                }
                self.xor_into(d, a);
                self.xor_into(d, b);
            }
            Expr::Bin(BinOp::And, a, b) => match match_bool_and_lt(a, b) {
                Some(BoolAndLt::Direct(x, bool_s)) => {
                    self.with2(x, bool_s, |s, rx, rb| s.push(Op::Sltux(d, rx, rb)));
                }
                Some(BoolAndLt::Eq(u, v, bool_s)) => {
                    self.with_temp(
                        |s, t| s.zero_diff(t, u, v),
                        |s, t| s.with1(bool_s, |s, rb| s.push(Op::Sltux(d, t, rb))),
                    );
                }
                None => match match_andn(a, b) {
                    Some(Andn::One(other, y)) => self.with2(other, y, |s, ra, ry| {
                        s.push(Op::Xor(d, ra));
                        s.push(Op::Andx(d, ra, ry));
                    }),
                    Some(Andn::Both(x, y)) => self.with2(x, y, |s, rx, ry| {
                        s.push(Op::Xor(d, rx));
                        s.xor_lit(d, u32::MAX);
                        s.push(Op::Xor(d, ry));
                        s.push(Op::Andx(d, rx, ry));
                    }),
                    None => self.with2(a, b, |s, ra, rb| s.push(Op::Andx(d, ra, rb))),
                },
            },
            Expr::Bin(BinOp::Or, a, b) if disjoint_or(a, b) => {
                self.xor_into(d, a);
                self.xor_into(d, b);
            }
            Expr::Bin(op @ (BinOp::Or | BinOp::Lt), a, b) => {
                let op = *op;
                self.with2(a, b, |s, ra, rb| {
                    s.push(match op {
                        BinOp::Or => Op::Orx(d, ra, rb),
                        _ => Op::Sltux(d, ra, rb),
                    });
                });
            }
            Expr::Bin(BinOp::Eq, a, b) => match match_eq_zero(a, b) {
                Some(other) => self.with1(other, |s, u| s.not_into(d, u)),
                None => self.with_temp(|s, u| s.zero_diff(u, a, b), |s, u| s.not_into(d, u)),
            },
            Expr::Bin(BinOp::Mul, a, b) => {
                if !self.try_bool_mul(d, a, b) {
                    self.with_temp(
                        |s, t| s.add_into(t, e, false),
                        |s, t| {
                            s.push(Op::Xor(d, t));
                        },
                    );
                }
            }
            Expr::Bin(BinOp::Add | BinOp::Sub, ..) => {
                self.with_temp(
                    |s, t| s.fresh(t, e),
                    |s, t| {
                        s.push(Op::Xor(d, t));
                    },
                );
            }
            Expr::Bin(op, a, b) => self.with2(a, b, |s, a, b| {
                if op.is_shift() {
                    s.variable_shift(d, *op, a, b);
                } else {
                    s.divide(d, *op, a, b);
                }
            }),
            Expr::Not(a) => self.xor_not(d, a),
            Expr::Wide(lane, args) => self.wide(d, *lane, args),
            Expr::Shift(op, a, k) => {
                if *k < 32 {
                    let (left, sh) = (*op == ShiftOp::Left, *k);
                    self.with1(a, |s, ra| {
                        s.push(Op::Shift { d, a: ra, left, sh });
                    });
                } else if a.can_assert() {
                    self.with1(a, |_, _| ());
                }
            }
        }
    }

    /// `u ^= a ^ b` (`u` holds 0, so it becomes `a ^ b`, 0 exactly when
    /// `a == b`).
    fn xor_diff(&mut self, u: V, a: &Expr, b: &Expr) {
        self.xor_into(u, a);
        self.xor_into(u, b)
    }

    /// Populate fresh zero temp `u` with a value that is 0 iff `a == b`.
    /// When one side is a non-zero high-half literal `k` and the other is
    /// non-literal, computes `ROTL(other ^ lo, 16) ^ hi`, saving `ROTR u, 16`
    /// and its inverse since rotation preserves zero.
    fn zero_diff(&mut self, u: V, a: &Expr, b: &Expr) {
        match (strip_xor_zero(a), strip_xor_zero(b)) {
            (Expr::Lit(k1), Expr::Lit(k2)) => self.xor_lit(u, k1 ^ k2),
            (Expr::Lit(k), other) | (other, Expr::Lit(k)) if *k >> 16 != 0 => {
                let (hi, lo) = ((*k >> 16) as u16, *k as u16);
                self.xor_into(u, other);
                if lo != 0 {
                    self.push(Op::Xori(u, lo));
                }
                self.push(Op::Rot {
                    d: u,
                    left: true,
                    sh: 16,
                });
                self.push(Op::Xori(u, hi));
            }
            _ => self.xor_diff(u, a, b),
        }
    }

    /// `d ^= !a`.
    fn xor_not(&mut self, d: V, a: &Expr) {
        let nonzero = |s: &mut Self, u: V| {
            s.push(Op::Sltux(d, V::Zero, u));
        };
        match a {
            Expr::Not(z) => match unwrap_bool_cond(z) {
                u if is_bool(u) => self.xor_into(d, u),
                u => self.with1(u, nonzero),
            },
            Expr::Bin(BinOp::Eq, x, y) if is_bool(x) && is_bool(y) => self.xor_diff(d, x, y),
            Expr::Bin(BinOp::Eq, x, y) => match match_eq_zero(x, y) {
                Some(other) => self.with1(other, nonzero),
                None => self.with_temp(|s, u| s.zero_diff(u, x, y), nonzero),
            },
            _ => self.with1(a, |s, u| s.not_into(d, u)),
        }
    }

    /// `d += e` (`neg` false) or `d -= e` (`neg` true).
    pub fn add_into(&mut self, d: V, e: &Expr, neg: bool) {
        let add = move |s: &mut Self, t: V| {
            s.push(match neg {
                true => Op::Sub(d, t),
                false => Op::Add(d, t),
            });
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
                            },
                            add,
                        )
                    }
                }
            }
            Expr::Val(v) => add(self, (self.reg)(*v)),
            Expr::Bin(BinOp::Add, a, b) => {
                self.add_into(d, a, neg);
                self.add_into(d, b, neg);
            }
            Expr::Bin(BinOp::Sub, a, b) => {
                self.add_into(d, a, neg);
                self.add_into(d, b, !neg);
            }
            Expr::Bin(BinOp::Mul, a, b) => self.with2(a, b, |s, ra, rb| {
                if neg {
                    s.push(Op::Neg(d));
                }
                s.push(Op::Mac(d, ra, rb));
                if neg {
                    s.push(Op::Neg(d));
                }
            }),
            _ => self.with_temp(|s, t| s.xor_into(t, e), add),
        }
    }

    /// `d <=> m[e]` or `d ^= m[e]` (`op`), behind the bounds guard against
    /// `msize` unless `guard` is `None` (the address is proven below it).
    pub fn mem(&mut self, op: MemOp, d: V, e: &Expr, guard: Option<u16>) {
        self.with1(e, |s, a| match guard {
            Some(k) => {
                let t = s.alloc();
                let m = s.alloc();
                s.push(Op::Guarded { op, d, a, t, m, k });
                s.free();
                s.free();
            }
            None => s.push(match op {
                MemOp::Exch => Op::Exch(d, a),
                MemOp::Xor => Op::Mxor(d, a),
            }),
        })
    }

    /// The `Flag` instruction `op` on `d` (a burn's second `BURN` on a
    /// zero temporary).
    pub fn flag(&mut self, op: FlagOp, d: V) {
        let w = match op {
            FlagOp::Burn => self.alloc(),
            _ => V::Zero,
        };
        self.push(Op::Flag(op, d, w));
        if op == FlagOp::Burn {
            self.free();
        }
    }
}
