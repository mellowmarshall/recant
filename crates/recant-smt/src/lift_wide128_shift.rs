//! The `lift-wide128` lemma of an `lshr i128 %a, K` group (#1011,
//! `crate::llvm_wide128_shift`). The operand is bits `x` with a poison
//! flag, its words `x.wK` (`crate::lift_wide128::operand`). The claim:
//! when `x` is not poison, each word `r.wJ` the group defines, `(x.wS >>
//! off) | (x.wS+1 << c)` with `S` its `from` word's place (no second term
//! when `c` is 0; a shift right by 32 is 0), is not poison and is bits
//! `32J` to `32J + 31` of `x >> K`. A word of the wrong operand word, of
//! the wrong shifts, or at the wrong place is refuted.

use crate::lift_wide128::{bits, by_place, operand, place};
use crate::llvm_wide128::Group;
use crate::smtlib::{Script, and, app, eq, lit, not};

/// The claim and inputs of the lemma of `lshr` group `g` by `k`.
pub(crate) fn lemma(s: &mut Script, g: &Group, k: u32) -> Result<(String, Vec<String>), String> {
    let o = operand(s);
    let want = app("bvlshr", &[&o.x, &format!("(_ bv{k} 128)")]);
    let mut gives = Vec::new();
    for (j, w) in by_place(&g.words, &g.value)?.into_iter().enumerate() {
        if w.off > 32 || w.c > 31 || (w.off == 32 && w.c > 0) {
            return Err(format!("`%{}`: shifts {} and {}", w.name, w.off, w.c));
        }
        let from = place(&w.from, &g.operand)? as usize;
        let mut r = app("bvlshr", &[&o.xs[from], &lit(32, u64::from(w.off))]);
        gives.push(not(&o.qs[from]));
        if w.c > 0 {
            let up = crate::llvm_wide128_shift::next(&g.operand, &w.from)
                .ok_or(format!("`%{}` is no word of `%{}`", w.from, g.operand))?;
            let up = place(&up, &g.operand)? as usize;
            let high = app("bvshl", &[&o.xs[up], &lit(32, u64::from(w.c))]);
            r = app("bvor", &[&r, &high]);
            gives.push(not(&o.qs[up]));
        }
        gives.push(eq(&r, &bits(j as u32, &want)));
    }
    Ok((app("=>", &[&not(&o.p), &and(&gives)]), o.inputs))
}

/// The claim and inputs of the lemma of `ashr` group `g` by `k`.
pub(crate) fn ashr_lemma(
    s: &mut Script,
    g: &Group,
    k: u32,
) -> Result<(String, Vec<String>), String> {
    let o = operand(s);
    let want = app("bvashr", &[&o.x, &format!("(_ bv{k} 128)")]);
    let mut gives = Vec::new();
    for (j, w) in by_place(&g.words, &g.value)?.into_iter().enumerate() {
        if w.off > 32 || w.c > 31 || (w.off == 32 && w.c > 0) {
            return Err(format!("`%{}`: shifts {} and {}", w.name, w.off, w.c));
        }
        let from = place(&w.from, &g.operand)? as usize;
        gives.push(not(&o.qs[from]));
        let r = match (w.off, w.c) {
            (32, 0) => app("bvashr", &[&o.xs[from], &lit(32, 31)]),
            (0, 0) => o.xs[from].clone(),
            (off, 0) => app("bvashr", &[&o.xs[from], &lit(32, u64::from(off))]),
            (off, c) => {
                let up = crate::llvm_wide128_shift::next(&g.operand, &w.from)
                    .ok_or(format!("`%{}` is no word of `%{}`", w.from, g.operand))?;
                let up = place(&up, &g.operand)? as usize;
                let low = app("bvlshr", &[&o.xs[from], &lit(32, u64::from(off))]);
                let high = app("bvshl", &[&o.xs[up], &lit(32, u64::from(c))]);
                gives.push(not(&o.qs[up]));
                app("bvor", &[&low, &high])
            }
        };
        gives.push(eq(&r, &bits(j as u32, &want)));
    }
    Ok((app("=>", &[&not(&o.p), &and(&gives)]), o.inputs))
}
