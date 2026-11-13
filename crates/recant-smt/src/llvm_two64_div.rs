//! The checker's group of a 64-bit division by a constant (#498,
//! `crate::llvm_two64`): `sdiv i64 a, d` and `srem i64 a, d` for a
//! constant `d` from 3 to `2^31 - 1` that is no power of two (`sdiv` by
//! `2^k` keeps its own group, `crate::llvm_two64_groups`). Stated apart
//! from the lifter's (`recant_lift::two64_div`); `crate::lift_two64_div`
//! proves it.
//!
//! **The group** (all 32-bit, no flags, `v` the value):
//!
//! ```text
//! the magnitude:  v.n = lshr a.hi, 31;  v.s = sub 0, v.n
//!     v.x0 = xor a.lo, v.s;  v.ul = add v.x0, v.n;  v.c0 = icmp ult v.ul, v.n
//!     v.c1 = zext v.c0;  v.x1 = xor a.hi, v.s;  v.uh = add v.x1, v.c1
//! the first k0 = bits(d) - 1 bits:  v.r<k0> = lshr v.uh, 32 - k0
//!     v.s<k0> = shl v.uh, k0
//! each stage k (k0 to 63), r = v.r<k>, s = v.s<k> (v.ul at k = 32):
//!     v.y<k> = fshl r, s, 1;  v.s<k+1> = shl s, 1 (not at k = 31 or 63)
//!     v.g<k> = icmp uge v.y<k>, d;  v.m<k> = sext v.g<k>
//!     v.t<k> = and v.m<k>, d;  v.r<k+1> = sub v.y<k>, v.t<k>
//!     sdiv only: v.q<k+1> = fshl q, v.m<k>, 1 (q = v.q<k>, 0 at k0 and 32)
//! sdiv:  the quotient words v.q32 (high), v.q64 (low), negated when
//!     a < 0:  v.e0 = xor v.q64, v.s;  v.lo = add v.e0, v.n
//!     v.e1 = icmp ult v.lo, v.n;  v.e2 = zext v.e1;  v.e3 = xor v.q32, v.s
//!     v.hi = add v.e3, v.e2
//! srem:  v.e0 = xor v.r64, v.s;  v.lo = add v.e0, v.n
//!     v.e1 = lshr v.lo, 31;  v.hi = sub 0, v.e1
//! ```
//!
//! Each stage is one step of a restoring division of the magnitude
//! `|a|`, from its top bit: the remainder doubles and takes the next bit;
//! when it is `d` or more, `d` is taken away and the quotient's bit is 1.
//! The remainder stays below `d < 2^31`, so `2 r + 1` fits in a word. The
//! first `k0` bits of `|a|` are below `2^k0 <= d`: their quotient bits are
//! 0, and they are the remainder before stage `k0`. LLVM's `sdiv` rounds
//! toward zero and its `srem` has the dividend's sign, so both are the
//! unsigned results negated when `a < 0`.

use crate::llvm_ir::Arg;
use crate::llvm_two64_groups::Grp;

/// The first stage of the restoring division by `d`: `bits(d) - 1`.
pub(crate) fn first(d: u64) -> u64 {
    u64::from(63 - d.leading_zeros())
}

/// Whether `d` is a divisor of this group.
pub(crate) fn divisor(d: u64) -> bool {
    (3..1 << 31).contains(&d) && !d.is_power_of_two()
}

/// One stage `k` of the restoring division by `d` into `g`: the
/// remainder `r` and the bits `s` (the next bit is its top bit) in, the
/// remainder `v.r<k+1>` out; `v.s<k+1>` when `shift`; the quotient word
/// `q` shifted into `v.q<k+1>` when it is `Some`.
pub(crate) fn stage(g: &mut Grp, k: u64, (r, s): (Arg, Arg), q: Option<Arg>, d: u64, shift: bool) {
    let one = || Arg::Int(1);
    let n = |p: &str, i: u64| format!("{p}{i}");
    g.put(
        &n("y", k),
        32,
        crate::llvm_ir::Kind::Intrinsic(
            "fshl".into(),
            vec![(r, None), (s.clone(), None), (one(), None)],
        ),
    );
    if shift {
        g.bin(&n("s", k + 1), "shl", s, one());
    }
    g.icmp(&n("g", k), "uge", g.at(&n("y", k)), Arg::Int(d));
    g.cast(&n("m", k), "sext", 32, 1, g.at(&n("g", k)));
    g.bin(&n("t", k), "and", g.at(&n("m", k)), Arg::Int(d));
    g.bin(&n("r", k + 1), "sub", g.at(&n("y", k)), g.at(&n("t", k)));
    if let Some(q) = q {
        let m = g.at(&n("m", k));
        g.put(
            &n("q", k + 1),
            32,
            crate::llvm_ir::Kind::Intrinsic(
                "fshl".into(),
                vec![(q, None), (m, None), (one(), None)],
            ),
        );
    }
}

/// The group of `sdiv` (`rem` false) or `srem` (`rem` true) of the words
/// `(al, ah)` by `d` into `g`.
pub(crate) fn divide(g: &mut Grp, rem: bool, (al, ah): (Arg, Arg), d: u64) {
    g.bin("n", "lshr", ah.clone(), Arg::Int(31));
    g.bin("s", "sub", Arg::Int(0), g.at("n"));
    g.bin("x0", "xor", al, g.at("s"));
    g.bin("ul", "add", g.at("x0"), g.at("n"));
    g.icmp("c0", "ult", g.at("ul"), g.at("n"));
    g.cast("c1", "zext", 32, 1, g.at("c0"));
    g.bin("x1", "xor", ah, g.at("s"));
    g.bin("uh", "add", g.at("x1"), g.at("c1"));
    let k0 = first(d);
    g.bin(&format!("r{k0}"), "lshr", g.at("uh"), Arg::Int(32 - k0));
    g.bin(&format!("s{k0}"), "shl", g.at("uh"), Arg::Int(k0));
    for k in k0..64 {
        let s = match k {
            32 => g.at("ul"),
            k => g.at(&format!("s{k}")),
        };
        let q = match k {
            _ if rem => None,
            k if k == k0 || k == 32 => Some(Arg::Int(0)),
            k => Some(g.at(&format!("q{k}"))),
        };
        let r = g.at(&format!("r{k}"));
        stage(g, k, (r, s), q, d, k != 31 && k != 63);
    }
    let low = if rem { "r64" } else { "q64" };
    g.bin("e0", "xor", g.at(low), g.at("s"));
    g.bin("lo", "add", g.at("e0"), g.at("n"));
    if rem {
        g.bin("e1", "lshr", g.at("lo"), Arg::Int(31));
        g.bin("hi", "sub", Arg::Int(0), g.at("e1"));
    } else {
        g.icmp("e1", "ult", g.at("lo"), g.at("n"));
        g.cast("e2", "zext", 32, 1, g.at("e1"));
        g.bin("e3", "xor", g.at("q32"), g.at("s"));
        g.bin("hi", "add", g.at("e3"), g.at("e2"));
    }
}

/// The group of `ashr i64 a, 63`, the sign word in both words: `v.t1 =
/// lshr a.hi, 31; v.lo = sub 0, v.t1; v.hi = sub 0, v.t1`.
pub(crate) fn sign(g: &mut Grp, ah: Arg) {
    g.bin("t1", "lshr", ah, Arg::Int(31));
    g.bin("lo", "sub", Arg::Int(0), g.at("t1"));
    g.bin("hi", "sub", Arg::Int(0), g.at("t1"));
}
