//! The `lift-wide128` lemmas of the arithmetic groups (#1017,
//! `crate::llvm_wide128_arith`). Each operand is bits with a poison flag
//! and its words, asserted to be its bits when it is not poison
//! (`crate::lift_wide128::operand`; an `i64` operand's words are `lo` and
//! `hi`). Each claim: when no operand is poison, each word `r.wJ` the
//! group defines, computed as its lines compute it from its fields, is
//! not poison and is bits `32J` to `32J + 31` of the 128-bit result.
//!
//! - **`zext i64 %a`**: a word of `off` 0 is its `from` word (`a.lo` or
//!   `a.hi`), of `off` 32 is 0; the result is `x` zero-extended.
//! - **`shl i128 %a, K`**: `(from << off) | (prev >> c)` (no second term
//!   when `c` is 0, `prev` the word below `from`; `off` 32 is 0); the
//!   result is `x << K`.
//! - **`or i128 %a, %b`**: `from | y.w(off)`; the result is `x | y`.
//! - **`add i128 %a, %b`**: in place order, `t1 = from + y.w(off)`, the
//!   sum `t1` plus (when `c` is 1) the carry out of the word below, the
//!   carry out `t1 < from or sum < t1` (unsigned); the result is `x + y`
//!   (mod 2^128). A word that drops its carry in, adds the wrong words, or
//!   sits at the wrong place is refuted.

use crate::lift_wide128::{Operand, bits, by_place, operand, place};
use crate::llvm_wide128::{Group, Op};
use crate::smtlib::{Script, Sort, and, app, eq, extract, ite, lit, not, or, sext, zext};

/// A second 128-bit operand, `y` with its words `y_wK` (as `operand`).
pub(crate) fn second(s: &mut Script) -> Operand {
    let x = s.declare("y", Sort::Bv(128));
    let p = s.declare("py", Sort::Bool);
    let (mut xs, mut qs, mut held) = (Vec::new(), Vec::new(), Vec::new());
    let mut inputs = vec![x.clone()];
    for k in 0..4 {
        let xk = s.declare(&format!("y_w{k}"), Sort::Bv(32));
        let qk = s.declare(&format!("qy_w{k}"), Sort::Bool);
        held.push(not(&qk));
        held.push(eq(&xk, &bits(k, &x)));
        inputs.push(xk.clone());
        xs.push(xk);
        qs.push(qk);
    }
    s.assert_named("second", &app("=>", &[&not(&p), &and(&held)]));
    Operand {
        x,
        p,
        xs,
        qs,
        inputs,
    }
}

/// The claim and inputs of the lemma of `zext` group `g`.
pub(crate) fn zext_lemma(s: &mut Script, g: &Group) -> Result<(String, Vec<String>), String> {
    let x = s.declare("x", Sort::Bv(64));
    let p = s.declare("p", Sort::Bool);
    let (lo, hi) = (
        s.declare("x_lo", Sort::Bv(32)),
        s.declare("x_hi", Sort::Bv(32)),
    );
    let (qlo, qhi) = (s.declare("q_lo", Sort::Bool), s.declare("q_hi", Sort::Bool));
    let held = [
        not(&qlo),
        not(&qhi),
        eq(&lo, &extract(31, 0, &x)),
        eq(&hi, &extract(63, 32, &x)),
    ];
    s.assert_named("operand", &app("=>", &[&not(&p), &and(&held)]));
    let want = zext(64, &x);
    let mut gives = Vec::new();
    for (j, w) in by_place(&g.words, &g.value)?.into_iter().enumerate() {
        let (word, q) = match w.from.strip_prefix(&g.operand) {
            Some(".lo") => (&lo, &qlo),
            Some(".hi") => (&hi, &qhi),
            _ => return Err(format!("`%{}` is no word of `%{}`", w.from, g.operand)),
        };
        let r = match (w.off, w.c) {
            (0, 0) => word.clone(),
            (32, 0) => lit(32, 0),
            (off, c) => return Err(format!("`%{}`: fields {off} and {c}", w.name)),
        };
        gives.push(not(q));
        gives.push(eq(&r, &bits(j as u32, &want)));
    }
    Ok((app("=>", &[&not(&p), &and(&gives)]), vec![x, lo, hi]))
}

/// The claim and inputs of the lemma of `sext` group `g`.
pub(crate) fn sext_lemma(s: &mut Script, g: &Group) -> Result<(String, Vec<String>), String> {
    let x = s.declare("x", Sort::Bv(64));
    let p = s.declare("p", Sort::Bool);
    let (lo, hi) = (
        s.declare("x_lo", Sort::Bv(32)),
        s.declare("x_hi", Sort::Bv(32)),
    );
    let (qlo, qhi) = (s.declare("q_lo", Sort::Bool), s.declare("q_hi", Sort::Bool));
    let held = [
        not(&qlo),
        not(&qhi),
        eq(&lo, &extract(31, 0, &x)),
        eq(&hi, &extract(63, 32, &x)),
    ];
    s.assert_named("operand", &app("=>", &[&not(&p), &and(&held)]));
    let want = sext(64, &x);
    let mut gives = Vec::new();
    for (j, w) in by_place(&g.words, &g.value)?.into_iter().enumerate() {
        let (word, q) = match w.from.strip_prefix(&g.operand) {
            Some(".lo") => (&lo, &qlo),
            Some(".hi") => (&hi, &qhi),
            _ => return Err(format!("`%{}` is no word of `%{}`", w.from, g.operand)),
        };
        let r = match (w.off, w.c) {
            (0, 0) => word.clone(),
            (31, 0) => app("bvashr", &[word, &lit(32, 31)]),
            (off, c) => return Err(format!("`%{}`: fields {off} and {c}", w.name)),
        };
        gives.push(not(q));
        gives.push(eq(&r, &bits(j as u32, &want)));
    }
    Ok((app("=>", &[&not(&p), &and(&gives)]), vec![x, lo, hi]))
}

/// The claim and inputs of the lemma of `sext i32 to i128` group `g`.
pub(crate) fn sext32_lemma(s: &mut Script, g: &Group) -> Result<(String, Vec<String>), String> {
    let x = s.declare("x", Sort::Bv(32));
    let p = s.declare("p", Sort::Bool);
    let xw = s.declare("x_w", Sort::Bv(32));
    let qw = s.declare("q_w", Sort::Bool);
    let held = [not(&qw), eq(&xw, &x)];
    s.assert_named("operand", &app("=>", &[&not(&p), &and(&held)]));
    let want = sext(96, &x);
    let mut gives = Vec::new();
    for (j, w) in by_place(&g.words, &g.value)?.into_iter().enumerate() {
        if w.from != g.operand {
            return Err(format!("`%{}` is not `%{}`", w.from, g.operand));
        }
        let r = match (w.off, w.c) {
            (0, 0) => xw.clone(),
            (31, 0) => app("bvashr", &[&xw, &lit(32, 31)]),
            (off, c) => return Err(format!("`%{}`: fields {off} and {c}", w.name)),
        };
        gives.push(not(&qw));
        gives.push(eq(&r, &bits(j as u32, &want)));
    }
    Ok((app("=>", &[&not(&p), &and(&gives)]), vec![x, xw]))
}

/// The claim and inputs of the lemma of `add i128 %a, C` group `g`.
pub(crate) fn add_const(
    s: &mut Script,
    g: &Group,
    c: u128,
) -> Result<(String, Vec<String>), String> {
    let a = operand(s);
    let want = app("bvadd", &[&a.x, &format!("(_ bv{c} 128)")]);
    let mut gives = Vec::new();
    let mut carry: Option<String> = None;
    for (j, w) in by_place(&g.words, &g.value)?.into_iter().enumerate() {
        let from = place(&w.from, &g.operand)? as usize;
        let cj = lit(32, u64::from(w.c));
        gives.push(not(&a.qs[from]));
        let t1 = app("bvadd", &[&a.xs[from], &cj]);
        let sum = match (w.off, &carry) {
            (0, _) => t1.clone(),
            (1, Some(cy)) => app("bvadd", &[&t1, &ite(cy, &lit(32, 1), &lit(32, 0))]),
            _ => return Err(format!("`%{}`: carry in {} with none below", w.name, w.off)),
        };
        let out = or(&[
            app("bvult", &[&t1, &a.xs[from]]),
            app("bvult", &[&sum, &t1]),
        ]);
        carry = Some(s.define("carry", Sort::Bool, &out));
        gives.push(eq(&sum, &bits(j as u32, &want)));
    }
    Ok((app("=>", &[&not(&a.p), &and(&gives)]), a.inputs))
}

/// The claim and inputs of the lemma of `icmp ult i128 %a, C` group `g`.
pub(crate) fn icmp_ult(
    s: &mut Script,
    g: &Group,
    c: u128,
) -> Result<(String, Vec<String>), String> {
    let a = operand(s);
    let want = app("bvult", &[&a.x, &format!("(_ bv{c} 128)")]);
    let mut gives = Vec::new();
    let mut acc: Option<String> = None;
    for (j, w) in by_place(&g.words, &g.value)?.into_iter().enumerate() {
        let from = place(&w.from, &g.operand)? as usize;
        if w.off as usize != j {
            return Err(format!("`%{}`: word {} != {j}", w.name, w.off));
        }
        let cj = lit(32, u64::from(w.c));
        gives.push(not(&a.qs[from]));
        let lt = app("bvult", &[&a.xs[from], &cj]);
        acc = Some(match acc {
            None => lt,
            Some(prev) => {
                let eqj = eq(&a.xs[from], &cj);
                or(&[lt, and(&[eqj, prev])])
            }
        });
    }
    let res = acc.ok_or_else(|| "empty icmp_ult group".to_string())?;
    gives.push(eq(&res, &want));
    Ok((app("=>", &[&not(&a.p), &and(&gives)]), a.inputs))
}

/// The claim and inputs of the lemma of `shl` group `g` by `k`.
pub(crate) fn shl(s: &mut Script, g: &Group, k: u32) -> Result<(String, Vec<String>), String> {
    let o = operand(s);
    let want = app("bvshl", &[&o.x, &format!("(_ bv{k} 128)")]);
    let mut gives = Vec::new();
    for (j, w) in by_place(&g.words, &g.value)?.into_iter().enumerate() {
        if w.off > 32 || w.c > 31 || (w.off == 32 && w.c > 0) {
            return Err(format!("`%{}`: shifts {} and {}", w.name, w.off, w.c));
        }
        let from = place(&w.from, &g.operand)? as usize;
        let mut r = app("bvshl", &[&o.xs[from], &lit(32, u64::from(w.off))]);
        gives.push(not(&o.qs[from]));
        if w.c > 0 {
            let below = from
                .checked_sub(1)
                .ok_or(format!("`%{}` has no word below it", w.from))?;
            let low = app("bvlshr", &[&o.xs[below], &lit(32, u64::from(w.c))]);
            r = app("bvor", &[&r, &low]);
            gives.push(not(&o.qs[below]));
        }
        gives.push(eq(&r, &bits(j as u32, &want)));
    }
    Ok((app("=>", &[&not(&o.p), &and(&gives)]), o.inputs))
}

/// The claim and inputs of the lemma of `or` or `add` group `g`.
pub(crate) fn pair(s: &mut Script, g: &Group) -> Result<(String, Vec<String>), String> {
    let (a, b) = (operand(s), second(s));
    let add = matches!(g.op, Op::Add(_));
    let want = app(if add { "bvadd" } else { "bvor" }, &[&a.x, &b.x]);
    let mut gives = Vec::new();
    let mut carry: Option<String> = None;
    for (j, w) in by_place(&g.words, &g.value)?.into_iter().enumerate() {
        let from = place(&w.from, &g.operand)? as usize;
        let k = w.off as usize;
        let yk = b.xs.get(k).ok_or(format!("`%{}`: no word {k}", w.name))?;
        gives.push(not(&a.qs[from]));
        gives.push(not(&b.qs[k]));
        let r = match add {
            false => app("bvor", &[&a.xs[from], yk]),
            true => {
                let t1 = app("bvadd", &[&a.xs[from], yk]);
                let sum = match (w.c, &carry) {
                    (0, _) => t1.clone(),
                    (1, Some(c)) => app("bvadd", &[&t1, &ite(c, &lit(32, 1), &lit(32, 0))]),
                    _ => return Err(format!("`%{}`: carry in {} with none below", w.name, w.c)),
                };
                let out = or(&[
                    app("bvult", &[&t1, &a.xs[from]]),
                    app("bvult", &[&sum, &t1]),
                ]);
                carry = Some(s.define("carry", Sort::Bool, &out));
                sum
            }
        };
        gives.push(eq(&r, &bits(j as u32, &want)));
    }
    let mut inputs = a.inputs;
    inputs.extend(b.inputs);
    let none = and(&[not(&a.p), not(&b.p)]);
    Ok((app("=>", &[&none, &and(&gives)]), inputs))
}

/// The claim and inputs of the lemma of `sub i128 %a, %b` group `g`
/// (#1211): in place order, `t1 = from - y.w(off)`, the difference `t1`
/// less (when `c` is 1) the borrow out of the word below, the borrow out
/// `from < y.w(off) or t1 < borrow in` (unsigned); the result is `x - y`
/// (mod 2^128).
pub(crate) fn sub(s: &mut Script, g: &Group) -> Result<(String, Vec<String>), String> {
    let (a, b) = (operand(s), second(s));
    let want = app("bvsub", &[&a.x, &b.x]);
    let mut gives = Vec::new();
    let mut borrow: Option<String> = None;
    for (j, w) in by_place(&g.words, &g.value)?.into_iter().enumerate() {
        let from = place(&w.from, &g.operand)? as usize;
        let k = w.off as usize;
        let yk = b.xs.get(k).ok_or(format!("`%{}`: no word {k}", w.name))?;
        gives.push(not(&a.qs[from]));
        gives.push(not(&b.qs[k]));
        let t1 = app("bvsub", &[&a.xs[from], yk]);
        let bin = match (w.c, &borrow) {
            (0, _) => lit(32, 0),
            (1, Some(c)) => ite(c, &lit(32, 1), &lit(32, 0)),
            _ => return Err(format!("`%{}`: borrow in {} with none below", w.name, w.c)),
        };
        let diff = app("bvsub", &[&t1, &bin]);
        let out = or(&[app("bvult", &[&a.xs[from], yk]), app("bvult", &[&t1, &bin])]);
        borrow = Some(s.define("borrow", Sort::Bool, &out));
        gives.push(eq(&diff, &bits(j as u32, &want)));
    }
    let mut inputs = a.inputs;
    inputs.extend(b.inputs);
    let none = and(&[not(&a.p), not(&b.p)]);
    Ok((app("=>", &[&none, &and(&gives)]), inputs))
}

/// The claim and inputs of the lemma of `sub i128 C, %b` group `g`
/// (#1224): in place order, `t1 = Cj - from` (`Cj` the field `c`), the
/// difference `t1` less (when `off` is 1) the borrow out of the word
/// below, the borrow out `from > Cj or t1 < borrow in` (unsigned); the
/// result is `C - x` (mod 2^128), `C` the line's own constant.
pub(crate) fn sub_from(
    s: &mut Script,
    g: &Group,
    c: u128,
) -> Result<(String, Vec<String>), String> {
    let a = operand(s);
    let want = app("bvsub", &[&format!("(_ bv{c} 128)"), &a.x]);
    let mut gives = Vec::new();
    let mut borrow: Option<String> = None;
    for (j, w) in by_place(&g.words, &g.value)?.into_iter().enumerate() {
        let from = place(&w.from, &g.operand)? as usize;
        let cj = lit(32, u64::from(w.c));
        gives.push(not(&a.qs[from]));
        let t1 = app("bvsub", &[&cj, &a.xs[from]]);
        let bin = match (w.off, &borrow) {
            (0, _) => lit(32, 0),
            (1, Some(b)) => ite(b, &lit(32, 1), &lit(32, 0)),
            _ => {
                return Err(format!(
                    "`%{}`: borrow in {} with none below",
                    w.name, w.off
                ));
            }
        };
        let diff = app("bvsub", &[&t1, &bin]);
        let out = or(&[
            app("bvugt", &[&a.xs[from], &cj]),
            app("bvult", &[&t1, &bin]),
        ]);
        borrow = Some(s.define("borrow", Sort::Bool, &out));
        gives.push(eq(&diff, &bits(j as u32, &want)));
    }
    Ok((app("=>", &[&not(&a.p), &and(&gives)]), a.inputs))
}

/// The claim and inputs of the lemma of `freeze i128 %a` group `g` (#1730):
/// when `%a` is not poison, each word `r.wJ` is bits `32J..32J+31` of `x`.
pub(crate) fn freeze_lemma(s: &mut Script, g: &Group) -> Result<(String, Vec<String>), String> {
    let a = operand(s);
    let mut gives = Vec::new();
    for (j, w) in by_place(&g.words, &g.value)?.into_iter().enumerate() {
        if w.off != 0 || w.c != 0 {
            return Err(format!("`%{}`: fields {} and {}", w.name, w.off, w.c));
        }
        let from = place(&w.from, &g.operand)? as usize;
        gives.push(eq(&a.xs[from], &bits(j as u32, &a.x)));
    }
    Ok((app("=>", &[&not(&a.p), &and(&gives)]), a.inputs))
}

/// The claim and inputs of the lemma of `tail call i128 @llvm.abs.i128(i128 %a,
/// i1 false)` group `g` (#1730): `(x ^ mask) + sign` with carries equals
/// `ite(bvslt(x, 0), bvneg(x), x)` across all 2^128 inputs (including INT_MIN).
pub(crate) fn abs_lemma(s: &mut Script, g: &Group) -> Result<(String, Vec<String>), String> {
    let a = operand(s);
    let ws = by_place(&g.words, &g.value)?;
    let top = place(&ws[3].from, &g.operand)? as usize;
    let s_mask = s.define(
        "s_mask",
        Sort::Bv(32),
        &app("bvashr", &[&a.xs[top], &lit(32, 31)]),
    );
    let n_bit = s.define(
        "n_bit",
        Sort::Bv(32),
        &app("bvlshr", &[&a.xs[top], &lit(32, 31)]),
    );
    let want = ite(
        &app("bvslt", &[&a.x, &lit(128, 0)]),
        &app("bvneg", &[&a.x]),
        &a.x,
    );
    let mut gives = vec![not(&a.qs[top])];
    let mut carry: Option<String> = None;
    for (j, w) in ws.into_iter().enumerate() {
        let from = place(&w.from, &g.operand)? as usize;
        gives.push(not(&a.qs[from]));
        let xj = app("bvxor", &[&a.xs[from], &s_mask]);
        let cin = match (j, w.off, &carry) {
            (0, 0, _) => n_bit.clone(),
            (1.., 1, Some(cy)) => ite(cy, &lit(32, 1), &lit(32, 0)),
            (1.., 0, _) => lit(32, 0),
            _ => return Err(format!("`%{}`: carry in {}", w.name, w.off)),
        };
        let sum = s.define(
            &format!("abs_w{j}"),
            Sort::Bv(32),
            &app("bvadd", &[&xj, &cin]),
        );
        carry = Some(s.define(
            &format!("abs_c{j}"),
            Sort::Bool,
            &app("bvult", &[&sum, &cin]),
        ));
        gives.push(eq(&sum, &bits(j as u32, &want)));
    }
    Ok((app("=>", &[&not(&a.p), &and(&gives)]), a.inputs))
}
