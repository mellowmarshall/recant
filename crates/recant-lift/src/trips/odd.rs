//! The trip rule's second form (#447): **a word shifted right by one until
//! it is odd**, Stein's binary GCD (the suite's `gcd`: `bb6`, `bb8` and
//! the copies of `bb11`). Two shapes, each the shape of a real loop:
//!
//! - **One word** (`bb8`, `bb11~k`). A phi `x` that the back edge gives as
//!   `lshr x, 1`, and the branch's own condition is `icmp eq (and x, 1),
//!   0`: the loop goes on while it is true. Pass `p` (from 1) tests bit
//!   `p - 1` of `x`'s start, so the loop leaves at the start's lowest set
//!   bit: at most `w` passes, if the start is not 0. From 0 it never
//!   leaves (the R-MIR loop runs 2^32 passes). When the start is below
//!   `2^m` (`bits`, #455, #463), the lowest set bit is below `m`: at most
//!   `m` passes.
//! - **Two words** (`bb6`). Phis `x` and `y`, shifted alike, and the
//!   condition is `icmp eq (and (or x', y'), 1), 0` on their next values:
//!   pass `p` tests bit `p` of `s = x₀ | y₀`. The path's facts must give
//!   that `s` is even (`icmp eq (and (or x₀, y₀), 1), 0` true, the same
//!   operands in the same order) and that `x₀` or `y₀` is not 0: then a
//!   bit from 1 up is set, and the loop leaves within `w - 1` passes.
//!
//! **That a word is not 0** ([`nonzero`]) comes from three facts, each
//! one a real loop needs:
//! 1. the path took the false arm of `icmp eq x, 0` (`gcd`'s `%2` and
//!    `%3`, and each `%15~j` of the unrolled `bb13`);
//! 2. `x` is a phi of a block that is no in-place loop, and every
//!    incoming value is not 0 (`%u.sroa.0.0.lcssa`,
//!    `%v.sroa.0.1.ph~k`);
//! 3. `x` is `lshr p, 1` of a two-word loop `L`, `p` one of its words:
//!    at pass `j`, `L` still runs, so bits `1 .. j - 1` of `s` are 0, and
//!    bit 0 too (the even fact); so are those bits of `p₀`, and `p₀ >> j`
//!    is not 0 when `p₀` is not 0. This holds under `L`'s own path facts
//!    (every header of `L`), on which `x` was made (`%6` and `%7`, read
//!    by `bb8`'s and `bb11~0`'s starts).
//!
//! The rule takes no other shape (a shift by more than one, the bit
//! tested on the other arm, a fact of another compare): no lifted loop
//! has one yet.

use super::{Count, Form};
use crate::llvm::{Bin, Block, Function, Op, Operand, Pred, Term};
use crate::relation::Header;

/// The most values deep [`nonzero`] reads.
const DEPTH: usize = 8;

/// The value `name` defines, if an instruction of `f` does.
pub(super) fn def<'a>(f: &'a Function, name: &str) -> Option<&'a Op> {
    f.blocks
        .iter()
        .flat_map(|b| &b.insts)
        .find(|i| i.name == name)
        .map(|i| &i.op)
}

/// `op` is `opcode a, k` with `a` a value and `k` the constant `k`: `a`.
pub(super) fn with(op: Option<&Op>, opcode: Bin, k: u32) -> Option<&str> {
    match op {
        Some(Op::Bin(b, Operand::Local(a), Operand::Const(c))) if *b == opcode && *c == k => {
            Some(a)
        }
        _ => None,
    }
}

/// `op` is `icmp eq a, 0`: `a`.
pub(super) fn is_zero(op: Option<&Op>) -> Option<&str> {
    match op {
        Some(Op::Icmp(Pred::Eq, Operand::Local(a), Operand::Const(0))) => Some(a),
        _ => None,
    }
}

/// A word of a loop block: its phi, its next value (`lshr phi, 1`) and
/// its start (the one value every entry edge gives).
pub(super) struct Word<'a> {
    pub(super) phi: &'a str,
    pub(super) next: &'a str,
    pub(super) start: &'a Operand,
    pub(super) width: u32,
}

/// The phis of `blk` that the back edge shifts right by one.
pub(super) fn words(blk: &Block) -> Vec<Word<'_>> {
    let local = |n: &str| blk.insts.iter().find(|i| i.name == n).map(|i| &i.op);
    blk.phis
        .iter()
        .filter_map(|p| {
            let (mut next, mut start) = (None, None);
            for (v, from) in &p.incoming {
                match (v, *from == blk.label) {
                    (Operand::Local(n), true) => next = Some(n.as_str()),
                    (v, false) if start.is_none_or(|s| s == v) => start = Some(v),
                    _ => return None,
                }
            }
            let next = next?;
            (with(local(next), Bin::Lshr, 1)? == p.name).then_some(Word {
                phi: &p.name,
                next,
                start: start?,
                width: p.width,
            })
        })
        .collect()
}

/// `blk` has a word the back edge shifts right by one: the form to read.
pub(super) fn shifts(blk: &Block) -> bool {
    !words(blk).is_empty()
}

/// A two-word loop: its words, in the order its `or` reads them.
struct Pair<'a> {
    words: [Word<'a>; 2],
}

/// The exit of loop block `blk`: the value `x` of `icmp eq (and x, 1), 0`,
/// the compare, when the loop goes on while it is true.
pub(super) fn exit(f: &Function, blk: &Block) -> Result<(String, String), String> {
    let Term::CondBr(Operand::Local(c), t, e) = &blk.term else {
        return Err(format!("`%{}` ends with no branch on a value", blk.label));
    };
    if *t != blk.label || *e == blk.label {
        return Err(format!(
            "`%{c}`: the exit's form is not one a lifted loop has yet (it leaves when the compare is true)"
        ));
    }
    let bit = is_zero(def(f, c)).and_then(|a| with(def(f, a), Bin::And, 1));
    match bit {
        Some(x) => Ok((c.clone(), x.to_string())),
        None => Err(format!("`%{c}` tests no bit 0 of a word")),
    }
}

/// The two words of `blk` whose next values `x` ors, if it does.
fn pair<'a>(f: &Function, blk: &'a Block, x: &str) -> Option<Pair<'a>> {
    let Some(Op::Bin(Bin::Or, Operand::Local(a), Operand::Local(b))) = def(f, x) else {
        return None;
    };
    let (mut first, mut second) = (None, None);
    for w in words(blk) {
        match w.next {
            n if n == a => first = Some(w),
            n if n == b => second = Some(w),
            _ => {}
        }
    }
    Some(Pair {
        words: [first?, second?],
    })
}

/// Why the path's `facts` make `or x₀, y₀` of `p` even, if they do.
fn even(f: &Function, p: &Pair, facts: &[(String, bool)]) -> Option<String> {
    let [x, y] = [p.words[0].start, p.words[1].start];
    facts.iter().find_map(|(g, taken)| {
        let s = with(def(f, is_zero(def(f, g))?), Bin::And, 1)?;
        let ok = *taken && matches!(def(f, s), Some(Op::Bin(Bin::Or, a, b)) if a == x && b == y);
        ok.then(|| format!("`%{g}` is true"))
    })
}

/// The count of loop block `blk` of `f` by this form, under `facts` (its
/// header's), with `headers` every loop's (fact 3 of the module doc).
pub(super) fn count(
    f: &Function,
    headers: &[Header],
    blk: &Block,
    facts: &[(String, bool)],
) -> Result<Count, String> {
    let (c, x) = exit(f, blk)?;
    let found = |n: u64, form: Form| Count {
        n,
        exit: c.clone(),
        form,
    };
    if let Some(w) = words(blk).into_iter().find(|w| w.phi == x) {
        let Some(why) = nonzero(f, headers, facts, w.start, DEPTH) else {
            let s = name(w.start);
            return Err(format!(
                "the start {s} of `%{}` is not known to be not 0",
                w.phi
            ));
        };
        let phi = w.phi.to_string();
        // the start is below 2^m: at most m passes (`bits`); 0 when a
        // sum fact makes the start 0 (`s <= 2`, #470: no run reaches the
        // loop, whose path has the start not 0), else at least 1
        let (m, sums) = super::bits::bits(f, w.start, w.width);
        let m = match sums.is_empty() {
            true => m.clamp(1, w.width),
            false => m.min(w.width),
        };
        let form = Form::Odd {
            phi,
            nonzero: why,
            bits: m,
            sums,
        };
        return Ok(found(u64::from(m), form));
    }
    let Some(p) = pair(f, blk, &x) else {
        return Err(format!(
            "`%{x}` is no word the loop shifts right by one, nor the `or` of two"
        ));
    };
    let Some(ev) = even(f, &p, facts) else {
        return Err(format!(
            "no fact makes the `or` of the starts of `%{x}` even"
        ));
    };
    let why = p
        .words
        .iter()
        .find_map(|w| nonzero(f, headers, facts, w.start, DEPTH));
    let Some(why) = why else {
        return Err(format!("no start of `%{x}`'s words is known to be not 0"));
    };
    let [a, b] = &p.words;
    let form = Form::OddOr {
        phis: [a.phi.to_string(), b.phi.to_string()],
        nonzero: why,
        even: ev,
    };
    Ok(found(u64::from(a.width.min(b.width)) - 1, form))
}

/// `b` jumps to itself: an in-place loop's block.
pub(super) fn looped(b: &Block) -> bool {
    match &b.term {
        Term::Br(l) => *l == b.label,
        Term::CondBr(_, t, e) => *t == b.label || *e == b.label,
        _ => false,
    }
}

/// An operand in words.
fn name(v: &Operand) -> String {
    match v {
        Operand::Local(n) => format!("`%{n}`"),
        Operand::Const(k) => format!("`{k}`"),
        Operand::Undef => "`undef`".to_string(),
    }
}

/// Why `v` is not 0 on a path with `facts`, if the module doc's facts
/// give it; `headers` gives a two-word loop's own facts.
fn nonzero(
    f: &Function,
    headers: &[Header],
    facts: &[(String, bool)],
    v: &Operand,
    depth: usize,
) -> Option<String> {
    let Operand::Local(x) = v else { return None };
    let depth = depth.checked_sub(1)?;
    // 1. the path took the false arm of `icmp eq x, 0`
    let fact = facts
        .iter()
        .find(|(c, taken)| !taken && is_zero(def(f, c)) == Some(x.as_str()));
    if let Some((c, _)) = fact {
        return Some(format!("`%{x}` (`%{c}` is false)"));
    }
    // 2. a phi of a block that is no in-place loop, each incoming not 0
    let phi = f.blocks.iter().find_map(|b| {
        let p = b.phis.iter().find(|p| p.name == *x)?;
        (!looped(b)).then_some(p)
    });
    if let Some(p) = phi {
        let each: Option<Vec<String>> = p
            .incoming
            .iter()
            .map(|(v, _)| nonzero(f, headers, facts, v, depth))
            .collect();
        return Some(format!("`%{x}` (a phi of {})", each?.join(" and ")));
    }
    // 3. the next value of a word of a two-word loop, under its facts
    let blk = f
        .blocks
        .iter()
        .find(|b| b.insts.iter().any(|i| i.name == *x))?;
    let (_, or) = exit(f, blk).ok()?;
    let p = pair(f, blk, &or)?;
    let w = p.words.iter().find(|w| w.next == x)?;
    let mut tops = headers
        .iter()
        .filter(|h| h.block == blk.label && h.iteration.is_none())
        .peekable();
    tops.peek()?;
    let mut why = None;
    for h in tops {
        even(f, &p, &h.facts)?;
        why = Some(nonzero(f, headers, &h.facts, w.start, depth)?);
    }
    Some(format!(
        "`%{x}` (`%{}` shifted in `%{}`, from {})",
        w.phi, blk.label, why?
    ))
}
