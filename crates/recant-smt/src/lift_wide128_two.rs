//! The `lift-wide128` lemmas of the groups that join the four-word and
//! the two-word readings (#1011, `crate::llvm_wide128_two`).
//!
//! - **`trunc i128 %a to i64`.** The operand is bits `x` with a poison
//!   flag, its words `x.wK` (`crate::lift_wide128::operand`). The claim:
//!   when `x` is not poison, the group's `v.lo` and `v.hi` (each a copy of
//!   its `from` word) are not poison and are bits 0 to 31 and 32 to 63 of
//!   `x`, the low 64 bits.
//! - **A parameter `i128 noundef %v`.** The argument is bits `x`; the
//!   reading passes it as four parameters, the `K`-th (in the `define`
//!   line's order) bits `32K` to `32K + 31`. The claim: the word the
//!   reading names `v.wJ` in that place is bits `32J` to `32J + 31` of
//!   `x`, for every place, each once. Words out of order are refuted.

use crate::lift_wide128::{bits, by_place, operand, place};
use crate::llvm_wide128::Group;
use crate::smtlib::{Script, Sort, and, app, eq, not};

/// The claim and inputs of the lemma of `trunc` group `g`.
pub(crate) fn trunc(s: &mut Script, g: &Group) -> Result<(String, Vec<String>), String> {
    let o = operand(s);
    let mut seen = [false; 2];
    let mut gives = Vec::new();
    for w in &g.words {
        let j = match w.name.strip_prefix(&g.value) {
            Some(".lo") => 0,
            Some(".hi") => 1,
            _ => return Err(format!("`%{}` is no word of `%{}`", w.name, g.value)),
        };
        if std::mem::replace(&mut seen[j], true) {
            return Err(format!("two words of `%{}` at place {j}", g.value));
        }
        let from = place(&w.from, &g.operand)? as usize;
        gives.push(not(&o.qs[from]));
        gives.push(eq(&o.xs[from], &bits(j as u32, &o.x)));
    }
    if seen != [true; 2] {
        return Err(format!("`%{}` lacks a word", g.value));
    }
    Ok((app("=>", &[&not(&o.p), &and(&gives)]), o.inputs))
}

/// The claim and inputs of the lemma of `trunc i128 to i32` group `g`.
pub(crate) fn trunc32(s: &mut Script, g: &Group) -> Result<(String, Vec<String>), String> {
    let o = operand(s);
    let [w] = g.words.as_slice() else {
        return Err(format!("`%{}`: expected 1 word for trunc32", g.value));
    };
    if w.name != g.value {
        return Err(format!("`%{}` is not `%{}`", w.name, g.value));
    }
    let from = place(&w.from, &g.operand)? as usize;
    let gives = [not(&o.qs[from]), eq(&o.xs[from], &bits(0, &o.x))];
    Ok((app("=>", &[&not(&o.p), &and(&gives)]), o.inputs))
}

/// The claim and inputs of the lemma of parameter group `g`.
pub(crate) fn param(s: &mut Script, g: &Group) -> Result<(String, Vec<String>), String> {
    by_place(&g.words, &g.value)?;
    let x = s.declare("x", Sort::Bv(128));
    let mut gives = Vec::new();
    for (k, w) in g.words.iter().enumerate() {
        let j = place(&w.name, &g.value)?;
        gives.push(eq(&bits(k as u32, &x), &bits(j, &x)));
    }
    Ok((and(&gives), vec![x]))
}
