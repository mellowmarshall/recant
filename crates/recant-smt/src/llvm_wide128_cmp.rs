//! Comparisons, selections, small zero extensions and joins of four-word
//! `i128` values (#1211) in the checker's reading, written apart from
//! `recant_lift::wide128_cmp`: the lines of `q16::isqrt`'s loops, inlined
//! into `q16::sqrt_round` and `q16::sqrt`. Read after the local arrays'
//! rewrite (`crate::llvm_wide128_arith`). `Bj` is word `j` of the second
//! operand: `%b.wj`, or bits `32j` to `32j + 31` of a constant, printed
//! signed.
//!
//! - `%v = icmp PRED i128 %a, B` ([`Op::Icmp`], `PRED` `eq`, `ult`,
//!   `ugt`, or (#1224) `slt` or `sge`; `icmp ult` with a constant is
//!   [`Op::IcmpUlt`], the same lines):
//!   word `j` compares `from` (`%a.wj`) with `Bj` (`off` `j`, a constant's
//!   word in `c`). For `ult` and `ugt` (tag `T`, `lt` or `gt`): `%v.T0 =
//!   icmp PRED i32 from, B0`, then for `j` from 1 to 3 `%v.Tj`, `%v.eqj =
//!   icmp eq i32 from, Bj`, `%v.andj = and i1 %v.eqj, P` and `R = or i1
//!   %v.Tj, %v.andj`; `slt` (tag `lt`) compares words 0 to 2 by `ult`
//!   and word 3 by `slt`, `sge` (tag `ge`) word 0 by `uge`, words 1 and 2
//!   by `ugt` and word 3 by `sgt` ([`orders`]); for `eq`: `%v.eq0`, then
//!   `%v.eqj` and `R = and i1
//!   %v.eqj, P`. `P` is the word-0 compare for `j` = 1, else `%v.r(j-1)`;
//!   `R` is `%v.rj`, `%v` itself for `j` = 3.
//! - `%v = select i1 %c, i128 A, i128 B` ([`Op::Select`]): `%v.wj =
//!   select i1 %c, i32 Aj, i32 Bj` (a constant arm's words in `off` (A)
//!   and `c` (B)).
//! - `%v = zext [nneg] i32 %a to i128` ([`Op::Zext32`]): `%v.w0 = freeze
//!   i32 %a`, the others `and i32 %a, 0` (`off` 32).
//! - `%v = zext i1 %a to i128` ([`Op::Zext1`]): `%v.w0 = zext i1 %a to
//!   i32`, the others `and i32 %v.w0, 0` (`off` 32).
//! - `%v = phi i128 [ A, %l ], ...`: `%v.wj = phi i32 [ Aj, %l ], ...`, no
//!   group: a phi's words are the words of what it joins, the reading
//!   itself (each `i128` value is read through its words only).
//!
//! `crate::lift_wide128_cmp` proves each group but the phi.

use crate::llvm_wide128::{Group, Op, Wide, Word};

/// An `i128` operand token: a local's name, or a constant.
pub(crate) fn operand(t: &str) -> Option<Wide> {
    match t.strip_prefix('%') {
        Some(n) if !n.starts_with('"') => Some(Wide::Local(n.to_string())),
        Some(_) => None,
        None => t.parse::<i128>().ok().map(|c| Wide::Const(c as u128)),
    }
}

/// Word `j` of a constant operand (0 for a local or `undef`).
fn word_of(x: &Wide, j: u32) -> u32 {
    match x {
        Wide::Const(c) => of(*c, j),
        Wide::Local(_) | Wide::Undef => 0,
    }
}

/// Word `j` of a constant.
fn of(c: u128, j: u32) -> u32 {
    (c >> (32 * j)) as u32
}

/// The group of `%v = icmp PRED i128 %a, B`.
pub(crate) fn icmp(v: &str, pred: &str, a: &str, b: Wide) -> Group {
    let words = (0..4u32)
        .map(|j| Word {
            name: format!("{v}.w{j}"),
            from: format!("{a}.w{j}"),
            off: j,
            c: word_of(&b, j),
        })
        .collect();
    let op = match b {
        Wide::Const(k) if pred == "ult" => Op::IcmpUlt(k),
        b => Op::Icmp(pred.to_string(), b),
    };
    Group {
        op,
        value: v.to_string(),
        operand: a.to_string(),
        words,
    }
}

/// The group of `%v = select i1 %c, i128 A, i128 B`.
pub(crate) fn select(v: &str, c: &str, a: Wide, b: Wide) -> Group {
    let words = (0..4u32)
        .map(|j| Word {
            name: format!("{v}.w{j}"),
            from: c.to_string(),
            off: word_of(&a, j),
            c: word_of(&b, j),
        })
        .collect();
    Group {
        op: Op::Select(c.to_string(), a, b),
        value: v.to_string(),
        operand: c.to_string(),
        words,
    }
}

/// The group of `%v = zext [nneg] i1|i32 %a to i128` (`one`: of `i1`).
pub(crate) fn zext(v: &str, a: &str, one: bool) -> Group {
    let words = (0..4u32)
        .map(|j| Word {
            name: format!("{v}.w{j}"),
            from: match (j, one) {
                (1.., true) => format!("{v}.w0"),
                _ => a.to_string(),
            },
            off: if j == 0 { 0 } else { 32 },
            c: 0,
        })
        .collect();
    Group {
        op: if one { Op::Zext1 } else { Op::Zext32 },
        value: v.to_string(),
        operand: a.to_string(),
        words,
    }
}

/// The text of word `j` of an operand: `%b.wj`, a constant's word `k`
/// (its field), or `undef`.
fn arm(b: &Wide, j: usize, k: u32) -> String {
    match b {
        Wide::Local(b) => format!("%{b}.w{j}"),
        Wide::Const(_) => (k as i32).to_string(),
        Wide::Undef => "undef".to_string(),
    }
}

/// The 32-bit lines of a group of this module.
pub(crate) fn lines(g: &Group) -> Vec<String> {
    match &g.op {
        Op::Select(c, a, b) => g
            .words
            .iter()
            .enumerate()
            .map(|(j, w)| {
                format!(
                    "  %{} = select i1 %{c}, i32 {}, i32 {}",
                    w.name,
                    arm(a, j, w.off),
                    arm(b, j, w.c)
                )
            })
            .collect(),
        Op::Zext32 | Op::Zext1 => g
            .words
            .iter()
            .map(|w| match (w.off, &g.op) {
                (0, Op::Zext1) => format!("  %{} = zext i1 %{} to i32", w.name, w.from),
                (0, _) => format!("  %{} = freeze i32 %{}", w.name, w.from),
                _ => format!("  %{} = and i32 %{}, 0", w.name, w.from),
            })
            .collect(),
        Op::Icmp(p, b) => compare(g, p, b),
        Op::IcmpUlt(c) => compare(g, "ult", &Wide::Const(*c)),
        _ => Vec::new(),
    }
}

/// The tag of compare predicate `p` and its words' 32-bit predicates:
/// word 0, then words 1 and 2, then word 3 (#1224: a signed order is the
/// sign word's; `sge` holds of equal words, so word 0's is `uge`).
pub(crate) fn orders(p: &str) -> Option<(&'static str, [&'static str; 3])> {
    Some(match p {
        "eq" => ("eq", ["eq"; 3]),
        "ult" => ("lt", ["ult"; 3]),
        "ugt" => ("gt", ["ugt"; 3]),
        "slt" => ("lt", ["ult", "ult", "slt"]),
        "sge" => ("ge", ["uge", "ugt", "sgt"]),
        _ => return None,
    })
}

/// The lines of a compare group of predicate `p`, second operand `b`.
fn compare(g: &Group, p: &str, b: &Wide) -> Vec<String> {
    let v = &g.value;
    let Some((tag, ps)) = orders(p) else {
        return Vec::new();
    };
    let bw = |w: &Word| arm(b, w.off as usize, w.c);
    let w0 = &g.words[0];
    let mut out = vec![format!(
        "  %{v}.{tag}0 = icmp {} i32 %{}, {}",
        ps[0],
        w0.from,
        bw(w0)
    )];
    for (j, w) in g.words.iter().enumerate().skip(1) {
        let prev = match j {
            1 => format!("{v}.{tag}0"),
            _ => format!("{v}.r{}", j - 1),
        };
        let dst = match j {
            3 => v.clone(),
            _ => format!("{v}.r{j}"),
        };
        let (from, bj) = (&w.from, bw(w));
        if tag != "eq" {
            let pj = if j == 3 { ps[2] } else { ps[1] };
            out.push(format!("  %{v}.{tag}{j} = icmp {pj} i32 %{from}, {bj}"));
        }
        out.push(format!("  %{v}.eq{j} = icmp eq i32 %{from}, {bj}"));
        if tag == "eq" {
            out.push(format!("  %{dst} = and i1 %{v}.eq{j}, %{prev}"));
        } else {
            out.push(format!("  %{v}.and{j} = and i1 %{v}.eq{j}, %{prev}"));
            out.push(format!("  %{dst} = or i1 %{v}.{tag}{j}, %{v}.and{j}"));
        }
    }
    out
}

/// The 32-bit lines of `%v = phi i128 ...`, its entries `rest` (from the
/// first `[`), or why not.
pub(crate) fn phi(v: &str, rest: &str) -> Result<Vec<String>, String> {
    let bad = || format!("an `i128` phi entry of no value: `{rest}`");
    let mut entries = Vec::new();
    for e in rest.split(']').map(str::trim).filter(|e| !e.is_empty()) {
        let e = e.trim_start_matches(',').trim();
        let (x, l) = e
            .strip_prefix('[')
            .and_then(|e| e.split_once(','))
            .ok_or_else(bad)?;
        entries.push((operand(x.trim()).ok_or_else(bad)?, l.trim().to_string()));
    }
    Ok((0..4u32)
        .map(|j| {
            let es: Vec<String> = entries
                .iter()
                .map(|(x, l)| match x {
                    Wide::Local(a) => format!("[ %{a}.w{j}, {l} ]"),
                    Wide::Const(c) => format!("[ {}, {l} ]", of(*c, j) as i32),
                    Wide::Undef => unreachable!("operand rejects undef"),
                })
                .collect();
            format!("  %{v}.w{j} = phi i32 {}", es.join(", "))
        })
        .collect())
}
