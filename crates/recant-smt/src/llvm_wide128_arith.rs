//! The `i128` arithmetic of the checker's four-word reading (#1017),
//! written apart from `recant_lift::wide128_arith`: `poly1305::mac`'s tag
//! `(h0 | h1 << 26 | h2 << 52 | h3 << 78 | h4 << 104) + s`. Read after
//! the local arrays' rewrite (`crate::llvm_alloca`), whose forwarded
//! loads give a `zext` the stored `i64` it reads. Each line is a
//! [`Group`]; the flags `nuw`, `nsw`, `disjoint` only add poison and go.
//!
//! - `%v = zext i64 %a to i128` ([`Op::Zext`]): words 0 and 1 copy
//!   `%a.lo` and `%a.hi` (`off` 0: `freeze`), words 2 and 3 are 0 (`from`
//!   `%a.hi`, `off` 32: `and i32 %a.hi, 0`).
//! - `%v = shl i128 %a, K` ([`Op::Shl`]), `K = 32q + r`: word `j` is word
//!   `s = j - q` of `%a` shifted left by `r` (`off`), with the high `r`
//!   bits of word `s - 1` below it (`c` = `32 - r`, its shift right; 0
//!   when `r` is 0 or `s` is 0); a word under `%a`'s bottom (`j < q`) is
//!   0 (`from` `%a.w0`, `off` 32). Lines: `off` 32: `and i32 %a.w0, 0`;
//!   `off` 0: `freeze`; `c` 0: `shl i32 %from, off`; else `.t1 = shl i32
//!   %from, off`, `.t2 = lshr i32 %prev, c`, `or` of the two.
//! - `%v = or i128 %a, %b` ([`Op::Or`]): word `j` is `or i32 %from,
//!   %b.wK`, `from` a word of `%a`, `K` its `off`.
//! - `%v = add i128 %a, %b` ([`Op::Add`]): word `j` adds `from` (a word
//!   of `%a`) and `%b.wK` (`K` its `off`); with `c` 1 it adds the carry
//!   out of word `j - 1` too, through `.t1`. Every word but word 3 states
//!   its carry out, `.c` (`icmp ult` of the sum and `from` with no carry
//!   in; else `or` of `.t2 = icmp ult .t1, from` and `.t3 = icmp ult
//!   sum, .t1`) and `.z = zext i1 .c to i32`.
//!
//! - `%v = sub i128 C, %b` ([`Op::SubFrom`], #1224): word `j` is `Cj -
//!   from` (`from` `%b.wj`, `Cj` in `c`), less the borrow out of word `j -
//!   1` when `off` is 1 (through `.t1`); each word but word 3 states its
//!   borrow out `.b`, `icmp ugt from, Cj` (or of `.t2 = icmp ugt from, Cj`
//!   and `.t3 = icmp ult .t1, borrow in`), and `.z`.
//! - `%v = sdiv i128 %n, %d` ([`Op::Sdiv`], #1224): `%d` a `zext i32`
//!   value of this function, else refused by name
//!   (`crate::llvm_wide128_div`).
//!
//! An operand that is no local value after the rewrite (a fill's 0) is
//! refused by name. `crate::lift_wide128_arith` proves each group.

use crate::llvm_tail::assigned;
use crate::llvm_wide128::{Group, Op, Word};
use crate::llvm_wide128_cmp::operand;

/// Lines with their (1-based) line numbers.
type Numbered = Vec<(usize, String)>;

/// The flags the lines drop.
const FLAGS: [&str; 5] = ["nuw", "nsw", "disjoint", "nneg", "samesign"];

fn value(t: &str) -> Result<String, String> {
    match t.strip_prefix('%') {
        Some(n) if !n.starts_with('"') => Ok(n.to_string()),
        _ => Err(format!("an `i128` line of operand `{t}`, no value")),
    }
}

fn word(name: String, from: String, off: u32, c: u32) -> Word {
    Word { name, from, off, c }
}

fn group(op: Op, value: &str, operand: &str, words: Vec<Word>) -> Group {
    Group {
        op,
        value: value.to_string(),
        operand: operand.to_string(),
        words,
    }
}

/// The group of `%v = shl i128 %a, k` (`k < 128`).
fn shl(v: &str, a: &str, k: u32) -> Group {
    let (q, r) = (k / 32, k % 32);
    let words = (0..4u32)
        .map(|j| {
            let name = format!("{v}.w{j}");
            match j.checked_sub(q) {
                None => word(name, format!("{a}.w0"), 32, 0),
                Some(s) if r == 0 || s == 0 => word(name, format!("{a}.w{s}"), r, 0),
                Some(s) => word(name, format!("{a}.w{s}"), r, 32 - r),
            }
        })
        .collect();
    group(Op::Shl(k), v, a, words)
}

/// The `i128` locals of a function defined by `sext i32`, `zext i64` and
/// `zext i32 ... to i128`, in that order.
type Defined = [std::collections::BTreeSet<String>; 3];

/// The group of `i128` line `text`, `None` for any other line, or why it
/// is refused; `defined` records the `sext i32`, `zext i64` and `zext
/// i32` values.
fn read(text: &str, defined: &mut Defined) -> Result<Option<Group>, String> {
    let [sext32, zext64, zext32] = defined;
    let Some((v, rhs)) = assigned(text) else {
        return Ok(None);
    };
    let spaced = rhs.replace(',', " ");
    let t: Vec<&str> = spaced
        .split_whitespace()
        .filter(|w| !FLAGS.contains(w))
        .collect();
    let g = match t.as_slice() {
        ["zext", "i64", a, "to", "i128"] => {
            let a = value(a)?;
            zext64.insert(v.clone());
            let ws = [("lo", 0), ("hi", 0), ("hi", 32), ("hi", 32)]
                .iter()
                .enumerate()
                .map(|(j, (h, off))| word(format!("{v}.w{j}"), format!("{a}.{h}"), *off, 0))
                .collect();
            group(Op::Zext, &v, &a, ws)
        }
        ["sext", "i64", a, "to", "i128"] => {
            let a = value(a)?;
            let ws = [("lo", 0), ("hi", 0), ("hi", 31), ("hi", 31)]
                .iter()
                .enumerate()
                .map(|(j, (h, off))| word(format!("{v}.w{j}"), format!("{a}.{h}"), *off, 0))
                .collect();
            group(Op::Sext, &v, &a, ws)
        }
        ["sext", "i32", a, "to", "i128"] => {
            let a = value(a)?;
            sext32.insert(v.clone());
            let ws = [0, 31, 31, 31]
                .iter()
                .enumerate()
                .map(|(j, off)| word(format!("{v}.w{j}"), a.clone(), *off, 0))
                .collect();
            group(Op::Sext32, &v, &a, ws)
        }
        ["mul", "i128", a, b] if b.starts_with('%') => {
            let (a, b) = (value(a)?, value(b)?);
            if sext32.contains(&a) && sext32.contains(&b) {
                crate::llvm_wide128_mul::group_pair(&v, &a, &b)
            } else if zext64.contains(&a) && zext64.contains(&b) {
                crate::llvm_wide128_mul::group_u64_pair(&v, &a, &b)
            } else {
                crate::llvm_wide128_mul::group_gen(&v, &a, &b)
            }
        }
        ["mul", "i128", a, c] => {
            let a = value(a)?;
            match c.parse::<i128>() {
                Ok(c) => crate::llvm_wide128_mul::group(&v, &a, c as u128),
                Err(_) => return Err(format!("an `i128` product by `{c}`")),
            }
        }
        ["shl", "i128", a, k] => {
            let a = value(a)?;
            match k.parse::<u32>() {
                Ok(k) if k < 128 => shl(&v, &a, k),
                _ => return Err(format!("an `i128` shift by `{k}`")),
            }
        }
        [op @ ("lshr" | "ashr"), "i128", a, b] if b.starts_with('%') => {
            let (a, b) = (value(a)?, value(b)?);
            if !zext32.contains(&b) {
                return Err(format!(
                    "a `{op} i128` by `%{b}`, no `zext i32` value (one word, below 2^32)"
                ));
            }
            crate::llvm_wide128_shift::var_group(&v, &a, &b, *op == "ashr")
        }
        ["or", "i128", a, b] => {
            let (a, b) = (value(a)?, value(b)?);
            let ws = (0..4u32)
                .map(|j| word(format!("{v}.w{j}"), format!("{a}.w{j}"), j, 0))
                .collect();
            group(Op::Or(b), &v, &a, ws)
        }
        ["add", "i128", a, b] if b.starts_with('%') => {
            let (a, b) = (value(a)?, value(b)?);
            let ws = (0..4u32)
                .map(|j| {
                    word(
                        format!("{v}.w{j}"),
                        format!("{a}.w{j}"),
                        j,
                        u32::from(j > 0),
                    )
                })
                .collect();
            group(Op::Add(b), &v, &a, ws)
        }
        ["add", "i128", a, c] => {
            let a = value(a)?;
            let c = c
                .parse::<i128>()
                .map_err(|_| format!("an `i128` sum with `{c}`"))? as u128;
            let ws = (0..4u32)
                .map(|j| {
                    word(
                        format!("{v}.w{j}"),
                        format!("{a}.w{j}"),
                        u32::from(j > 0),
                        (c >> (32 * j)) as u32,
                    )
                })
                .collect();
            group(Op::AddConst(c), &v, &a, ws)
        }
        [
            "icmp",
            p @ ("eq" | "ult" | "ugt" | "slt" | "sge"),
            "i128",
            a,
            b,
        ] => {
            let a = value(a)?;
            let b = operand(b).ok_or_else(|| format!("an `i128` compare with `{b}`"))?;
            crate::llvm_wide128_cmp::icmp(&v, p, &a, b)
        }
        ["sub", "i128", c, b] if !c.starts_with('%') => {
            let b = value(b)?;
            let c = c
                .parse::<i128>()
                .map_err(|_| format!("an `i128` difference from `{c}`"))?
                as u128;
            let ws = (0..4u32)
                .map(|j| {
                    word(
                        format!("{v}.w{j}"),
                        format!("{b}.w{j}"),
                        u32::from(j > 0),
                        (c >> (32 * j)) as u32,
                    )
                })
                .collect();
            group(Op::SubFrom(c), &v, &b, ws)
        }
        ["sdiv", "i128", n, d] => {
            let (n, d) = (value(n)?, value(d)?);
            if zext32.contains(&d) {
                crate::llvm_wide128_div::group(&v, &n, &d)
            } else {
                crate::llvm_wide128_div::group_gen(&v, &n, &d)
            }
        }
        ["freeze", "i128", a] => {
            let a = value(a)?;
            let ws = (0..4u32)
                .map(|j| word(format!("{v}.w{j}"), format!("{a}.w{j}"), 0, 0))
                .collect();
            group(Op::Freeze, &v, &a, ws)
        }
        [
            "tail",
            "call",
            "i128",
            "@llvm.abs.i128(i128",
            a,
            "i1",
            "false)",
        ] => {
            let a = value(a)?;
            let ws = (0..4u32)
                .map(|j| {
                    word(
                        format!("{v}.w{j}"),
                        format!("{a}.w{j}"),
                        u32::from(j > 0),
                        0,
                    )
                })
                .collect();
            group(Op::Abs, &v, &a, ws)
        }
        ["sub", "i128", a, b] => {
            let (a, b) = (value(a)?, value(b)?);
            let ws = (0..4u32)
                .map(|j| {
                    word(
                        format!("{v}.w{j}"),
                        format!("{a}.w{j}"),
                        j,
                        u32::from(j > 0),
                    )
                })
                .collect();
            group(Op::Sub(b), &v, &a, ws)
        }
        ["zext", w @ ("i1" | "i32"), a, "to", "i128"] => {
            if *w == "i32" {
                zext32.insert(v.clone());
            }
            crate::llvm_wide128_cmp::zext(&v, &value(a)?, *w == "i1")
        }
        ["select", "i1", c, "i128", "undef", "i128", b] => {
            let (c, b) = (value(c)?, value(b)?);
            crate::llvm_wide128_cmp::select(
                &v,
                &c,
                crate::llvm_wide128::Wide::Undef,
                crate::llvm_wide128::Wide::Local(b),
            )
        }
        ["select", "i1", c, "i128", a, "i128", b] => {
            let c = value(c)?;
            match (operand(a), operand(b)) {
                (Some(a), Some(b)) => crate::llvm_wide128_cmp::select(&v, &c, a, b),
                _ => return Err(format!("an `i128` select of `{a}` and `{b}`")),
            }
        }
        _ => return Ok(None),
    };
    Ok(Some(g))
}

/// The word of `%a` before word `from` (`%a.wK` to `%a.wK-1`).
fn prev(a: &str, from: &str) -> String {
    let k = from
        .strip_prefix(a)
        .and_then(|s| s.strip_prefix(".w"))
        .and_then(|k| k.parse::<u32>().ok())
        .unwrap_or(0);
    format!("{a}.w{}", k.saturating_sub(1))
}

/// The 32-bit lines of group `g` of this module.
pub(crate) fn lines(g: &Group) -> Vec<String> {
    match &g.op {
        Op::Mul(c) => return crate::llvm_wide128_mul::lines(g, *c),
        Op::MulPair(b) => return crate::llvm_wide128_mul::lines_pair(g, b),
        Op::MulU64Pair(b) => return crate::llvm_wide128_mul::lines_u64_pair(g, b),
        Op::MulGen(b) => return crate::llvm_wide128_mul::lines_gen(g, b),
        Op::IcmpUlt(_) | Op::Icmp(..) | Op::Select(..) | Op::Zext32 | Op::Zext1 => {
            return crate::llvm_wide128_cmp::lines(g);
        }
        Op::Sub(b) => return sub_lines(g, b),
        Op::SubFrom(_) => return sub_from_lines(g),
        Op::Sdiv(_) => return crate::llvm_wide128_div::lines(g),
        Op::SdivGen(_) => return crate::llvm_wide128_div::lines_gen(g),
        Op::Abs => return crate::llvm_wide128_div::abs_lines(g),
        Op::LshrVar(_) | Op::AshrVar(_) => return crate::llvm_wide128_shift::var_lines(g),
        _ => {}
    }
    let mut out = Vec::new();
    for (j, w) in g.words.iter().enumerate() {
        let (n, from) = (&w.name, &w.from);
        match &g.op {
            Op::Freeze => out.push(format!("  %{n} = freeze i32 %{from}")),
            Op::Sext | Op::Sext32 => match (w.off, w.c) {
                (0, 0) => out.push(format!("  %{n} = freeze i32 %{from}")),
                (31, 0) => out.push(format!("  %{n} = ashr i32 %{from}, 31")),
                _ => {}
            },
            Op::Zext | Op::Shl(_) => match (w.off, w.c) {
                (32, _) => out.push(format!("  %{n} = and i32 %{from}, 0")),
                (0, _) => out.push(format!("  %{n} = freeze i32 %{from}")),
                (off, 0) => out.push(format!("  %{n} = shl i32 %{from}, {off}")),
                (off, c) => {
                    let below = prev(&g.operand, from);
                    out.push(format!("  %{n}.t1 = shl i32 %{from}, {off}"));
                    out.push(format!("  %{n}.t2 = lshr i32 %{below}, {c}"));
                    out.push(format!("  %{n} = or i32 %{n}.t1, %{n}.t2"));
                }
            },
            Op::Or(b) => out.push(format!("  %{n} = or i32 %{from}, %{b}.w{}", w.off)),
            Op::Add(b) => {
                let bw = format!("{b}.w{}", w.off);
                if w.c == 0 {
                    out.push(format!("  %{n} = add i32 %{from}, %{bw}"));
                    if j < 3 {
                        out.push(format!("  %{n}.c = icmp ult i32 %{n}, %{from}"));
                    }
                } else {
                    let carry = format!("{}.w{}.z", g.value, j.saturating_sub(1));
                    out.push(format!("  %{n}.t1 = add i32 %{from}, %{bw}"));
                    out.push(format!("  %{n} = add i32 %{n}.t1, %{carry}"));
                    if j < 3 {
                        out.push(format!("  %{n}.t2 = icmp ult i32 %{n}.t1, %{from}"));
                        out.push(format!("  %{n}.t3 = icmp ult i32 %{n}, %{n}.t1"));
                        out.push(format!("  %{n}.c = or i1 %{n}.t2, %{n}.t3"));
                    }
                }
                if j < 3 {
                    out.push(format!("  %{n}.z = zext i1 %{n}.c to i32"));
                }
            }
            Op::AddConst(_) => {
                let cj = w.c as i32;
                if w.off == 0 {
                    out.push(format!("  %{n} = add i32 %{from}, {cj}"));
                    if j < 3 {
                        out.push(format!("  %{n}.c = icmp ult i32 %{n}, %{from}"));
                    }
                } else {
                    let carry = format!("{}.w{}.z", g.value, j.saturating_sub(1));
                    out.push(format!("  %{n}.t1 = add i32 %{from}, {cj}"));
                    out.push(format!("  %{n} = add i32 %{n}.t1, %{carry}"));
                    if j < 3 {
                        out.push(format!("  %{n}.t2 = icmp ult i32 %{n}.t1, %{from}"));
                        out.push(format!("  %{n}.t3 = icmp ult i32 %{n}, %{n}.t1"));
                        out.push(format!("  %{n}.c = or i1 %{n}.t2, %{n}.t3"));
                    }
                }
                if j < 3 {
                    out.push(format!("  %{n}.z = zext i1 %{n}.c to i32"));
                }
            }
            _ => {}
        }
    }
    out
}

/// The lines of `sub` group `g`, second operand `%b`: word `j` is `from -
/// %b.wK` (`K` its `off`), less the borrow out of word `j - 1` when `c`
/// is 1 (through `.t1`); every word but word 3 states its borrow out,
/// `.b` (`icmp ult` of `from` and `%b.wK`, with a borrow in `or` of `.t2
/// = icmp ult from, %b.wK` and `.t3 = icmp ult .t1, borrow in`), and `.z
/// = zext i1 .b to i32`.
fn sub_lines(g: &Group, b: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (j, w) in g.words.iter().enumerate() {
        let (n, from) = (&w.name, &w.from);
        let bw = format!("{b}.w{}", w.off);
        if w.c == 0 {
            out.push(format!("  %{n} = sub i32 %{from}, %{bw}"));
            if j < 3 {
                out.push(format!("  %{n}.b = icmp ult i32 %{from}, %{bw}"));
            }
        } else {
            let borrow = format!("{}.w{}.z", g.value, j.saturating_sub(1));
            out.push(format!("  %{n}.t1 = sub i32 %{from}, %{bw}"));
            out.push(format!("  %{n} = sub i32 %{n}.t1, %{borrow}"));
            if j < 3 {
                out.push(format!("  %{n}.t2 = icmp ult i32 %{from}, %{bw}"));
                out.push(format!("  %{n}.t3 = icmp ult i32 %{n}.t1, %{borrow}"));
                out.push(format!("  %{n}.b = or i1 %{n}.t2, %{n}.t3"));
            }
        }
        if j < 3 {
            out.push(format!("  %{n}.z = zext i1 %{n}.b to i32"));
        }
    }
    out
}

/// The lines of `sub i128 C, %b` group `g` (module docs): the constant's
/// words printed signed.
fn sub_from_lines(g: &Group) -> Vec<String> {
    let mut out = Vec::new();
    for (j, w) in g.words.iter().enumerate() {
        let (n, from, cj) = (&w.name, &w.from, w.c as i32);
        if w.off == 0 {
            out.push(format!("  %{n} = sub i32 {cj}, %{from}"));
            if j < 3 {
                out.push(format!("  %{n}.b = icmp ugt i32 %{from}, {cj}"));
            }
        } else {
            let borrow = format!("{}.w{}.z", g.value, j.saturating_sub(1));
            out.push(format!("  %{n}.t1 = sub i32 {cj}, %{from}"));
            out.push(format!("  %{n} = sub i32 %{n}.t1, %{borrow}"));
            if j < 3 {
                out.push(format!("  %{n}.t2 = icmp ugt i32 %{from}, {cj}"));
                out.push(format!("  %{n}.t3 = icmp ult i32 %{n}.t1, %{borrow}"));
                out.push(format!("  %{n}.b = or i1 %{n}.t2, %{n}.t3"));
            }
        }
        if j < 3 {
            out.push(format!("  %{n}.z = zext i1 %{n}.b to i32"));
        }
    }
    out
}

/// The lines `numbered` after the local arrays' rewrite, each `i128` line
/// of the module docs as its group's 32-bit lines of the same number, and
/// the groups; `Err` at the first line refused.
pub(crate) fn lanes(numbered: &[(usize, String)]) -> Result<(Numbered, Vec<Group>), String> {
    let (mut out, mut groups) = (Vec::with_capacity(numbered.len()), Vec::new());
    let mut defined = Defined::default();
    for (n, raw) in numbered {
        let text = crate::llvm_tail::text(raw).unwrap_or_default();
        if let Some((v, rhs)) = assigned(text.trim())
            && let Some(rest) = rhs.strip_prefix("phi i128 ")
        {
            let ls =
                crate::llvm_wide128_cmp::phi(&v, rest).map_err(|e| format!("line {n}: {e}"))?;
            out.extend(ls.into_iter().map(|l| (*n, l)));
            continue;
        }
        match read(text.trim(), &mut defined).map_err(|e| format!("line {n}: {e}"))? {
            Some(g) => {
                out.extend(lines(&g).into_iter().map(|l| (*n, l)));
                groups.push(g);
            }
            None => out.push((*n, raw.clone())),
        }
    }
    Ok((out, groups))
}

/// The body lines of function `@symbol` of `ir` after every pass before
/// the four-word reading reads them (#1017): the inliner, the walk or the
/// tagged slot's join (`crate::llvm_tag_join`, #1211), the four-word
/// lines (`crate::llvm_wide128::lanes`), the fold (`crate::llvm_trip_fold`,
/// on a 32-bit target), the local arrays' rewrite (`crate::llvm_alloca`),
/// then this module's lines, numbered from the `define` line's next. The
/// lifter writes the same lines apart (`recant_lift::wide128_arith`).
pub fn lowered(ir: &str, symbol: &str) -> Result<Vec<(usize, String)>, String> {
    let target = crate::llvm_ir::gate(ir)?.target();
    let text = crate::llvm_inline::inlined(ir, symbol)?;
    let numbered: Vec<(usize, String)> = (2..).zip(text[1..].iter().cloned()).collect();
    let numbered = match crate::llvm_fixed::rewrite(ir, &text[0], &numbered, target)? {
        Some(walked) => walked,
        None => crate::llvm_tag_join::rewrite(&text[0], &numbered, target)?.unwrap_or(numbered),
    };
    let (numbered, _) = crate::llvm_wide128::lanes(&numbered, target)?;
    let folded = match target.bits() {
        32 => crate::llvm_trip_fold::fold(&text[0], &numbered, true)?,
        _ => None,
    };
    let (lines, left) =
        crate::llvm_alloca::rewrite(&text[0], folded.as_ref().unwrap_or(&numbered), target)?;
    if let Some((n, why)) = left.iter().next() {
        return Err(format!("line {n}: {why}"));
    }
    Ok(lanes(&lines)?.0)
}
