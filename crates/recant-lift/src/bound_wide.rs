//! Rule 2 of `crate::bound` for a four-word `i128` value (#1211): the
//! four header phis `%x.w0` to `%x.w3` of one value (`crate::wide128`)
//! that every back edge gives as the words of `lshr i128 %x, k`, `k` from
//! 1 to 31, in the four-word reading's lines (`crate::wide128_shift`):
//!
//! ```text
//! %y.w3 = lshr i32 %x.w3, k
//! %y.wj.t1 = lshr i32 %x.wj, k          (j < 3)
//! %y.wj.t2 = shl i32 %x.w(j+1), 32 - k
//! %y.wj = or i32 %y.wj.t1, %y.wj.t2
//! ```
//!
//! After `ceil(128 / k)` iterations the value is 0, so a loop that tests
//! it for 0 (before or after the shift: `q16::isqrt`'s `while bit > rem`
//! and `while bit != 0`, `bit >>= 2`) runs at most `ceil(128 / k) + 1`
//! iterations: 65 for `k = 2`. Its words are not rule 2's words: the top
//! word alone reaches 0 after `ceil(32 / k)` iterations while the value
//! does not, so `crate::bound` reads such a phi by this rule only. It is
//! a guess as rule 2 is; the lift certificate's bound lemma decides it.

use crate::llvm::{Bin, Function, Op, Operand, Phi};
use crate::unroll::Loop;

/// The value `%x` whose word `j` phi `p` is (`%x.wj`), when all four words
/// of `%x` are phis of block `phis`.
pub(crate) fn of<'a>(p: &'a Phi, phis: &[Phi]) -> Option<&'a str> {
    let (x, j) = p.name.rsplit_once(".w")?;
    let words = (0..4).all(|k| phis.iter().any(|q| q.name == format!("{x}.w{k}")));
    (j.parse::<u32>().is_ok_and(|j| j < 4) && p.width == 32 && words).then_some(x)
}

/// The bound of loop `lp` by the rule, if a four-word value qualifies (the
/// least where several do).
pub(crate) fn shifted(f: &Function, lp: &Loop) -> Option<usize> {
    let def = |n: &str| {
        lp.blocks
            .iter()
            .flat_map(|&b| &f.blocks[b].insts)
            .find(|i| i.name == n)
            .map(|i| &i.op)
    };
    let local = |o: &Operand| match o {
        Operand::Local(n) => Some(n.clone()),
        _ => None,
    };
    let shift = |n: &str, bin: Bin, x: &str| match def(n) {
        Some(Op::Bin(b, Operand::Local(a), Operand::Const(k))) if *b == bin && a == x => Some(*k),
        _ => None,
    };
    let header = &f.blocks[lp.header];
    let word = |x: &str, j: u32| format!("{x}.w{j}");
    // the shift `k` the back edge from latch `l` gives `%x` by
    let step = |x: &str, l: usize| -> Option<u32> {
        let label = &f.blocks[l].label;
        let from = |j: u32| {
            let p = header.phis.iter().find(|p| p.name == word(x, j))?;
            let (o, _) = p.incoming.iter().find(|(_, from)| from == label)?;
            local(o)
        };
        let k = shift(&from(3)?, Bin::Lshr, &word(x, 3)).filter(|k| (1..32).contains(k))?;
        let low = (0..3).all(|j| {
            let Some(Op::Bin(Bin::Or, Operand::Local(t1), Operand::Local(t2))) =
                from(j).and_then(|y| def(&y))
            else {
                return false;
            };
            shift(t1, Bin::Lshr, &word(x, j)) == Some(k)
                && shift(t2, Bin::Shl, &word(x, j + 1)) == Some(32 - k)
        });
        low.then_some(k)
    };
    header
        .phis
        .iter()
        .filter_map(|p| of(p, &header.phis))
        .filter(|_| !lp.latches.is_empty())
        .filter_map(|x| {
            let mut ks = lp.latches.iter().map(|&l| step(x, l));
            let k = ks.next()??;
            ks.all(|s| s == Some(k))
                .then(|| 128u32.div_ceil(k) as usize + 1)
        })
        .min()
}
