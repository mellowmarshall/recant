//! The lifter's group of a 64-bit division by a constant (#498,
//! `crate::two64`): `sdiv i64 a, d` and `srem i64 a, d`, `d` a constant
//! from 3 to `2^31 - 1` that is no power of two (`sdiv` by `2^k` keeps
//! its group in `crate::two64_groups`), and `ashr i64 a, 63`. The real
//! program is `q16::wrap_angle` (`div_euclid` by `2 PI = 411,774`).
//! recant-smt states the group again (`llvm_two64_div`) and proves it.
//!
//! A restoring division of the magnitude `|a|`, one bit per stage, all
//! 32-bit:
//!
//! ```text
//! |a|:  v.n = lshr a.hi, 31;  v.s = sub 0, v.n;  v.x0 = xor a.lo, v.s
//!       v.ul = add v.x0, v.n;  v.c0 = icmp ult v.ul, v.n;  v.c1 = zext v.c0
//!       v.x1 = xor a.hi, v.s;  v.uh = add v.x1, v.c1
//! k0 = bits(d) - 1:  v.r<k0> = lshr v.uh, 32 - k0;  v.s<k0> = shl v.uh, k0
//! stage k = k0..63 (r = v.r<k>, s = v.s<k>, or v.ul at k = 32):
//!       v.y<k> = fshl r, s, 1;  v.s<k+1> = shl s, 1 (not at k = 31, 63)
//!       v.g<k> = icmp uge v.y<k>, d;  v.m<k> = sext v.g<k>
//!       v.t<k> = and v.m<k>, d;  v.r<k+1> = sub v.y<k>, v.t<k>
//!       sdiv: v.q<k+1> = fshl q, v.m<k>, 1 (q = v.q<k>; 0 at k0 and 32)
//! sdiv: v.e0 = xor v.q64, v.s;  v.lo = add v.e0, v.n;  v.e1 = icmp ult v.lo, v.n
//!       v.e2 = zext v.e1;  v.e3 = xor v.q32, v.s;  v.hi = add v.e3, v.e2
//! srem: v.e0 = xor v.r64, v.s;  v.lo = add v.e0, v.n
//!       v.e1 = lshr v.lo, 31;  v.hi = sub 0, v.e1
//! ashr 63:  v.t1 = lshr a.hi, 31;  v.lo = sub 0, v.t1;  v.hi = sub 0, v.t1
//! ```
//!
//! The remainder of each stage is below `d < 2^31`, so `2 r + 1` fits in
//! a word; the first `k0` bits of `|a|` are below `2^k0 <= d`, so their
//! quotient bits are 0. `sdiv` rounds toward zero and `srem` has the
//! dividend's sign: the unsigned results, negated when `a < 0`.

use crate::llvm::{Bin, Inst, Intrinsic, Op, Operand, Pred};
use crate::two64_groups::{G, Wide};

/// Whether `d` divides by this group.
pub(crate) fn divisor(d: u64) -> bool {
    (3..1 << 31).contains(&d) && !d.is_power_of_two()
}

fn fshl(g: &mut G, s: &str, a: Operand, b: Operand) {
    g.push(
        s,
        32,
        32,
        Op::Intrinsic(Intrinsic::Fshl, vec![a, b, Operand::Const(1)]),
    );
}

/// `sdiv` (`rem` false) or `srem` (`rem` true) of `a` by `d`.
pub(crate) fn divide(v: &str, a: &Wide, d: u64, rem: bool) -> Option<Vec<Inst>> {
    let mut g = G::new(v);
    let dc = Operand::Const(d as u32);
    g.bin("n", Bin::Lshr, a.hi(), Operand::Const(31));
    g.bin("s", Bin::Sub, Operand::Const(0), g.l("n"));
    g.bin("x0", Bin::Xor, a.lo(), g.l("s"));
    g.bin("ul", Bin::Add, g.l("x0"), g.l("n"));
    g.cmp("c0", Pred::Ult, g.l("ul"), g.l("n"));
    g.push("c1", 32, 1, Op::Zext(g.l("c0")));
    g.bin("x1", Bin::Xor, a.hi(), g.l("s"));
    g.bin("uh", Bin::Add, g.l("x1"), g.l("c1"));
    let k0 = 63 - d.leading_zeros();
    g.bin(
        &format!("r{k0}"),
        Bin::Lshr,
        g.l("uh"),
        Operand::Const(32 - k0),
    );
    g.bin(&format!("s{k0}"), Bin::Shl, g.l("uh"), Operand::Const(k0));
    for k in k0..64 {
        let s = if k == 32 {
            g.l("ul")
        } else {
            g.l(&format!("s{k}"))
        };
        let r = g.l(&format!("r{k}"));
        fshl(&mut g, &format!("y{k}"), r, s.clone());
        if k != 31 && k != 63 {
            g.bin(&format!("s{}", k + 1), Bin::Shl, s, Operand::Const(1));
        }
        let (y, m) = (g.l(&format!("y{k}")), g.l(&format!("m{k}")));
        g.cmp(&format!("g{k}"), Pred::Uge, y.clone(), dc.clone());
        g.push(&format!("m{k}"), 32, 1, Op::Sext(g.l(&format!("g{k}"))));
        g.bin(&format!("t{k}"), Bin::And, m.clone(), dc.clone());
        g.bin(&format!("r{}", k + 1), Bin::Sub, y, g.l(&format!("t{k}")));
        if !rem {
            let q = match k {
                _ if k == k0 || k == 32 => Operand::Const(0),
                k => g.l(&format!("q{k}")),
            };
            fshl(&mut g, &format!("q{}", k + 1), q, m);
        }
    }
    let low = g.l(if rem { "r64" } else { "q64" });
    g.bin("e0", Bin::Xor, low, g.l("s"));
    g.bin("lo", Bin::Add, g.l("e0"), g.l("n"));
    if rem {
        g.bin("e1", Bin::Lshr, g.l("lo"), Operand::Const(31));
        g.bin("hi", Bin::Sub, Operand::Const(0), g.l("e1"));
    } else {
        g.cmp("e1", Pred::Ult, g.l("lo"), g.l("n"));
        g.push("e2", 32, 1, Op::Zext(g.l("e1")));
        g.bin("e3", Bin::Xor, g.l("q32"), g.l("s"));
        g.bin("hi", Bin::Add, g.l("e3"), g.l("e2"));
    }
    g.done()
}

/// `ashr i64 a, 63`: the sign word in both words.
pub(crate) fn sign(v: &str, a: &Wide) -> Option<Vec<Inst>> {
    let mut g = G::new(v);
    g.bin("t1", Bin::Lshr, a.hi(), Operand::Const(31));
    g.bin("lo", Bin::Sub, Operand::Const(0), g.l("t1"));
    g.bin("hi", Bin::Sub, Operand::Const(0), g.l("t1"));
    g.done()
}
