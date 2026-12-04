//! The groups of the two-word `i64` form (#496, `crate::two64`): each
//! 64-bit instruction as 32-bit instructions on its words, `v.lo` (bits 0
//! to 31) and `v.hi` (bits 32 to 63) of its value `v`, through values
//! `v.t1`, `v.t2`, ... of the group (`a.lo` of a constant is its low 32
//! bits). recant-smt states each group again (`llvm_two64_groups`) and
//! proves it against its 64-bit reading. All 32-bit, no flags:
//!
//! ```text
//! add:   v.lo = add a.lo, b.lo;  v.t1 = icmp ult v.lo, a.lo;  v.t2 = zext v.t1
//!        v.t3 = add a.hi, b.hi;  v.hi = add v.t3, v.t2
//! sub (#536):  v.lo = sub a.lo, b.lo;  v.t1 = icmp ult a.lo, b.lo;  v.t2 = zext v.t1
//!        v.t3 = sub a.hi, b.hi;  v.hi = sub v.t3, v.t2
//! ashr k (1..=31):  v.t1 = lshr a.lo, k;  v.t2 = shl a.hi, 32 - k
//!        v.lo = or v.t1, v.t2;  v.hi = ashr a.hi, k
//! ashr 63, sdiv and srem by d (3 to 2^31 - 1, no power of two): #498,
//!        `crate::two64_div`
//! smax (smin: slt, ult):  v.t1 = icmp sgt a.hi, b.hi;  v.t2 = icmp eq a.hi, b.hi
//!        v.t3 = icmp ugt a.lo, b.lo;  v.t4 = and v.t2, v.t3;  v.t5 = or v.t1, v.t4
//!        v.lo = select v.t5, a.lo, b.lo;  v.hi = select v.t5, a.hi, b.hi
//! or (#1011):  v.lo = or a.lo, b.lo;  v.hi = or a.hi, b.hi
//! sext i32 a:  v.lo = freeze a;  v.t1 = lshr a, 31;  v.hi = sub 0, v.t1
//! mul:   the 16-bit halves of a.lo and b.lo and their four products
//!        (t1..t8), the low word (t9..t15, lo), the high word of the
//!        unsigned product of the low words (t16..t21), plus a.hi * b.lo
//!        and a.lo * b.hi (t22..t24, hi): [`mul`]
//! sdiv 2^k (1..=31):  v.t1 = ashr a.hi, 31;  v.t2 = lshr v.t1, 32 - k
//!        the 64-bit sum a + v.t2 (t3..t6), shifted right by k (t7, t8, lo, hi)
//! select c:  v.t1 = zext c;  v.t2 = sub 0, v.t1;  v.t3 = xor a.lo, b.lo
//!        v.t4 = and v.t2, v.t3;  v.lo = xor v.t4, b.lo;  t5, t6, hi the same on the high words
//! icmp sgt (an i1 `v`):  v.t1 = icmp sgt a.hi, b.hi;  v.t2 = icmp eq a.hi, b.hi
//!        v.t3 = icmp ugt a.lo, b.lo;  v.t4 = and v.t2, v.t3;  v = or v.t1, v.t4
//! icmp ugt (#1229): as icmp sgt, with v.t1 = icmp ugt a.hi, b.hi
//! zext i32 a (#1229):  v.lo = freeze a;  v.hi = freeze 0
//! trunc to iK:  v = trunc a.lo to iK (K < 32), v = freeze a.lo (K = 32)
//! ```

use crate::llvm::{Bin, Inst, Intrinsic, Op, Operand, Pred};

/// A 64-bit operand.
pub(crate) enum Wide {
    /// A value of the form, `%name`.
    Local(String),
    /// A constant (two's complement).
    Const(u64),
}

impl Wide {
    pub(crate) fn lo(&self) -> Operand {
        match self {
            Wide::Local(n) => Operand::Local(format!("{n}.lo")),
            Wide::Const(k) => Operand::Const(*k as u32),
        }
    }

    pub(crate) fn hi(&self) -> Operand {
        match self {
            Wide::Local(n) => Operand::Local(format!("{n}.hi")),
            Wide::Const(k) => Operand::Const((*k >> 32) as u32),
        }
    }
}

/// A group's values: `v.<s>`, and its instructions.
pub(crate) struct G {
    v: String,
    out: Vec<Inst>,
}

impl G {
    pub(crate) fn new(v: &str) -> G {
        G {
            v: v.to_string(),
            out: Vec::new(),
        }
    }

    pub(crate) fn n(&self, s: &str) -> String {
        format!("{}.{s}", self.v)
    }

    pub(crate) fn l(&self, s: &str) -> Operand {
        Operand::Local(self.n(s))
    }

    pub(crate) fn push(&mut self, s: &str, width: u32, arg_width: u32, op: Op) {
        let name = match s {
            "" => self.v.clone(),
            s => self.n(s),
        };
        self.out.push(Inst {
            name,
            width,
            arg_width,
            op,
            line: 0,
        });
    }

    pub(crate) fn bin(&mut self, s: &str, b: Bin, x: Operand, y: Operand) {
        self.push(s, 32, 32, Op::Bin(b, x, y));
    }

    pub(crate) fn cmp(&mut self, s: &str, p: Pred, x: Operand, y: Operand) {
        self.push(s, 1, 32, Op::Icmp(p, x, y));
    }

    /// `lo, hi = (x, y)` shifted right by `k` (`1..=31`) into `lo`/`hi`
    /// through `t`, `u` (`hi` arithmetic).
    fn shr(&mut self, (t, u): (&str, &str), x: Operand, y: Operand, k: u32) {
        self.bin(t, Bin::Lshr, x, Operand::Const(k));
        self.bin(u, Bin::Shl, y.clone(), Operand::Const(32 - k));
        let (t, u) = (self.l(t), self.l(u));
        self.bin("lo", Bin::Or, t, u);
        self.bin("hi", Bin::Ashr, y, Operand::Const(k));
    }

    pub(crate) fn done(self) -> Option<Vec<Inst>> {
        Some(self.out)
    }
}

const HALF: Operand = Operand::Const(0xffff);
const SIXTEEN: Operand = Operand::Const(16);

/// `add i64 a, b`.
pub(crate) fn add(v: &str, a: &Wide, b: &Wide) -> Option<Vec<Inst>> {
    let mut g = G::new(v);
    g.bin("lo", Bin::Add, a.lo(), b.lo());
    g.cmp("t1", Pred::Ult, g.l("lo"), a.lo());
    g.push("t2", 32, 1, Op::Zext(g.l("t1")));
    g.bin("t3", Bin::Add, a.hi(), b.hi());
    g.bin("hi", Bin::Add, g.l("t3"), g.l("t2"));
    g.done()
}

/// `sub i64 a, b`: the low words' difference, its borrow (`a.lo < b.lo`,
/// unsigned), the high words' difference less the borrow.
pub(crate) fn sub(v: &str, a: &Wide, b: &Wide) -> Option<Vec<Inst>> {
    let mut g = G::new(v);
    g.bin("lo", Bin::Sub, a.lo(), b.lo());
    g.cmp("t1", Pred::Ult, a.lo(), b.lo());
    g.push("t2", 32, 1, Op::Zext(g.l("t1")));
    g.bin("t3", Bin::Sub, a.hi(), b.hi());
    g.bin("hi", Bin::Sub, g.l("t3"), g.l("t2"));
    g.done()
}

/// `and i64 a, b`.
pub(crate) fn and(v: &str, a: &Wide, b: &Wide) -> Option<Vec<Inst>> {
    let mut g = G::new(v);
    g.bin("lo", Bin::And, a.lo(), b.lo());
    g.bin("hi", Bin::And, a.hi(), b.hi());
    g.done()
}

/// `or i64 a, b` (#1011; `disjoint` only adds poison).
pub(crate) fn or(v: &str, a: &Wide, b: &Wide) -> Option<Vec<Inst>> {
    let mut g = G::new(v);
    g.bin("lo", Bin::Or, a.lo(), b.lo());
    g.bin("hi", Bin::Or, a.hi(), b.hi());
    g.done()
}

/// `shl i64 a, k` for `1 <= k <= 31`.
pub(crate) fn shl(v: &str, a: &Wide, k: u32) -> Option<Vec<Inst>> {
    let mut g = G::new(v);
    g.bin("lo", Bin::Shl, a.lo(), Operand::Const(k));
    g.bin("t1", Bin::Shl, a.hi(), Operand::Const(k));
    g.bin("t2", Bin::Lshr, a.lo(), Operand::Const(32 - k));
    g.bin("hi", Bin::Or, g.l("t1"), g.l("t2"));
    g.done()
}

pub(crate) fn shl_by_word(v: &str, a: &Wide, n: Operand) -> Option<Vec<Inst>> {
    let mut g = G::new(v);
    g.bin("t1", Bin::And, n.clone(), Operand::Const(31));
    for (name, word) in [("t2", Operand::Const(1)), ("t3", a.lo()), ("t4", a.hi())] {
        g.push(
            name,
            32,
            32,
            Op::Intrinsic(Intrinsic::Fshl, vec![word.clone(), word, g.l("t1")]),
        );
    }
    g.bin("t5", Bin::Sub, Operand::Const(0), g.l("t2"));
    g.bin("t6", Bin::And, g.l("t3"), g.l("t5"));
    g.bin("t7", Bin::Xor, g.l("t3"), g.l("t4"));
    g.bin("t8", Bin::And, g.l("t7"), g.l("t5"));
    g.bin("t9", Bin::Xor, g.l("t8"), g.l("t3"));
    g.cmp("t10", Pred::Ult, n, Operand::Const(32));
    g.push(
        "lo",
        32,
        32,
        Op::Select(g.l("t10"), g.l("t6"), Operand::Const(0)),
    );
    g.push("hi", 32, 32, Op::Select(g.l("t10"), g.l("t9"), g.l("t6")));
    g.done()
}

/// `lshr i64 a, k` for `1 <= k <= 31`.
pub(crate) fn lshr(v: &str, a: &Wide, k: u32) -> Option<Vec<Inst>> {
    let mut g = G::new(v);
    g.bin("t1", Bin::Lshr, a.lo(), Operand::Const(k));
    g.bin("t2", Bin::Shl, a.hi(), Operand::Const(32 - k));
    g.bin("lo", Bin::Or, g.l("t1"), g.l("t2"));
    g.bin("hi", Bin::Lshr, a.hi(), Operand::Const(k));
    g.done()
}

/// `freeze i64 a` (and `ashr i64 a, 0`): both words frozen.
pub(crate) fn freeze(v: &str, a: &Wide) -> Option<Vec<Inst>> {
    let mut g = G::new(v);
    g.push("lo", 32, 32, Op::Freeze(a.lo()));
    g.push("hi", 32, 32, Op::Freeze(a.hi()));
    g.done()
}

/// `llvm.abs.i64(a, flag)`: two's-complement magnitude (`(a ^ sign) + (a < 0)`).
pub(crate) fn abs(v: &str, a: &Wide) -> Option<Vec<Inst>> {
    let mut g = G::new(v);
    g.bin("t1", Bin::Lshr, a.hi(), Operand::Const(31));
    g.bin("t2", Bin::Sub, Operand::Const(0), g.l("t1"));
    g.bin("t3", Bin::Xor, a.lo(), g.l("t2"));
    g.bin("lo", Bin::Add, g.l("t3"), g.l("t1"));
    g.cmp("t4", Pred::Ult, g.l("lo"), g.l("t1"));
    g.push("t5", 32, 1, Op::Zext(g.l("t4")));
    g.bin("t6", Bin::Xor, a.hi(), g.l("t2"));
    g.bin("hi", Bin::Add, g.l("t6"), g.l("t5"));
    g.done()
}

/// `ashr i64 a, k` for `1 <= k <= 31`.
pub(crate) fn ashr(v: &str, a: &Wide, k: u32) -> Option<Vec<Inst>> {
    let mut g = G::new(v);
    g.shr(("t1", "t2"), a.lo(), a.hi(), k);
    g.done()
}

/// `smax` (`smin`) of `a` and `b`.
pub(crate) fn minmax(v: &str, f: Intrinsic, a: &Wide, b: &Wide) -> Option<Vec<Inst>> {
    let (high, low) = match f {
        Intrinsic::Smax => (Pred::Sgt, Pred::Ugt),
        _ => (Pred::Slt, Pred::Ult),
    };
    let mut g = G::new(v);
    g.cmp("t1", high, a.hi(), b.hi());
    g.cmp("t2", Pred::Eq, a.hi(), b.hi());
    g.cmp("t3", low, a.lo(), b.lo());
    g.push("t4", 1, 1, Op::Bin(Bin::And, g.l("t2"), g.l("t3")));
    g.push("t5", 1, 1, Op::Bin(Bin::Or, g.l("t1"), g.l("t4")));
    g.push("lo", 32, 32, Op::Select(g.l("t5"), a.lo(), b.lo()));
    g.push("hi", 32, 32, Op::Select(g.l("t5"), a.hi(), b.hi()));
    g.done()
}

/// `zext iW a to i64` (`W` 16, or 8 #1017): `lo = zext iW a to i32`,
/// `hi = 0`.
pub(crate) fn zext(v: &str, a: Operand, w: u32) -> Option<Vec<Inst>> {
    let mut g = G::new(v);
    g.push("lo", 32, w, Op::Zext(a));
    g.push("hi", 32, 32, Op::Freeze(Operand::Const(0)));
    g.done()
}

/// `zext i32 a to i64` (#1229; `nneg` only adds poison): `lo = freeze a`,
/// `hi = 0`.
pub(crate) fn zext32(v: &str, a: Operand) -> Option<Vec<Inst>> {
    let mut g = G::new(v);
    g.push("lo", 32, 32, Op::Freeze(a));
    g.push("hi", 32, 32, Op::Freeze(Operand::Const(0)));
    g.done()
}

/// `sext iW a to i64`: `lo = sext iW a to i32`, `hi = 0 - (lo >> 31)`.
pub(crate) fn sext_narrow(v: &str, a: Operand, width: u32) -> Option<Vec<Inst>> {
    let mut g = G::new(v);
    g.push("lo", 32, width, Op::Sext(a));
    g.bin("t1", Bin::Lshr, g.l("lo"), Operand::Const(31));
    g.bin("hi", Bin::Sub, Operand::Const(0), g.l("t1"));
    g.done()
}

/// `sext i32 a to i64`: the high word is `0 - (a >> 31)`, the term the
/// reading and the lifted program both write (an `ashr` is a different
/// circuit in each, and the sign word feeds the product's cross terms).
pub(crate) fn sext(v: &str, a: Operand) -> Option<Vec<Inst>> {
    let mut g = G::new(v);
    g.push("lo", 32, 32, Op::Freeze(a.clone()));
    g.bin("t1", Bin::Lshr, a, Operand::Const(31));
    g.bin("hi", Bin::Sub, Operand::Const(0), g.l("t1"));
    g.done()
}

/// `mul i64 a, b`: the low 64 bits of the product are the 64-bit product
/// of the low words, `p = a.lo * b.lo` (from the products of their
/// 16-bit halves, each below `2^32`), plus `(a.hi * b.lo + a.lo * b.hi)
/// << 32`. Constant operands specialize cleanly (#672): `0` and `1` freeze
/// directly, `2..=0xffff` uses a 12-instruction 3-multiply form (since
/// `(a0*k >> 16) + a1*k <= 0xfffe_ffff < 2^32`), and larger constants plug
/// their halfwords directly as literals.
pub(crate) fn mul(v: &str, a: &Wide, b: &Wide) -> Option<Vec<Inst>> {
    let mut g = G::new(v);
    if let (Wide::Const(x), Wide::Const(y)) = (a, b) {
        let p = x.wrapping_mul(*y);
        g.push("lo", 32, 32, Op::Freeze(Operand::Const(p as u32)));
        g.push("hi", 32, 32, Op::Freeze(Operand::Const((p >> 32) as u32)));
        return g.done();
    }
    let (var, konst) = match (a, b) {
        (Wide::Const(k), x) | (x, Wide::Const(k)) => (x, Some(*k)),
        _ => (a, None),
    };
    if let Some(k) = konst {
        if k == 0 {
            g.push("lo", 32, 32, Op::Freeze(Operand::Const(0)));
            g.push("hi", 32, 32, Op::Freeze(Operand::Const(0)));
            return g.done();
        }
        if k == 1 {
            g.push("lo", 32, 32, Op::Freeze(var.lo()));
            g.push("hi", 32, 32, Op::Freeze(var.hi()));
            return g.done();
        }
        if k <= 0xffff {
            let c = Operand::Const(k as u32);
            g.bin("t1", Bin::And, var.lo(), HALF);
            g.bin("t2", Bin::Lshr, var.lo(), SIXTEEN);
            g.bin("t3", Bin::Mul, g.l("t1"), c.clone());
            g.bin("t4", Bin::Mul, g.l("t2"), c.clone());
            g.bin("t5", Bin::Lshr, g.l("t3"), SIXTEEN);
            g.bin("t6", Bin::Add, g.l("t4"), g.l("t5"));
            g.bin("t7", Bin::Shl, g.l("t6"), SIXTEEN);
            g.bin("t8", Bin::And, g.l("t3"), HALF);
            g.bin("lo", Bin::Or, g.l("t7"), g.l("t8"));
            g.bin("t9", Bin::Lshr, g.l("t6"), SIXTEEN);
            g.bin("t10", Bin::Mul, var.hi(), c);
            g.bin("hi", Bin::Add, g.l("t9"), g.l("t10"));
            return g.done();
        }
        let klo = k as u32;
        let khi = (k >> 32) as u32;
        let b0 = Operand::Const(klo & 0xffff);
        let b1 = Operand::Const(klo >> 16);
        g.bin("t1", Bin::And, var.lo(), HALF);
        g.bin("t2", Bin::Lshr, var.lo(), SIXTEEN);
        g.bin("t5", Bin::Mul, g.l("t1"), b0.clone());
        g.bin("t6", Bin::Mul, g.l("t1"), b1.clone());
        g.bin("t7", Bin::Mul, g.l("t2"), b0);
        g.bin("t8", Bin::Mul, g.l("t2"), b1);
        g.bin("t9", Bin::Lshr, g.l("t5"), SIXTEEN);
        g.bin("t10", Bin::And, g.l("t6"), HALF);
        g.bin("t11", Bin::And, g.l("t7"), HALF);
        g.bin("t12", Bin::Add, g.l("t9"), g.l("t10"));
        g.bin("t13", Bin::Add, g.l("t12"), g.l("t11"));
        g.bin("t14", Bin::Shl, g.l("t13"), SIXTEEN);
        g.bin("t15", Bin::And, g.l("t5"), HALF);
        g.bin("lo", Bin::Or, g.l("t14"), g.l("t15"));
        g.bin("t16", Bin::Lshr, g.l("t6"), SIXTEEN);
        g.bin("t17", Bin::Lshr, g.l("t7"), SIXTEEN);
        g.bin("t18", Bin::Lshr, g.l("t13"), SIXTEEN);
        g.bin("t19", Bin::Add, g.l("t8"), g.l("t16"));
        g.bin("t20", Bin::Add, g.l("t19"), g.l("t17"));
        g.bin("t21", Bin::Add, g.l("t20"), g.l("t18"));
        g.bin("t22", Bin::Mul, var.hi(), Operand::Const(klo));
        if khi == 0 {
            g.bin("hi", Bin::Add, g.l("t21"), g.l("t22"));
        } else {
            g.bin("t23", Bin::Mul, var.lo(), Operand::Const(khi));
            g.bin("t24", Bin::Add, g.l("t21"), g.l("t22"));
            g.bin("hi", Bin::Add, g.l("t24"), g.l("t23"));
        }
        return g.done();
    }
    g.bin("t1", Bin::And, a.lo(), HALF);
    g.bin("t2", Bin::Lshr, a.lo(), SIXTEEN);
    g.bin("t3", Bin::And, b.lo(), HALF);
    g.bin("t4", Bin::Lshr, b.lo(), SIXTEEN);
    for (t, x, y) in [
        ("t5", "t1", "t3"),
        ("t6", "t1", "t4"),
        ("t7", "t2", "t3"),
        ("t8", "t2", "t4"),
    ] {
        g.bin(t, Bin::Mul, g.l(x), g.l(y));
    }
    // the middle 16-bit column: p00 >> 16, plus the low halves of p01, p10
    g.bin("t9", Bin::Lshr, g.l("t5"), SIXTEEN);
    g.bin("t10", Bin::And, g.l("t6"), HALF);
    g.bin("t11", Bin::And, g.l("t7"), HALF);
    g.bin("t12", Bin::Add, g.l("t9"), g.l("t10"));
    g.bin("t13", Bin::Add, g.l("t12"), g.l("t11"));
    g.bin("t14", Bin::Shl, g.l("t13"), SIXTEEN);
    g.bin("t15", Bin::And, g.l("t5"), HALF);
    g.bin("lo", Bin::Or, g.l("t14"), g.l("t15"));
    // the high word of p: p11, the high halves of p01, p10, the column's carry
    g.bin("t16", Bin::Lshr, g.l("t6"), SIXTEEN);
    g.bin("t17", Bin::Lshr, g.l("t7"), SIXTEEN);
    g.bin("t18", Bin::Lshr, g.l("t13"), SIXTEEN);
    g.bin("t19", Bin::Add, g.l("t8"), g.l("t16"));
    g.bin("t20", Bin::Add, g.l("t19"), g.l("t17"));
    g.bin("t21", Bin::Add, g.l("t20"), g.l("t18"));
    g.bin("t22", Bin::Mul, a.hi(), b.lo());
    g.bin("t23", Bin::Mul, a.lo(), b.hi());
    g.bin("t24", Bin::Add, g.l("t21"), g.l("t22"));
    g.bin("hi", Bin::Add, g.l("t24"), g.l("t23"));
    g.done()
}

/// `sdiv i64 a, 2^k` for `1 <= k <= 31`: `(a + (a < 0 ? 2^k - 1 : 0))
/// >> k`, arithmetic (rounding toward zero).
pub(crate) fn sdiv(v: &str, a: &Wide, k: u32) -> Option<Vec<Inst>> {
    let mut g = G::new(v);
    g.bin("t1", Bin::Ashr, a.hi(), Operand::Const(31));
    g.bin("t2", Bin::Lshr, g.l("t1"), Operand::Const(32 - k));
    g.bin("t3", Bin::Add, a.lo(), g.l("t2"));
    g.cmp("t4", Pred::Ult, g.l("t3"), a.lo());
    g.push("t5", 32, 1, Op::Zext(g.l("t4")));
    g.bin("t6", Bin::Add, a.hi(), g.l("t5"));
    g.shr(("t7", "t8"), g.l("t3"), g.l("t6"), k);
    g.done()
}

/// `select i1 c, i64 a, i64 b` of two constants (the reader refuses an arm
/// that is a value: the mask is poison when an arm is) as a mask,
/// `b ^ ((0 - zext c) & (a ^ b))` per word: no product (the rule table's `select` multiplies by the
/// condition, which the certificates' abstract form leaves unread).
pub(crate) fn select(v: &str, c: Operand, a: &Wide, b: &Wide) -> Option<Vec<Inst>> {
    let mut g = G::new(v);
    g.push("t1", 32, 1, Op::Zext(c));
    g.bin("t2", Bin::Sub, Operand::Const(0), g.l("t1"));
    for (x, y, w, (t, u)) in [
        (a.lo(), b.lo(), "lo", ("t3", "t4")),
        (a.hi(), b.hi(), "hi", ("t5", "t6")),
    ] {
        g.bin(t, Bin::Xor, x, y.clone());
        g.bin(u, Bin::And, g.l("t2"), g.l(t));
        g.bin(w, Bin::Xor, g.l(u), y);
    }
    g.done()
}

/// `select i1 c, i64 a, i64 b` with non-constant arms: `Op::Select` per word
/// so an unchosen arm's poison is ignored, matching LLVM `select`.
pub(crate) fn select_val(v: &str, c: Operand, a: &Wide, b: &Wide) -> Option<Vec<Inst>> {
    let mut g = G::new(v);
    g.push("lo", 32, 32, Op::Select(c.clone(), a.lo(), b.lo()));
    g.push("hi", 32, 32, Op::Select(c, a.hi(), b.hi()));
    g.done()
}

/// `icmp sgt i64 a, b` (`(Sgt, Ugt)`), `icmp slt i64 a, b` (`(Slt, Ult)`)
/// or `icmp ugt i64 a, b` (`(Ugt, Ugt)`).
fn word_cmp(v: &str, (high, low): (Pred, Pred), a: &Wide, b: &Wide) -> Option<Vec<Inst>> {
    let mut g = G::new(v);
    g.cmp("t1", high, a.hi(), b.hi());
    g.cmp("t2", Pred::Eq, a.hi(), b.hi());
    g.cmp("t3", low, a.lo(), b.lo());
    g.push("t4", 1, 1, Op::Bin(Bin::And, g.l("t2"), g.l("t3")));
    g.push("", 1, 1, Op::Bin(Bin::Or, g.l("t1"), g.l("t4")));
    g.done()
}

/// `icmp ugt i64 a, b` (#1229), an `i1` named `v`: the high words
/// greater, or equal and the low words greater, both unsigned.
pub(crate) fn ugt(v: &str, a: &Wide, b: &Wide) -> Option<Vec<Inst>> {
    word_cmp(v, (Pred::Ugt, Pred::Ugt), a, b)
}

/// `icmp sgt i64 a, b`, an `i1` named `v`.
pub(crate) fn sgt(v: &str, a: &Wide, b: &Wide) -> Option<Vec<Inst>> {
    word_cmp(v, (Pred::Sgt, Pred::Ugt), a, b)
}

/// `icmp slt i64 a, b`, an `i1` named `v`.
pub(crate) fn slt(v: &str, a: &Wide, b: &Wide) -> Option<Vec<Inst>> {
    word_cmp(v, (Pred::Slt, Pred::Ult), a, b)
}

/// `trunc i64 a to iK`: `None` above 32 bits.
pub(crate) fn trunc(v: &str, k: u32, a: &Wide) -> Option<Vec<Inst>> {
    let mut g = G::new(v);
    match k {
        32 => g.push("", 32, 32, Op::Freeze(a.lo())),
        1..32 => g.push("", k, 32, Op::Trunc(a.lo())),
        _ => return None,
    }
    g.done()
}
