//! Comparisons, selections and joins of four-word `i128` values (#1193,
//! #1211) in the four-word reading (`crate::wide128_arith`): the lines of
//! `q16::narrow`'s range check and of `q16::isqrt`'s loops (`while bit >
//! rem`, `if rem >= root + bit`, `while bit != 0`, inlined into
//! `q16::sqrt_round` and `q16::sqrt`).
//!
//! With `%a.wj` word `j` of `%a` and `Bj` word `j` of the second operand
//! (`%b.wj`, or bits `32j` to `32j + 31` of a constant, printed signed),
//! each line is these 32-bit lines:
//!
//! ```text
//! %v = icmp P i128 %a, B:  P ult|ugt|slt|sge, T = lt (ult, slt), gt
//!                     (ugt) or ge (sge); P0, P1 and P3 its words' orders
//!                     (ult: ult ult ult, ugt: ugt ugt ugt, slt: ult ult
//!                     slt, sge: uge ugt sgt; word 2 as word 1)
//!                     %v.T0 = icmp P0 i32 %a.w0, B0
//!   j = 1 to 3:       %v.Tj = icmp Pj i32 %a.wj, Bj
//!                     %v.eqj = icmp eq i32 %a.wj, Bj
//!                     %v.andj = and i1 %v.eqj, P
//!                     R = or i1 %v.Tj, %v.andj
//! %v = icmp eq i128 %a, B:
//!                     %v.eq0 = icmp eq i32 %a.w0, B0
//!   j = 1 to 3:       %v.eqj = icmp eq i32 %a.wj, Bj
//!                     R = and i1 %v.eqj, P
//! %v = select i1 %c, i128 A, i128 B:
//!                     %v.wj = select i1 %c, i32 Aj, i32 Bj
//! %v = phi i128 [ A, %l ], ...:
//!                     %v.wj = phi i32 [ Aj, %l ], ...
//! ```
//!
//! `P` is `%v.T0` (or `%v.eq0`) for `j = 1`, else `%v.r(j-1)`; `R` is
//! `%v.rj`, and `%v` itself for `j = 3`. The compare from word 0 up keeps
//! the order of the words above: the result is the order of the highest
//! word that differs (#1224: a signed order differs in the sign word
//! alone, and `sge` holds of equal words, so its word 0 is `uge`).
//! recant-smt writes the same lines apart
//! (`llvm_wide128_cmp`) and proves the compares and the selections
//! against their 128-bit reading (`lift_wide128_cmp`); a `phi`'s words
//! are its reading.

use crate::wide128::word;

/// A second operand's words: of a local `%b` or of a constant.
pub(crate) enum Words<'a> {
    /// `%b.wj`.
    Local(&'a str),
    /// Bits `32j` to `32j + 31` of the constant.
    Const(u128),
}

impl Words<'_> {
    /// Word `j`, as an operand of a 32-bit line.
    pub(crate) fn at(&self, j: u32) -> String {
        match self {
            Words::Local(b) => format!("%{}", word(b, j)),
            Words::Const(c) => ((c >> (32 * j)) as u32 as i32).to_string(),
        }
    }
}

/// An `i128` operand token: a local (`%b`) or a constant.
pub(crate) fn words(t: &str) -> Option<Words<'_>> {
    match t.strip_prefix('%') {
        Some(b) if !b.starts_with('"') => Some(Words::Local(b)),
        Some(_) => None,
        None => t.parse::<i128>().ok().map(|c| Words::Const(c as u128)),
    }
}

/// The tag of predicate `pred` and its words' orders: word 0, words 1
/// and 2, word 3 (module docs).
fn orders(pred: &str) -> (&'static str, [&'static str; 3]) {
    match pred {
        "ult" => ("lt", ["ult", "ult", "ult"]),
        "ugt" => ("gt", ["ugt", "ugt", "ugt"]),
        "slt" => ("lt", ["ult", "ult", "slt"]),
        "sge" => ("ge", ["uge", "ugt", "sgt"]),
        _ => ("eq", ["eq", "eq", "eq"]),
    }
}

/// The 32-bit lines of `%v = icmp PRED i128 %a, B` (`PRED` `eq`, `ult`,
/// `ugt`, `slt` or `sge`).
pub(crate) fn icmp(v: &str, pred: &str, a: &str, b: &Words) -> Vec<String> {
    let (tag, ps) = orders(pred);
    let mut out = vec![format!(
        "  %{v}.{tag}0 = icmp {} i32 %{}, {}",
        ps[0],
        word(a, 0),
        b.at(0)
    )];
    for j in 1..4u32 {
        let prev = match j {
            1 => format!("{v}.{tag}0"),
            _ => format!("{v}.r{}", j - 1),
        };
        let dst = match j {
            3 => v.to_string(),
            _ => format!("{v}.r{j}"),
        };
        let (aj, bj) = (word(a, j), b.at(j));
        if tag != "eq" {
            let p = ps[if j == 3 { 2 } else { 1 }];
            out.push(format!("  %{v}.{tag}{j} = icmp {p} i32 %{aj}, {bj}"));
        }
        out.push(format!("  %{v}.eq{j} = icmp eq i32 %{aj}, {bj}"));
        if tag == "eq" {
            out.push(format!("  %{dst} = and i1 %{v}.eq{j}, %{prev}"));
        } else {
            out.push(format!("  %{v}.and{j} = and i1 %{v}.eq{j}, %{prev}"));
            out.push(format!("  %{dst} = or i1 %{v}.{tag}{j}, %{v}.and{j}"));
        }
    }
    out
}

/// The 32-bit lines of `%v = select i1 %c, i128 undef, i128 %b` (#1730).
pub(crate) fn select_undef(v: &str, c: &str, b: &str) -> Vec<String> {
    (0..4)
        .map(|j| {
            format!(
                "  %{} = select i1 {c}, i32 undef, i32 %{}",
                word(v, j),
                word(b, j)
            )
        })
        .collect()
}

/// The 32-bit lines of `%v = select i1 %c, i128 A, i128 B`.
pub(crate) fn select(v: &str, c: &str, a: &Words, b: &Words) -> Vec<String> {
    (0..4)
        .map(|j| {
            format!(
                "  %{} = select i1 {c}, i32 {}, i32 {}",
                word(v, j),
                a.at(j),
                b.at(j)
            )
        })
        .collect()
}

/// The 32-bit lines of `%v = phi i128 ...`, its entries `rest` (from the
/// first `[`), or why not.
pub(crate) fn phi(v: &str, rest: &str) -> Result<Vec<String>, String> {
    let bad = || format!("an `i128` phi entry of no value: `{rest}`");
    let mut entries = Vec::new();
    for e in rest.split(']').map(str::trim).filter(|e| !e.is_empty()) {
        let inner = e
            .trim_start_matches(',')
            .trim()
            .strip_prefix('[')
            .ok_or_else(bad)?;
        let (x, l) = inner.split_once(',').ok_or_else(bad)?;
        let x = words(x.trim()).ok_or_else(bad)?;
        entries.push((x, l.trim().to_string()));
    }
    Ok((0..4)
        .map(|j| {
            let es: Vec<String> = entries
                .iter()
                .map(|(x, l)| format!("[ {}, {l} ]", x.at(j)))
                .collect();
            format!("  %{} = phi i32 {}", word(v, j), es.join(", "))
        })
        .collect())
}
