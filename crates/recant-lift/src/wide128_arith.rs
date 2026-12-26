//! The four-word reading's arithmetic (#1017, `crate::wide128`): the
//! `i128` lines of `poly1305::mac`'s tag, `(h0 | h1 << 26 | h2 << 52 | h3
//! << 78 | h4 << 104) + s` of its five `i64` limbs `hi`. They are read
//! after the local arrays' pass (`crate::local`), which forwards the loads
//! of `%h`'s words: a `zext` then reads the two words of the value stored.
//!
//! With `%a.wj` word `j` of an `i128` value and `%a.lo`, `%a.hi` the words
//! of an `i64` value (`crate::two64`), each line is these 32-bit lines (the
//! flags `nuw`, `nsw` and `disjoint` only add poison, and go):
//!
//! ```text
//! %v = zext i64 %a to i128:  %v.w0 = freeze i32 %a.lo
//!                            %v.w1 = freeze i32 %a.hi
//!                            %v.w2 = and i32 %a.hi, 0;  %v.w3 the same
//! %v = shl i128 %a, K:       K = 32q + r; word j (in order):
//!   j < q:                   %v.wj = and i32 %a.w0, 0
//!   r = 0:                   %v.wj = freeze i32 %a.w(j-q)
//!   j = q, r > 0:            %v.wj = shl i32 %a.w0, r
//!   j > q, r > 0:            %v.wj.t1 = shl i32 %a.w(j-q), r
//!                            %v.wj.t2 = lshr i32 %a.w(j-q-1), 32 - r
//!                            %v.wj = or i32 %v.wj.t1, %v.wj.t2
//! %v = or i128 %a, %b:       %v.wj = or i32 %a.wj, %b.wj
//! %v = add i128 %a, %b:      %v.w0 = add i32 %a.w0, %b.w0
//!                            %v.w0.c = icmp ult i32 %v.w0, %a.w0
//!                            %v.w0.z = zext i1 %v.w0.c to i32
//!   j = 1, 2:                %v.wj.t1 = add i32 %a.wj, %b.wj
//!                            %v.wj = add i32 %v.wj.t1, %v.w(j-1).z
//!                            %v.wj.t2 = icmp ult i32 %v.wj.t1, %a.wj
//!                            %v.wj.t3 = icmp ult i32 %v.wj, %v.wj.t1
//!                            %v.wj.c = or i1 %v.wj.t2, %v.wj.t3
//!                            %v.wj.z = zext i1 %v.wj.c to i32
//!   j = 3:                   %v.w3.t1 = add i32 %a.w3, %b.w3
//!                            %v.w3 = add i32 %v.w3.t1, %v.w2.z
//! %v = lshr/ashr i128 %a, %b (%b a tracked zext i32 local, %b != %a):
//!                            7-stage total mask-XOR barrel shifter (crate::wide128_shift)
//! ```
//!
//! The carry out of word `j` is 1 exactly when the sum of its words and
//! the carry in wraps: the two sums of a word cannot both wrap. An operand
//! that is a constant after the pass (a forwarded fill's 0) is refused by
//! name. recant-smt writes the same lines apart (`llvm_wide128_arith`) and
//! proves each line's words against its 128-bit reading
//! (`lift_wide128_arith`).

use crate::wide128::word;
use crate::wide128_cmp::{Words, icmp, phi, select, select_undef, words};

/// The `i128` locals defined by `sext i32`, `zext i64` and `zext i32`.
#[derive(Default)]
struct Sets {
    sext32: std::collections::BTreeSet<String>,
    zext64: std::collections::BTreeSet<String>,
    zext32: std::collections::BTreeSet<String>,
}

/// The flags the lines drop (each only adds poison).
const FLAGS: [&str; 5] = ["nuw", "nsw", "disjoint", "nneg", "samesign"];

/// A local operand `%a` (unquoted) of the line, or why not.
fn local(t: &str) -> Result<&str, String> {
    t.strip_prefix('%')
        .filter(|n| !n.starts_with('"'))
        .ok_or_else(|| format!("an `i128` line of operand `{t}`, no value"))
}

/// The 32-bit lines of `%v = shl i128 %a, k` (`k < 128`).
fn shl(v: &str, a: &str, k: u32) -> Vec<String> {
    let (q, r) = (k / 32, k % 32);
    let mut out = Vec::new();
    for j in 0..4 {
        let to = word(v, j);
        match j.checked_sub(q) {
            None => out.push(format!("  %{to} = and i32 %{}, 0", word(a, 0))),
            Some(s) if r == 0 => out.push(format!("  %{to} = freeze i32 %{}", word(a, s))),
            Some(0) => out.push(format!("  %{to} = shl i32 %{}, {r}", word(a, 0))),
            Some(s) => {
                out.push(format!("  %{to}.t1 = shl i32 %{}, {r}", word(a, s)));
                out.push(format!(
                    "  %{to}.t2 = lshr i32 %{}, {}",
                    word(a, s - 1),
                    32 - r
                ));
                out.push(format!("  %{to} = or i32 %{to}.t1, %{to}.t2"));
            }
        }
    }
    out
}

/// The 32-bit lines of `%v = add i128 %a, %b`.
fn add(v: &str, a: &str, b: &str) -> Vec<String> {
    let (w, x, y) = (|j| word(v, j), |j| word(a, j), |j| word(b, j));
    let mut out = vec![
        format!("  %{} = add i32 %{}, %{}", w(0), x(0), y(0)),
        format!("  %{}.c = icmp ult i32 %{}, %{}", w(0), w(0), x(0)),
        format!("  %{}.z = zext i1 %{}.c to i32", w(0), w(0)),
    ];
    for j in 1..4 {
        let t = w(j);
        out.push(format!("  %{t}.t1 = add i32 %{}, %{}", x(j), y(j)));
        out.push(format!("  %{t} = add i32 %{t}.t1, %{}.z", w(j - 1)));
        if j < 3 {
            out.push(format!("  %{t}.t2 = icmp ult i32 %{t}.t1, %{}", x(j)));
            out.push(format!("  %{t}.t3 = icmp ult i32 %{t}, %{t}.t1"));
            out.push(format!("  %{t}.c = or i1 %{t}.t2, %{t}.t3"));
            out.push(format!("  %{t}.z = zext i1 %{t}.c to i32"));
        }
    }
    out
}

/// The 32-bit lines of `%v = add i128 %a, C`.
fn add_const(v: &str, a: &str, c: u128) -> Vec<String> {
    let (w, x) = (|j| word(v, j), |j| word(a, j));
    let cj = |j: u32| ((c >> (32 * j)) as u32) as i32;
    let mut out = vec![
        format!("  %{} = add i32 %{}, {}", w(0), x(0), cj(0)),
        format!("  %{}.c = icmp ult i32 %{}, %{}", w(0), w(0), x(0)),
        format!("  %{}.z = zext i1 %{}.c to i32", w(0), w(0)),
    ];
    for j in 1..4 {
        let t = w(j);
        out.push(format!("  %{t}.t1 = add i32 %{}, {}", x(j), cj(j)));
        out.push(format!("  %{t} = add i32 %{t}.t1, %{}.z", w(j - 1)));
        if j < 3 {
            out.push(format!("  %{t}.t2 = icmp ult i32 %{t}.t1, %{}", x(j)));
            out.push(format!("  %{t}.t3 = icmp ult i32 %{t}, %{t}.t1"));
            out.push(format!("  %{t}.c = or i1 %{t}.t2, %{t}.t3"));
            out.push(format!("  %{t}.z = zext i1 %{t}.c to i32"));
        }
    }
    out
}

/// The 32-bit lines of `%v = sub i128 A, %b`: the words' differences
/// with the borrow out of each word but the top one (`.b`, `.z`). `A` is
/// a local's words or a constant's (#1224); with a constant the borrow
/// is `%b.wj` above `Aj` (`icmp ugt`, so no line compares a constant with
/// a value).
fn sub(v: &str, a: &Words, b: &str) -> Vec<String> {
    let (w, x, y) = (|j| word(v, j), |j| a.at(j), |j| format!("%{}", word(b, j)));
    let below = |j: u32| match a {
        Words::Local(_) => format!("icmp ult i32 {}, {}", x(j), y(j)),
        Words::Const(_) => format!("icmp ugt i32 {}, {}", y(j), x(j)),
    };
    let mut out = vec![
        format!("  %{} = sub i32 {}, {}", w(0), x(0), y(0)),
        format!("  %{}.b = {}", w(0), below(0)),
        format!("  %{}.z = zext i1 %{}.b to i32", w(0), w(0)),
    ];
    for j in 1..4 {
        let t = w(j);
        out.push(format!("  %{t}.t1 = sub i32 {}, {}", x(j), y(j)));
        out.push(format!("  %{t} = sub i32 %{t}.t1, %{}.z", w(j - 1)));
        if j < 3 {
            out.push(format!("  %{t}.t2 = {}", below(j)));
            out.push(format!("  %{t}.t3 = icmp ult i32 %{t}.t1, %{}.z", w(j - 1)));
            out.push(format!("  %{t}.b = or i1 %{t}.t2, %{t}.t3"));
            out.push(format!("  %{t}.z = zext i1 %{t}.b to i32"));
        }
    }
    out
}

/// The 32-bit lines of line `text`, `None` when it is no such `i128`
/// line, or why it is refused. `sext32`, `zext64` and `zext32` record
/// `i128` locals defined by `sext i32`, `zext i64` and `zext i32 ... to
/// i128`.
fn expand(text: &str, sets: &mut Sets) -> Result<Option<Vec<String>>, String> {
    let Sets {
        sext32,
        zext64,
        zext32,
    } = sets;
    let Some((v, rhs)) = crate::line::assignment(text) else {
        return Ok(None);
    };
    let spaced = rhs.replace(',', " ");
    let w: Vec<&str> = spaced
        .split_whitespace()
        .filter(|t| !FLAGS.contains(t))
        .collect();
    let lines = match w[..] {
        ["zext", "i64", a, "to", "i128"] => {
            let a = local(a)?;
            zext64.insert(v.clone());
            let mut out = vec![
                format!("  %{} = freeze i32 %{a}.lo", word(&v, 0)),
                format!("  %{} = freeze i32 %{a}.hi", word(&v, 1)),
            ];
            out.extend((2..4).map(|j| format!("  %{} = and i32 %{a}.hi, 0", word(&v, j))));
            out
        }
        ["sext", "i64", a, "to", "i128"] => {
            let a = local(a)?;
            vec![
                format!("  %{} = freeze i32 %{a}.lo", word(&v, 0)),
                format!("  %{} = freeze i32 %{a}.hi", word(&v, 1)),
                format!("  %{} = ashr i32 %{a}.hi, 31", word(&v, 2)),
                format!("  %{} = ashr i32 %{a}.hi, 31", word(&v, 3)),
            ]
        }
        ["sext", "i32", a, "to", "i128"] => {
            let a = local(a)?;
            sext32.insert(v.clone());
            vec![
                format!("  %{} = freeze i32 %{a}", word(&v, 0)),
                format!("  %{} = ashr i32 %{a}, 31", word(&v, 1)),
                format!("  %{} = ashr i32 %{a}, 31", word(&v, 2)),
                format!("  %{} = ashr i32 %{a}, 31", word(&v, 3)),
            ]
        }
        ["mul", "i128", a, b] if b.starts_with('%') => {
            let (a, b) = (local(a)?, local(b)?);
            if sext32.contains(a) && sext32.contains(b) {
                crate::wide128_mul::mul_sext32(&v, a, b)
            } else if zext64.contains(a) && zext64.contains(b) {
                crate::wide128_mul::mul_zext64(&v, a, b)
            } else {
                crate::wide128_mul::mul_pair(&v, a, b)
            }
        }
        ["mul", "i128", a, c] => match c.parse::<i128>() {
            Ok(c) => crate::wide128_mul::mul(&v, local(a)?, c as u128),
            Err(_) => return Err(format!("an `i128` product by `{c}`")),
        },
        ["shl", "i128", a, k] => match k.parse::<u32>() {
            Ok(k) if k < 128 => shl(&v, local(a)?, k),
            _ => return Err(format!("an `i128` shift by `{k}`")),
        },
        [op @ ("lshr" | "ashr"), "i128", a, b] if b.starts_with('%') => {
            let (a, b) = (local(a)?, local(b)?);
            if !zext32.contains(b) {
                return Err(format!(
                    "a `{op} i128` by `%{b}`, no `zext i32` value (one word, below 2^32)"
                ));
            }
            if op == "ashr" {
                crate::wide128_shift::ashr_var(&v, a, b)
            } else {
                crate::wide128_shift::lshr_var(&v, a, b)
            }
        }
        ["or", "i128", a, b] => {
            let (a, b) = (local(a)?, local(b)?);
            (0..4)
                .map(|j| {
                    format!(
                        "  %{} = or i32 %{}, %{}",
                        word(&v, j),
                        word(a, j),
                        word(b, j)
                    )
                })
                .collect()
        }
        ["add", "i128", a, b] if b.starts_with('%') => add(&v, local(a)?, local(b)?),
        ["add", "i128", a, c] => match c.parse::<i128>() {
            Ok(c) => add_const(&v, local(a)?, c as u128),
            Err(_) => return Err(format!("an `i128` sum with `{c}`")),
        },
        [
            "icmp",
            p @ ("eq" | "ult" | "ugt" | "slt" | "sge"),
            "i128",
            a,
            b,
        ] => match words(b) {
            Some(b) => icmp(&v, p, local(a)?, &b),
            None => return Err(format!("an `i128` compare with `{b}`")),
        },
        ["sub", "i128", a, b] => match words(a) {
            Some(x) => sub(&v, &x, local(b)?),
            None => return Err(format!("an `i128` difference from `{a}`")),
        },
        ["sdiv", "i128", a, b] => {
            let (a, b) = (local(a)?, local(b)?);
            if zext32.contains(b) {
                crate::wide128_div::sdiv(&v, a, b)
            } else {
                crate::wide128_div::sdiv4(&v, a, b)
            }
        }
        ["freeze", "i128", a] => {
            let a = local(a)?;
            (0..4)
                .map(|j| format!("  %{} = freeze i32 %{}", word(&v, j), word(a, j)))
                .collect()
        }
        [
            "tail",
            "call",
            "i128",
            "@llvm.abs.i128(i128",
            a,
            "i1",
            "false)",
        ] => crate::wide128_div::abs_lines(&v, local(a)?, ("s", "n", "x", "w")),
        ["zext", "i32", a, "to", "i128"] => {
            let a = local(a)?;
            zext32.insert(v.clone());
            let mut out = vec![format!("  %{} = freeze i32 %{a}", word(&v, 0))];
            out.extend((1..4).map(|j| format!("  %{} = and i32 %{a}, 0", word(&v, j))));
            out
        }
        ["zext", "i1", a, "to", "i128"] => {
            let (a, w0) = (local(a)?, word(&v, 0));
            let mut out = vec![format!("  %{w0} = zext i1 %{a} to i32")];
            out.extend((1..4).map(|j| format!("  %{} = and i32 %{w0}, 0", word(&v, j))));
            out
        }
        ["select", "i1", c, "i128", "undef", "i128", b] => select_undef(&v, c, local(b)?),
        ["select", "i1", c, "i128", a, "i128", b] => match (words(a), words(b)) {
            (Some(a), Some(b)) => select(&v, c, &a, &b),
            _ => return Err(format!("an `i128` select of `{a}` and `{b}`")),
        },
        ["phi", "i128", ..] => {
            let at = rhs.find('[').ok_or("an `i128` phi with no entry")?;
            phi(&v, &rhs[at..])?
        }
        _ => return Ok(None),
    };
    Ok(Some(lines))
}

/// The lines `numbered` after the local arrays' pass, each `i128` line of
/// the module docs as its 32-bit lines of the same number; `Err` at the
/// first line refused.
pub(crate) fn lanes(numbered: &[(usize, String)]) -> Result<Vec<(usize, String)>, (usize, String)> {
    let mut out = Vec::with_capacity(numbered.len());
    let mut sets = Sets::default();
    for (n, raw) in numbered {
        let text = crate::line::text(raw).unwrap_or_default();
        match expand(text.trim(), &mut sets).map_err(|e| (*n, e))? {
            Some(ls) => out.extend(ls.into_iter().map(|l| (*n, l))),
            None => out.push((*n, raw.clone())),
        }
    }
    Ok(out)
}

/// The body lines of function `symbol` of `ir` after every pass before
/// the four-word reading reads them (#1017): the inliner, the walk or the
/// tagged slot's join (`crate::tag_join`, #1211), the four-word
/// lines (`crate::wide128::lanes`), the fold (`crate::trip_fold`), the
/// local arrays' pass (`crate::local`), then this module's lines,
/// numbered from the `define` line's next; `Err` at the line refused.
/// recant-smt writes the same lines apart (`llvm_wide128_arith::lowered`).
pub fn lowered(ir: &str, symbol: &str) -> Result<Vec<(usize, String)>, (usize, String)> {
    let target = crate::gate_text::gate(ir)?.target();
    let (lines, inlined_any) = crate::inline::inlined_info(ir, symbol)?;
    let numbered: Vec<(usize, String)> = (2..).zip(lines[1..].iter().cloned()).collect();
    let numbered = match crate::fixed::rewrite(ir, &lines[0], &numbered, target, inlined_any)? {
        Some(walked) => walked,
        None => crate::tag_join::rewrite(&lines[0], &numbered, target)?.unwrap_or(numbered),
    };
    let numbered = crate::wide128::lanes(&numbered, target)?;
    let folded = crate::trip_fold::of(&numbered, &lines[0], target)?;
    let local = crate::local::rewrite(&lines[0], folded.as_ref().unwrap_or(&numbered), target);
    if let Some(refused) = local.refused {
        return Err(refused);
    }
    if let Some((n, why)) = local.why.iter().min_by_key(|(n, _)| **n) {
        return Err((*n, why.clone()));
    }
    lanes(&local.lines)
}
