//! Upper bounds of values in definition order (#797): the dividend bound
//! that lets [`crate::divide`] run fewer restoring steps.
//!
//! One pass over the blocks of the function the walk lifts (its loops
//! unrolled already), phis then instructions, each value's bound read
//! only from entries made before it. A bound `B` of value `v` states that
//! every run-time word of `v` (its bits, zero-extended) is at most `B`:
//!
//! - a constant `k`: `k` cut to the width;
//! - `zext` from `iK` to a wider type: `2^K - 1`;
//! - `and` with a constant `k` (either side): `k`;
//! - `lshr` by a constant `k` below the width: `mask(w) >> k`;
//! - `urem` by a constant `c` not 0 (cut to the width): `c - 1`;
//! - `add` of two bounded operands whose bounds sum to no more than
//!   `mask(w)`: that sum (the add cannot wrap; LLVM's `nuw` and `nsw` are
//!   never read);
//! - a phi whose incoming values all have an entry already: their most.
//!
//! Anything else has no bound: a parameter, `poison`, `undef`, and every
//! other instruction. A phi with an incoming value defined later (a back
//! edge of a loop lifted in place) has none either, so no bound rests on
//! itself: each entry is proved from entries made before it.
//!
//! The checker reads its own bounds apart from these (recant-smt's
//! `llvm_div_bound`) and refuses a shorter division its own bound does
//! not cover.

use crate::llvm::{Bin, Div, Function, Inst, Op, Operand};
use std::collections::HashMap;

/// Each bounded value's bound, by name.
pub type Bounds = HashMap<String, u32>;

/// The largest word of width `w`.
pub fn mask(w: u32) -> u64 {
    if w >= 32 {
        u64::from(u32::MAX)
    } else {
        (1u64 << w) - 1
    }
}

/// The bounds of the values of `f`, in definition order.
pub fn table(f: &Function) -> Bounds {
    let mut t = Bounds::new();
    for b in &f.blocks {
        for p in &b.phis {
            let mut most = Some(0u32);
            for (o, _) in &p.incoming {
                most = match (most, operand(&t, o, p.width)) {
                    (Some(m), Some(x)) => Some(m.max(x)),
                    _ => None,
                };
            }
            if let (Some(m), true) = (most, p.width <= 32) {
                t.insert(p.name.clone(), m);
            }
        }
        for i in &b.insts {
            if let Some(x) = inst(&t, i) {
                t.insert(i.name.clone(), x);
            }
        }
    }
    t
}

/// The bound of operand `o` at width `w` in `t`, if it has one.
pub fn operand(t: &Bounds, o: &Operand, w: u32) -> Option<u32> {
    match o {
        Operand::Local(n) => t.get(n).copied(),
        Operand::Const(k) => Some((u64::from(*k) & mask(w)) as u32),
        Operand::Undef => None,
    }
}

/// The bound of instruction `i`, from the entries of `t`.
fn inst(t: &Bounds, i: &Inst) -> Option<u32> {
    let w = i.width;
    if w > 32 {
        return None;
    }
    let m = mask(w);
    let k = |o: &Operand| match o {
        Operand::Const(k) => Some(u64::from(*k) & m),
        _ => None,
    };
    let v = match &i.op {
        Op::Zext(_) if i.arg_width < w => (1u64 << i.arg_width) - 1,
        Op::Bin(Bin::And, a, b) => k(b).or_else(|| k(a))?,
        Op::Bin(Bin::Lshr, _, Operand::Const(s)) if *s < w => m >> s,
        Op::Div(Div::Urem, _, b) => k(b).filter(|c| *c > 0)? - 1,
        Op::Bin(Bin::Add, a, b) => {
            let s = u64::from(operand(t, a, w)?) + u64::from(operand(t, b, w)?);
            if s > m {
                return None;
            }
            s
        }
        _ => return None,
    };
    Some(v as u32)
}

/// The restoring steps a division of a dividend at most `amax` by the
/// constant `c` (both of width `w`) needs: the bits of the largest
/// quotient `amax / c`, at least 1 and at most `w`; `w` with no bound or
/// no constant divisor.
pub fn bits(w: u32, amax: Option<u32>, c: Option<u32>) -> u32 {
    let c = c.map(|c| u64::from(c) & mask(w));
    match (amax, c) {
        (Some(a), Some(c)) if c > 0 && u64::from(a) <= mask(w) => {
            let q = (u64::from(a) / c) as u32;
            (32 - q.leading_zeros()).clamp(1, w)
        }
        _ => w,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llvm::{Block, Phi, Term};

    fn inst(name: &str, width: u32, arg_width: u32, op: Op) -> Inst {
        Inst {
            name: name.into(),
            width,
            arg_width,
            op,
            line: 0,
        }
    }

    fn local(n: &str) -> Operand {
        Operand::Local(n.into())
    }

    fn func(blocks: Vec<Block>) -> Function {
        Function {
            name: "f".into(),
            line: 0,
            params: vec![("p".into(), 32)],
            rets: vec![32],
            blocks,
            instructions: 0,
            panics: Vec::new(),
            slices: Vec::new(),
            memory: None,
            wide: false,
        }
    }

    fn block(label: &str, phis: Vec<Phi>, insts: Vec<Inst>) -> Block {
        Block {
            label: label.into(),
            phis,
            insts,
            term: Term::Ret(vec![]),
            term_line: 0,
        }
    }

    #[test]
    fn the_rules_bound_what_they_state() {
        let add =
            |n: &str, a: &str, b: &str| inst(n, 32, 32, Op::Bin(Bin::Add, local(a), local(b)));
        let f = func(vec![block(
            "entry",
            Vec::new(),
            vec![
                inst("z", 32, 8, Op::Zext(local("p"))),
                inst(
                    "m",
                    32,
                    32,
                    Op::Bin(Bin::And, local("p"), Operand::Const(0xffff)),
                ),
                inst(
                    "h",
                    32,
                    32,
                    Op::Bin(Bin::Lshr, local("p"), Operand::Const(16)),
                ),
                inst(
                    "r",
                    32,
                    32,
                    Op::Div(Div::Urem, local("p"), Operand::Const(65521)),
                ),
                add("s", "m", "z"),
                add("t", "h", "r"),
                inst(
                    "big",
                    32,
                    32,
                    Op::Bin(Bin::Lshr, local("p"), Operand::Const(1)),
                ),
                add("wrap", "big", "big"),
                add("param", "p", "z"),
                inst("x", 32, 32, Op::Bin(Bin::Xor, local("z"), local("z"))),
            ],
        )]);
        let t = table(&f);
        assert_eq!(t.get("z"), Some(&255));
        assert_eq!(t.get("m"), Some(&0xffff));
        assert_eq!(t.get("h"), Some(&0xffff));
        assert_eq!(t.get("r"), Some(&65520));
        assert_eq!(t.get("s"), Some(&(0xffff + 255)));
        assert_eq!(t.get("t"), Some(&(0xffff + 65520)));
        assert_eq!(t.get("big"), Some(&0x7fff_ffff));
        // 2 * (2^31 - 1) fits; one more would wrap
        assert_eq!(t.get("wrap"), Some(&0xffff_fffe));
        for n in ["p", "param", "x"] {
            assert_eq!(t.get(n), None, "{n}");
        }
    }

    #[test]
    fn an_add_that_may_wrap_has_no_bound_whatever_its_flags() {
        let f = func(vec![block(
            "entry",
            Vec::new(),
            vec![
                inst(
                    "h",
                    32,
                    32,
                    Op::Bin(Bin::Lshr, local("p"), Operand::Const(1)),
                ),
                inst("g", 32, 32, Op::Bin(Bin::Add, local("h"), local("h"))),
                inst(
                    "w",
                    32,
                    32,
                    Op::Bin(Bin::Add, local("g"), Operand::Const(2)),
                ),
                inst(
                    "n",
                    16,
                    16,
                    Op::Bin(Bin::Add, local("q"), Operand::Const(1)),
                ),
            ],
        )]);
        let t = table(&f);
        assert_eq!(t.get("g"), Some(&0xffff_fffe));
        assert_eq!(t.get("w"), None);
        assert_eq!(t.get("n"), None);
    }

    #[test]
    fn a_phi_is_bounded_only_by_entries_made_before_it() {
        let phi = |n: &str, inc: Vec<(Operand, &str)>| Phi {
            name: n.into(),
            width: 32,
            incoming: inc.into_iter().map(|(o, l)| (o, l.to_string())).collect(),
            line: 0,
        };
        let f = func(vec![
            block(
                "entry",
                Vec::new(),
                vec![inst("z", 32, 8, Op::Zext(local("p")))],
            ),
            block(
                "head",
                vec![
                    phi(
                        "joined",
                        vec![(local("z"), "entry"), (Operand::Const(7), "x")],
                    ),
                    // a loop header lifted in place: its back edge's value
                    // is defined after it
                    phi(
                        "acc",
                        vec![(Operand::Const(1), "entry"), (local("next"), "head")],
                    ),
                    phi("undef", vec![(Operand::Undef, "entry")]),
                ],
                vec![inst(
                    "next",
                    32,
                    32,
                    Op::Div(Div::Urem, local("acc"), Operand::Const(10)),
                )],
            ),
        ]);
        let t = table(&f);
        assert_eq!(t.get("joined"), Some(&255));
        assert_eq!(t.get("acc"), None);
        assert_eq!(t.get("undef"), None);
        assert_eq!(t.get("next"), Some(&9));
    }

    #[test]
    fn bits_are_the_largest_quotients() {
        assert_eq!(bits(32, Some(65535 + 255), Some(65521)), 1);
        assert_eq!(bits(32, Some(65535 + 65520), Some(65521)), 2);
        assert_eq!(bits(32, Some(10), Some(65521)), 1);
        assert_eq!(bits(32, None, Some(65521)), 32);
        assert_eq!(bits(32, Some(10), None), 32);
        assert_eq!(bits(32, Some(10), Some(0)), 32);
        assert_eq!(bits(16, Some(0xffff), Some(1)), 16);
        // a divisor cut to the width: 0x1_0003 is 3 at 16 bits
        assert_eq!(bits(16, Some(600), Some(0x1_0003)), 8);
        assert_eq!(bits(8, Some(300), Some(3)), 8);
    }
}
