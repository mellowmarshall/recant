//! Upper bounds of LLVM values in definition order (#797), this crate's
//! own reading apart from the lifter's (recant-lift's `divide_bound`):
//! the dividend bound under which the structural check takes a division
//! chain of fewer than `w` steps ([`crate::lift_div`]), and the facts
//! `lift-sim` states at loop tops ([`crate::sim_lift_div`]). Trusted code.
//!
//! One pass over the blocks of the function (its loops unrolled as the
//! lifter states), phis then instructions, each value's bound read only
//! from entries made before it. A bound `B` of `v` states that the bits of
//! `v` are at most `B` on every run, poison or not:
//!
//! - a constant `k`: `k` cut to the width;
//! - `zext` from `iK` to a wider type: `2^K - 1`;
//! - `and` with a constant `k` (either side): `k`;
//! - `lshr` by a constant `k` below the width: `mask(w) >> k`;
//! - `urem` by a constant `c` not 0 (cut to the width): `c - 1` (its bits
//!   are `bvurem` of the operand's bits, below `c` whatever the operand);
//! - `add` of two bounded operands whose bounds sum to no more than
//!   `mask(w)`: that sum (the bits are the wrapped sum, which then does
//!   not wrap; the `nuw` and `nsw` flags are never read);
//! - a phi whose incoming values all have an entry already: their most
//!   (its bits are one incoming value's bits).
//!
//! Anything else has no bound: a parameter, `poison`, `undef`, and every
//! other instruction. A phi with an incoming value defined later (a loop
//! header's back edge) has none, so each entry is proved, by the rules
//! above, from entries made before it: no bound rests on itself.

use crate::llvm_ir::{Arg, Func, Ins, Kind};
use std::collections::HashMap;

/// Each bounded value's bound, by name.
pub type Bounds = HashMap<String, u32>;

/// The largest word of width `w` (32 at most).
pub fn mask(w: u32) -> u64 {
    match w {
        32.. => u64::from(u32::MAX),
        _ => (1u64 << w) - 1,
    }
}

/// The bounds of the values of `f`, in definition order.
pub fn table(f: &Func) -> Bounds {
    let mut t = Bounds::new();
    for b in &f.blocks {
        for p in &b.phis {
            let bound = p
                .incoming
                .iter()
                .map(|(a, _)| arg(&t, a, p.width))
                .try_fold(0u32, |m, x| Some(m.max(x?)));
            if let (Some(m), true) = (bound, p.width <= 32) {
                t.insert(p.name.clone(), m);
            }
        }
        for i in &b.insts {
            if let (Some(n), Some(x)) = (&i.name, inst(&t, i)) {
                t.insert(n.clone(), x);
            }
        }
    }
    t
}

/// The bound of argument `a` at width `w` in `t`, if it has one.
pub fn arg(t: &Bounds, a: &Arg, w: u32) -> Option<u32> {
    match a {
        Arg::Local(n) => t.get(n).copied(),
        Arg::Int(k) => Some((k & mask(w)) as u32),
        Arg::Poison | Arg::Undef => None,
    }
}

/// The bound of instruction `i`, from the entries of `t`.
fn inst(t: &Bounds, i: &Ins) -> Option<u32> {
    let w = i.width;
    if w > 32 {
        return None;
    }
    let m = mask(w);
    let k = |a: &Arg| match a {
        Arg::Int(k) => Some(k & m),
        _ => None,
    };
    let v = match &i.kind {
        Kind::Cast { op, from, .. } if op == "zext" && *from < w => (1u64 << from) - 1,
        Kind::Bin { op, a, b, .. } => match op.as_str() {
            "and" => k(b).or_else(|| k(a))?,
            "lshr" => m >> k(b).filter(|s| *s < u64::from(w))?,
            "urem" => k(b).filter(|c| *c > 0)? - 1,
            "add" => {
                let s = u64::from(arg(t, a, w)?) + u64::from(arg(t, b, w)?);
                if s > m {
                    return None;
                }
                s
            }
            _ => return None,
        },
        _ => return None,
    };
    Some(v as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llvm_ir::{Blk, Param, Phi, Term};

    fn bin(n: &str, w: u32, op: &str, flags: &[&str], a: Arg, b: Arg) -> Ins {
        Ins {
            name: Some(n.into()),
            width: w,
            kind: Kind::Bin {
                op: op.into(),
                flags: flags.iter().map(|x| x.to_string()).collect(),
                a,
                b,
            },
        }
    }

    fn l(n: &str) -> Arg {
        Arg::Local(n.into())
    }

    fn func(blocks: Vec<Blk>) -> Func {
        Func {
            name: "f".into(),
            params: vec![Param {
                name: "p".into(),
                width: 32,
                noundef: true,
                range: None,
            }],
            rets: vec![32],
            ret_range: None,
            blocks,
            slices: Vec::new(),
            memory: None,
            groups: Vec::new(),
            wide: Vec::new(),
            callees: Vec::new(),
        }
    }

    fn blk(label: &str, phis: Vec<Phi>, insts: Vec<Ins>) -> Blk {
        Blk {
            label: label.into(),
            phis,
            insts,
            term: Term::Ret(vec![]),
        }
    }

    #[test]
    fn the_rules_bound_what_they_state() {
        let zext = Ins {
            name: Some("z".into()),
            width: 32,
            kind: Kind::Cast {
                op: "zext".into(),
                flags: vec!["nneg".into()],
                from: 8,
                a: l("p8"),
            },
        };
        let f = func(vec![blk(
            "entry",
            Vec::new(),
            vec![
                zext,
                bin("m", 32, "and", &[], Arg::Int(0xffff), l("p")),
                bin("h", 32, "lshr", &[], l("p"), Arg::Int(16)),
                bin("r", 32, "urem", &[], l("p"), Arg::Int(65521)),
                bin("s", 32, "add", &["nuw", "nsw"], l("m"), l("z")),
                bin("t", 32, "add", &[], l("h"), l("r")),
                bin("x", 32, "xor", &[], l("z"), l("z")),
                bin("r0", 32, "urem", &[], l("p"), Arg::Int(0)),
                bin("big", 32, "lshr", &[], l("p"), Arg::Int(32)),
            ],
        )]);
        let t = table(&f);
        assert_eq!(t.get("z"), Some(&255));
        assert_eq!(t.get("m"), Some(&0xffff));
        assert_eq!(t.get("h"), Some(&0xffff));
        assert_eq!(t.get("r"), Some(&65520));
        assert_eq!(t.get("s"), Some(&(0xffff + 255)));
        assert_eq!(t.get("t"), Some(&(0xffff + 65520)));
        for n in ["p", "x", "r0", "big"] {
            assert_eq!(t.get(n), None, "{n}");
        }
    }

    #[test]
    fn an_add_nuw_that_may_wrap_has_no_bound() {
        let f = func(vec![blk(
            "entry",
            Vec::new(),
            vec![
                bin("h", 32, "lshr", &[], l("p"), Arg::Int(1)),
                bin("g", 32, "add", &["nuw"], l("h"), l("h")),
                bin("w", 32, "add", &["nuw", "nsw"], l("g"), Arg::Int(2)),
                bin("q", 32, "add", &["nuw"], l("p"), Arg::Int(0)),
            ],
        )]);
        let t = table(&f);
        assert_eq!(t.get("g"), Some(&0xffff_fffe));
        assert_eq!(t.get("w"), None);
        assert_eq!(t.get("q"), None);
    }

    #[test]
    fn a_loop_header_phi_has_no_bound() {
        let phi = |n: &str, inc: Vec<(Arg, &str)>| Phi {
            name: n.into(),
            width: 32,
            incoming: inc.into_iter().map(|(a, b)| (a, b.to_string())).collect(),
        };
        let f = func(vec![
            blk("entry", Vec::new(), Vec::new()),
            blk(
                "head",
                vec![
                    phi("acc", vec![(Arg::Int(1), "entry"), (l("next"), "head")]),
                    phi("k", vec![(Arg::Int(1), "entry"), (Arg::Int(9), "head")]),
                    phi("p", vec![(Arg::Poison, "entry")]),
                ],
                vec![bin("next", 32, "urem", &[], l("acc"), Arg::Int(10))],
            ),
        ]);
        let t = table(&f);
        assert_eq!(t.get("acc"), None);
        assert_eq!(t.get("k"), Some(&9));
        assert_eq!(t.get("p"), None);
        assert_eq!(t.get("next"), Some(&9));
    }
}
