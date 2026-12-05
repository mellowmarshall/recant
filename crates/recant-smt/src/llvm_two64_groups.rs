//! The groups of the checker's two-word reading (#496, `crate::llvm_two64`),
//! stated apart from the lifter's (`recant_lift::two64_groups`): each
//! 64-bit instruction of the form as 32-bit instructions on its words
//! `v.lo`, `v.hi`, through the group's values `v.t1`, `v.t2`, .... The
//! words of a constant are its low and high 32 bits. No flags.
//!
//! - `add`: the low words' sum, its carry (`icmp ult` of the sum and
//!   `a.lo`, `zext`), the high words' sum plus the carry.
//! - `sub` (#536): the low words' difference, the borrow (`icmp ult` of
//!   `a.lo` and `b.lo`, `zext`), the high words' difference less the
//!   borrow.
//! - `ashr k` (`1..=31`): `lo = (a.lo >> k) | (a.hi << (32 - k))`, `hi =
//!   a.hi >>s k`; `ashr 63` (#498): the sign word `0 - (a.hi >> 31)` in
//!   both words.
//! - `smax` (`smin`): `a` when its high word is greater (less), signed, or
//!   the high words are equal and its low word is greater (less),
//!   unsigned; then a `select` per word.
//! - `or` (#1011): `lo = a.lo | b.lo`, `hi = a.hi | b.hi` (`disjoint` only
//!   adds poison).
//! - `sext i32 a`: `lo = freeze a`, `hi = 0 - (a >> 31)` (the term the
//!   lifted program writes too: the sign word feeds the product).
//! - `mul`: the four products of the 16-bit halves of `a.lo` and `b.lo`,
//!   the low word from them, the high word of `a.lo * b.lo` from them,
//!   plus `a.hi * b.lo + a.lo * b.hi` (`crate::lift_two64_mul` proves it).
//! - `sdiv 2^k` (`1..=31`): the bias `2^k - 1` of a negative `a` (the sign
//!   word shifted right by `32 - k`), added with its carry, then the
//!   `ashr k` steps.
//! - `sdiv` and `srem` by a constant `d` from 3 to `2^31 - 1` that is no
//!   power of two (#498): a restoring division of the magnitude, one stage
//!   per bit, then the sign (`crate::llvm_two64_div` states it).
//! - `select c` of two constants: a mask per word, `b ^ ((0 - zext c) &
//!   (a ^ b))`; with non-constant arms, `select` per word.
//! - `icmp sgt` (a 1-bit result `v`): as `smax`'s choice; `icmp ugt`
//!   (#1229): the same with the high words compared unsigned.
//! - `zext i32 a` (#1229; `nneg` only adds poison): `lo = freeze a`, `hi
//!   = freeze 0`.
//! - `trunc` to `iK`: `trunc a.lo` (`K < 32`), `freeze a.lo` (`K = 32`).

use crate::llvm_ir::{Arg, Ins, Kind};

/// The two words of a 64-bit operand: a value's, or a constant's low and
/// high 32 bits (`poison` and `undef` are outside the form).
pub(crate) fn words(a: &Arg) -> Option<(Arg, Arg)> {
    match a {
        Arg::Local(n) => Some((Arg::Local(format!("{n}.lo")), Arg::Local(format!("{n}.hi")))),
        Arg::Int(k) => Some((Arg::Int(k & 0xffff_ffff), Arg::Int(k >> 32))),
        Arg::Poison | Arg::Undef => None,
    }
}

/// A group under construction for the value `v`.
pub(crate) struct Grp {
    v: String,
    out: Vec<Ins>,
}

impl Grp {
    /// An empty group for the value `v`.
    pub(crate) fn new(v: &str) -> Grp {
        Grp {
            v: v.to_string(),
            out: Vec::new(),
        }
    }

    /// The group's instructions, in order.
    pub(crate) fn finish(self) -> Vec<Ins> {
        self.out
    }

    pub(crate) fn name(&self, s: &str) -> String {
        match s {
            "" => self.v.clone(),
            s => format!("{}.{s}", self.v),
        }
    }

    pub(crate) fn at(&self, s: &str) -> Arg {
        Arg::Local(self.name(s))
    }

    pub(crate) fn put(&mut self, s: &str, width: u32, kind: Kind) {
        let name = Some(self.name(s));
        self.out.push(Ins { name, width, kind });
    }

    pub(crate) fn bin(&mut self, s: &str, op: &str, a: Arg, b: Arg) {
        self.bin_w(s, 32, op, a, b);
    }

    fn bin_w(&mut self, s: &str, w: u32, op: &str, a: Arg, b: Arg) {
        let kind = Kind::Bin {
            op: op.into(),
            flags: Vec::new(),
            a,
            b,
        };
        self.put(s, w, kind);
    }

    pub(crate) fn icmp(&mut self, s: &str, pred: &str, a: Arg, b: Arg) {
        let kind = Kind::Icmp {
            pred: pred.into(),
            samesign: false,
            w: 32,
            a,
            b,
        };
        self.put(s, 1, kind);
    }

    pub(crate) fn cast(&mut self, s: &str, op: &str, width: u32, from: u32, a: Arg) {
        let kind = Kind::Cast {
            op: op.into(),
            flags: Vec::new(),
            from,
            a,
        };
        self.put(s, width, kind);
    }

    /// `lo`, `hi` of `(x, y) >> k`, arithmetic, through `t` and `u`.
    fn shr(&mut self, (t, u): (&str, &str), x: Arg, y: Arg, k: u64) {
        self.bin(t, "lshr", x, Arg::Int(k));
        self.bin(u, "shl", y.clone(), Arg::Int(32 - k));
        let (t, u) = (self.at(t), self.at(u));
        self.bin("lo", "or", t, u);
        self.bin("hi", "ashr", y, Arg::Int(k));
    }

    /// `smax`'s choice of `(ah, al)` over `(bh, bl)` into `t1..t4` and
    /// `last`, with the high and low predicates.
    fn choice(&mut self, (high, low): (&str, &str), a: &(Arg, Arg), b: &(Arg, Arg), last: &str) {
        self.icmp("t1", high, a.1.clone(), b.1.clone());
        self.icmp("t2", "eq", a.1.clone(), b.1.clone());
        self.icmp("t3", low, a.0.clone(), b.0.clone());
        let (t1, t2, t3) = (self.at("t1"), self.at("t2"), self.at("t3"));
        self.bin_w("t4", 1, "and", t2, t3);
        let t4 = self.at("t4");
        self.bin_w(last, 1, "or", t1, t4);
    }
}

/// The group of the 64-bit instruction `i` (named, non-empty), or `None`
/// when `i` is outside the form.
pub(crate) fn group(i: &Ins) -> Option<Vec<Ins>> {
    let v = i.name.as_deref().filter(|n| !n.is_empty())?;
    let mut g = Grp {
        v: v.to_string(),
        out: Vec::new(),
    };
    let half = || Arg::Int(0xffff);
    let sixteen = || Arg::Int(16);
    match &i.kind {
        Kind::Bin { op, a, b, .. } if i.width == 64 => {
            let ((al, ah), (bl, bh)) = (words(a)?, words(b)?);
            match (op.as_str(), b) {
                ("add", _) => {
                    g.bin("lo", "add", al.clone(), bl);
                    g.icmp("t1", "ult", g.at("lo"), al);
                    g.cast("t2", "zext", 32, 1, g.at("t1"));
                    g.bin("t3", "add", ah, bh);
                    g.bin("hi", "add", g.at("t3"), g.at("t2"));
                }
                ("sub", _) => {
                    g.bin("lo", "sub", al.clone(), bl.clone());
                    g.icmp("t1", "ult", al, bl);
                    g.cast("t2", "zext", 32, 1, g.at("t1"));
                    g.bin("t3", "sub", ah, bh);
                    g.bin("hi", "sub", g.at("t3"), g.at("t2"));
                }
                ("and", _) => {
                    g.bin("lo", "and", al, bl);
                    g.bin("hi", "and", ah, bh);
                }
                ("or", _) => {
                    g.bin("lo", "or", al, bl);
                    g.bin("hi", "or", ah, bh);
                }
                ("shl", Arg::Int(k @ 1..=31)) => {
                    g.bin("lo", "shl", al.clone(), Arg::Int(*k));
                    g.bin("t1", "shl", ah, Arg::Int(*k));
                    g.bin("t2", "lshr", al, Arg::Int(32 - *k));
                    g.bin("hi", "or", g.at("t1"), g.at("t2"));
                }
                ("shl", Arg::Local(_)) => {
                    g.bin("t1", "and", bl.clone(), Arg::Int(31));
                    for (name, word) in [("t2", Arg::Int(1)), ("t3", al), ("t4", ah)] {
                        let args = vec![(word.clone(), None), (word, None), (g.at("t1"), None)];
                        g.put(name, 32, Kind::Intrinsic("fshl".into(), args));
                    }
                    g.bin("t5", "sub", Arg::Int(0), g.at("t2"));
                    g.bin("t6", "and", g.at("t3"), g.at("t5"));
                    g.bin("t7", "xor", g.at("t3"), g.at("t4"));
                    g.bin("t8", "and", g.at("t7"), g.at("t5"));
                    g.bin("t9", "xor", g.at("t8"), g.at("t3"));
                    g.icmp("t10", "ult", bl, Arg::Int(32));
                    let within = g.at("t10");
                    g.put(
                        "lo",
                        32,
                        Kind::Select(within.clone(), g.at("t6"), Arg::Int(0)),
                    );
                    g.put("hi", 32, Kind::Select(within, g.at("t9"), g.at("t6")));
                }
                ("lshr", Arg::Int(k @ 1..=31)) => {
                    g.bin("t1", "lshr", al, Arg::Int(*k));
                    g.bin("t2", "shl", ah.clone(), Arg::Int(32 - *k));
                    g.bin("lo", "or", g.at("t1"), g.at("t2"));
                    g.bin("hi", "lshr", ah, Arg::Int(*k));
                }
                ("ashr", Arg::Int(0)) => {
                    g.put("lo", 32, Kind::Freeze(al));
                    g.put("hi", 32, Kind::Freeze(ah));
                }
                ("ashr", Arg::Int(k @ 1..=31)) => g.shr(("t1", "t2"), al, ah, *k),
                ("ashr", Arg::Int(63)) => crate::llvm_two64_div::sign(&mut g, ah),
                ("sdiv" | "srem", Arg::Int(d)) if crate::llvm_two64_div::divisor(*d) => {
                    crate::llvm_two64_div::divide(&mut g, op == "srem", (al, ah), *d);
                }
                ("mul", _) => match (a, b) {
                    (Arg::Int(x), Arg::Int(y)) => {
                        let p = x.wrapping_mul(*y);
                        g.put("lo", 32, Kind::Freeze(Arg::Int(p & 0xffff_ffff)));
                        g.put("hi", 32, Kind::Freeze(Arg::Int(p >> 32)));
                    }
                    (Arg::Int(k), _) | (_, Arg::Int(k)) => {
                        let (vl, vh) = if matches!(a, Arg::Int(_)) {
                            (bl, bh)
                        } else {
                            (al, ah)
                        };
                        let k = *k;
                        if k == 0 {
                            g.put("lo", 32, Kind::Freeze(Arg::Int(0)));
                            g.put("hi", 32, Kind::Freeze(Arg::Int(0)));
                        } else if k == 1 {
                            g.put("lo", 32, Kind::Freeze(vl));
                            g.put("hi", 32, Kind::Freeze(vh));
                        } else if k <= 0xffff {
                            let c = Arg::Int(k);
                            g.bin("t1", "and", vl.clone(), half());
                            g.bin("t2", "lshr", vl, sixteen());
                            g.bin("t3", "mul", g.at("t1"), c.clone());
                            g.bin("t4", "mul", g.at("t2"), c.clone());
                            g.bin("t5", "lshr", g.at("t3"), sixteen());
                            g.bin("t6", "add", g.at("t4"), g.at("t5"));
                            g.bin("t7", "shl", g.at("t6"), sixteen());
                            g.bin("t8", "and", g.at("t3"), half());
                            g.bin("lo", "or", g.at("t7"), g.at("t8"));
                            g.bin("t9", "lshr", g.at("t6"), sixteen());
                            g.bin("t10", "mul", vh, c);
                            g.bin("hi", "add", g.at("t9"), g.at("t10"));
                        } else {
                            let klo = k & 0xffff_ffff;
                            let khi = k >> 32;
                            let b0 = Arg::Int(klo & 0xffff);
                            let b1 = Arg::Int(klo >> 16);
                            g.bin("t1", "and", vl.clone(), half());
                            g.bin("t2", "lshr", vl.clone(), sixteen());
                            g.bin("t5", "mul", g.at("t1"), b0.clone());
                            g.bin("t6", "mul", g.at("t1"), b1.clone());
                            g.bin("t7", "mul", g.at("t2"), b0);
                            g.bin("t8", "mul", g.at("t2"), b1);
                            g.bin("t9", "lshr", g.at("t5"), sixteen());
                            g.bin("t10", "and", g.at("t6"), half());
                            g.bin("t11", "and", g.at("t7"), half());
                            g.bin("t12", "add", g.at("t9"), g.at("t10"));
                            g.bin("t13", "add", g.at("t12"), g.at("t11"));
                            g.bin("t14", "shl", g.at("t13"), sixteen());
                            g.bin("t15", "and", g.at("t5"), half());
                            g.bin("lo", "or", g.at("t14"), g.at("t15"));
                            g.bin("t16", "lshr", g.at("t6"), sixteen());
                            g.bin("t17", "lshr", g.at("t7"), sixteen());
                            g.bin("t18", "lshr", g.at("t13"), sixteen());
                            g.bin("t19", "add", g.at("t8"), g.at("t16"));
                            g.bin("t20", "add", g.at("t19"), g.at("t17"));
                            g.bin("t21", "add", g.at("t20"), g.at("t18"));
                            g.bin("t22", "mul", vh, Arg::Int(klo));
                            if khi == 0 {
                                g.bin("hi", "add", g.at("t21"), g.at("t22"));
                            } else {
                                g.bin("t23", "mul", vl, Arg::Int(khi));
                                g.bin("t24", "add", g.at("t21"), g.at("t22"));
                                g.bin("hi", "add", g.at("t24"), g.at("t23"));
                            }
                        }
                    }
                    _ => {
                        g.bin("t1", "and", al.clone(), half());
                        g.bin("t2", "lshr", al.clone(), sixteen());
                        g.bin("t3", "and", bl.clone(), half());
                        g.bin("t4", "lshr", bl.clone(), sixteen());
                        for (t, x, y) in [
                            ("t5", "t1", "t3"),
                            ("t6", "t1", "t4"),
                            ("t7", "t2", "t3"),
                            ("t8", "t2", "t4"),
                        ] {
                            g.bin(t, "mul", g.at(x), g.at(y));
                        }
                        g.bin("t9", "lshr", g.at("t5"), sixteen());
                        g.bin("t10", "and", g.at("t6"), half());
                        g.bin("t11", "and", g.at("t7"), half());
                        g.bin("t12", "add", g.at("t9"), g.at("t10"));
                        g.bin("t13", "add", g.at("t12"), g.at("t11"));
                        g.bin("t14", "shl", g.at("t13"), sixteen());
                        g.bin("t15", "and", g.at("t5"), half());
                        g.bin("lo", "or", g.at("t14"), g.at("t15"));
                        g.bin("t16", "lshr", g.at("t6"), sixteen());
                        g.bin("t17", "lshr", g.at("t7"), sixteen());
                        g.bin("t18", "lshr", g.at("t13"), sixteen());
                        g.bin("t19", "add", g.at("t8"), g.at("t16"));
                        g.bin("t20", "add", g.at("t19"), g.at("t17"));
                        g.bin("t21", "add", g.at("t20"), g.at("t18"));
                        g.bin("t22", "mul", ah.clone(), bl);
                        g.bin("t23", "mul", al, bh);
                        g.bin("t24", "add", g.at("t21"), g.at("t22"));
                        g.bin("hi", "add", g.at("t24"), g.at("t23"));
                    }
                },
                ("sdiv", Arg::Int(d)) if d.is_power_of_two() && (2..=1 << 31).contains(d) => {
                    let k = u64::from(d.trailing_zeros());
                    g.bin("t1", "ashr", ah.clone(), Arg::Int(31));
                    g.bin("t2", "lshr", g.at("t1"), Arg::Int(32 - k));
                    g.bin("t3", "add", al.clone(), g.at("t2"));
                    g.icmp("t4", "ult", g.at("t3"), al);
                    g.cast("t5", "zext", 32, 1, g.at("t4"));
                    g.bin("t6", "add", ah, g.at("t5"));
                    g.shr(("t7", "t8"), g.at("t3"), g.at("t6"), k);
                }
                _ => return None,
            }
        }
        Kind::Freeze(a) if i.width == 64 => {
            let (al, ah) = words(a)?;
            g.put("lo", 32, Kind::Freeze(al));
            g.put("hi", 32, Kind::Freeze(ah));
        }
        Kind::Intrinsic(f, args) if i.width == 64 && f == "abs" => {
            let [(a, _), (Arg::Int(0 | 1), _)] = args.as_slice() else {
                return None;
            };
            let (al, ah) = words(a)?;
            g.bin("t1", "lshr", ah.clone(), Arg::Int(31));
            g.bin("t2", "sub", Arg::Int(0), g.at("t1"));
            g.bin("t3", "xor", al, g.at("t2"));
            g.bin("lo", "add", g.at("t3"), g.at("t1"));
            g.icmp("t4", "ult", g.at("lo"), g.at("t1"));
            g.cast("t5", "zext", 32, 1, g.at("t4"));
            g.bin("t6", "xor", ah, g.at("t2"));
            g.bin("hi", "add", g.at("t6"), g.at("t5"));
        }
        Kind::Intrinsic(f, args) if i.width == 64 && (f == "smax" || f == "smin") => {
            let [(a, _), (b, _)] = args.as_slice() else {
                return None;
            };
            let (a, b) = (words(a)?, words(b)?);
            let preds = if f == "smax" {
                ("sgt", "ugt")
            } else {
                ("slt", "ult")
            };
            g.choice(preds, &a, &b, "t5");
            g.put("lo", 32, Kind::Select(g.at("t5"), a.0, b.0));
            g.put("hi", 32, Kind::Select(g.at("t5"), a.1, b.1));
        }
        Kind::Icmp {
            pred, w: 64, a, b, ..
        } if matches!(pred.as_str(), "sgt" | "slt" | "ugt") => {
            let preds = match pred.as_str() {
                "sgt" => ("sgt", "ugt"),
                "slt" => ("slt", "ult"),
                _ => ("ugt", "ugt"),
            };
            g.choice(preds, &words(a)?, &words(b)?, "");
        }
        // the mask carries an unchosen arm's poison, which LLVM's `select`
        // does not: each arm a constant
        Kind::Select(c, a @ Arg::Int(_), b @ Arg::Int(_)) if i.width == 64 => {
            let (a, b) = (words(a)?, words(b)?);
            g.cast("t1", "zext", 32, 1, c.clone());
            g.bin("t2", "sub", Arg::Int(0), g.at("t1"));
            g.bin("t3", "xor", a.0, b.0.clone());
            g.bin("t4", "and", g.at("t2"), g.at("t3"));
            g.bin("lo", "xor", g.at("t4"), b.0);
            g.bin("t5", "xor", a.1, b.1.clone());
            g.bin("t6", "and", g.at("t2"), g.at("t5"));
            g.bin("hi", "xor", g.at("t6"), b.1);
        }
        Kind::Select(c, a, b) if i.width == 64 => {
            let (a, b) = (words(a)?, words(b)?);
            g.put("lo", 32, Kind::Select(c.clone(), a.0, b.0));
            g.put("hi", 32, Kind::Select(c.clone(), a.1, b.1));
        }
        Kind::Cast {
            op,
            from: from @ (8 | 16),
            a,
            ..
        } if op == "zext" && i.width == 64 => {
            g.cast("lo", "zext", 32, *from, a.clone());
            g.put("hi", 32, Kind::Freeze(Arg::Int(0)));
        }
        Kind::Cast {
            op, from: 32, a, ..
        } if op == "zext" && i.width == 64 => {
            g.put("lo", 32, Kind::Freeze(a.clone()));
            g.put("hi", 32, Kind::Freeze(Arg::Int(0)));
        }
        Kind::Cast {
            op,
            from: from @ (8 | 16),
            a,
            ..
        } if op == "sext" && i.width == 64 => {
            g.cast("lo", "sext", 32, *from, a.clone());
            g.bin("t1", "lshr", g.at("lo"), Arg::Int(31));
            g.bin("hi", "sub", Arg::Int(0), g.at("t1"));
        }
        Kind::Cast {
            op, from: 32, a, ..
        } if op == "sext" && i.width == 64 => {
            g.put("lo", 32, Kind::Freeze(a.clone()));
            g.bin("t1", "lshr", a.clone(), Arg::Int(31));
            g.bin("hi", "sub", Arg::Int(0), g.at("t1"));
        }
        Kind::Cast {
            op, from: 64, a, ..
        } if op == "trunc" && i.width <= 32 => {
            let (al, _) = words(a)?;
            match i.width {
                32 => g.put("", 32, Kind::Freeze(al)),
                w => g.cast("", "trunc", w, 32, al),
            }
        }
        _ => return None,
    }
    Some(g.out)
}
