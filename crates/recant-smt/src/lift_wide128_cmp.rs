//! The `lift-wide128` lemmas of the compare, select and small zero
//! extension groups (#1211, `crate::llvm_wide128_cmp`). Each operand is
//! bits with a poison flag and its words (`crate::lift_wide128::operand`);
//! each claim: when no operand is poison, what the group's lines compute
//! from its fields is the 128-bit line's result.
//!
//! - **`icmp eq|ult|ugt|slt|sge i128 %a, B`**: from word 0 up, word `j`
//!   compares its `from` word with `Bj` (`%b`'s word `off`, or the field
//!   `c`) by its own order (`crate::llvm_wide128_cmp::orders`: `slt` and
//!   `sge` compare word 3 signed, #1224); a word's order decides unless the words are equal, then the words
//!   below decide (`eq`: all equal). The result is the 128-bit compare of
//!   `x` with `B` (the line's own constant). A compare that reads the
//!   wrong word, a wrong constant word or the wrong predicate is refuted.
//! - **`select i1 %c, i128 A, i128 B`**: word `j` is `Aj` when `c`, else
//!   `Bj` (a constant arm's word its field: `off` for A, `c` for B); the
//!   result is the 128-bit select.
//! - **`zext i32` and `zext i1`**: word 0 is the operand (`zext i1`: 1 or
//!   0), the others 0; the result is the operand zero-extended.

use crate::lift_wide128::{Operand, bits, by_place, operand, place};
use crate::lift_wide128_arith::second;
use crate::llvm_wide128::{Group, Op, Wide};
use crate::smtlib::{Script, Sort, and, app, eq, ite, lit, not, or, zext};

/// The claim and inputs of a lemma.
type Lemma = Result<(String, Vec<String>), String>;

/// A 128-bit constant term.
fn konst(c: u128) -> String {
    format!("(_ bv{c} 128)")
}

/// The second operand `B` of a compare or an arm of a select: its
/// 128-bit term, its words (by the words' fields `k`), its not-poison
/// facts and inputs.
struct Arm {
    x: String,
    words: Vec<String>,
    qs: Vec<String>,
    ok: Vec<String>,
    inputs: Vec<String>,
}

fn arm(s: &mut Script, w: &Wide, ks: &[u32], b: impl FnOnce(&mut Script) -> Operand) -> Arm {
    match w {
        Wide::Const(c) => Arm {
            x: konst(*c),
            words: ks.iter().map(|k| lit(32, u64::from(*k))).collect(),
            qs: Vec::new(),
            ok: Vec::new(),
            inputs: Vec::new(),
        },
        Wide::Local(_) => {
            let o = b(s);
            Arm {
                x: o.x.clone(),
                words: o.xs.clone(),
                qs: o.qs.clone(),
                ok: vec![not(&o.p)],
                inputs: o.inputs,
            }
        }
        Wide::Undef => Arm {
            x: konst(0),
            words: ks.iter().map(|k| lit(32, u64::from(*k))).collect(),
            qs: Vec::new(),
            ok: Vec::new(),
            inputs: Vec::new(),
        },
    }
}

/// The lemma of `icmp PRED i128 %a, B` group `g`.
pub(crate) fn icmp(s: &mut Script, g: &Group, pred: &str, b: &Wide) -> Lemma {
    if matches!(b, Wide::Undef) {
        return Err("`icmp i128` does not take `undef`".into());
    }
    let a = operand(s);
    let ws = by_place(&g.words, &g.value)?;
    let cs: Vec<u32> = ws.iter().map(|w| w.c).collect();
    let y = arm(s, b, &cs, second);
    let (_, orders) = crate::llvm_wide128_cmp::orders(pred)
        .ok_or_else(|| format!("an `icmp {pred} i128` group"))?;
    let bv = |p: &str| match p {
        "eq" => "=",
        "ult" => "bvult",
        "ugt" => "bvugt",
        "uge" => "bvuge",
        "slt" => "bvslt",
        "sge" => "bvsge",
        _ => "bvsgt",
    };
    let wide_op = bv(pred);
    let mut gives = Vec::new();
    let mut acc: Option<String> = None;
    for (j, w) in ws.iter().enumerate() {
        if w.off as usize != j {
            return Err(format!("`%{}`: word {} != {j}", w.name, w.off));
        }
        let from = place(&w.from, &g.operand)? as usize;
        let yj = match b {
            Wide::Local(_) => &y.words[w.off as usize],
            Wide::Const(_) => &y.words[j],
            Wide::Undef => return Err("`icmp i128` does not take `undef`".into()),
        };
        gives.push(not(&a.qs[from]));
        if let Some(q) = y.qs.get(w.off as usize) {
            gives.push(not(q));
        }
        let order = orders[match j {
            0 => 0,
            3 => 2,
            _ => 1,
        }];
        let cmp = app(bv(order), &[&a.xs[from], yj]);
        let same = eq(&a.xs[from], yj);
        acc = Some(match (acc, pred) {
            (None, _) => cmp,
            (Some(prev), "eq") => and(&[same, prev]),
            (Some(prev), _) => or(&[cmp, and(&[same, prev])]),
        });
    }
    let res = acc.ok_or("an empty compare group")?;
    gives.push(eq(&res, &app(wide_op, &[&a.x, &y.x])));
    let mut none = vec![not(&a.p)];
    none.extend(y.ok);
    let mut inputs = a.inputs;
    inputs.extend(y.inputs);
    Ok((app("=>", &[&and(&none), &and(&gives)]), inputs))
}

/// The lemma of `select i1 %c, i128 A, i128 B` group `g`.
pub(crate) fn select(s: &mut Script, g: &Group, a: &Wide, b: &Wide) -> Lemma {
    if matches!(b, Wide::Undef) || (matches!(a, Wide::Undef) && !matches!(b, Wide::Local(_))) {
        return Err("`select i128` takes `undef` only as true arm with a local false arm".into());
    }
    let c = s.declare("c", Sort::Bool);
    let pc = s.declare("pc", Sort::Bool);
    let ws = by_place(&g.words, &g.value)?;
    let (offs, cs): (Vec<u32>, Vec<u32>) = ws.iter().map(|w| (w.off, w.c)).unzip();
    let xa = arm(s, a, &offs, operand);
    let xb = arm(s, b, &cs, second);
    let want = ite(&c, &xa.x, &xb.x);
    let undef_true = matches!(a, Wide::Undef);
    let mut gives = Vec::new();
    for (j, w) in ws.iter().enumerate() {
        if w.from != g.operand {
            return Err(format!("`%{}` selects on `%{}`", w.name, w.from));
        }
        let r = ite(&c, &xa.words[j], &xb.words[j]);
        gives.push(eq(&r, &bits(j as u32, &want)));
    }
    if undef_true {
        gives.extend(xb.qs.iter().map(|q| app("=>", &[&not(&c), &not(q)])));
    } else {
        gives.extend(xa.qs.iter().chain(&xb.qs).map(|q| not(q)));
    }
    let mut none = vec![not(&pc)];
    none.extend(xa.ok);
    if undef_true {
        none.extend(xb.ok.iter().map(|ok| app("=>", &[&not(&c), ok])));
    } else {
        none.extend(xb.ok);
    }
    let mut inputs = vec![c];
    inputs.extend(xa.inputs);
    inputs.extend(xb.inputs);
    Ok((app("=>", &[&and(&none), &and(&gives)]), inputs))
}

/// The lemma of `zext i32` or `zext i1` group `g` to `i128`.
pub(crate) fn zext_small(s: &mut Script, g: &Group) -> Lemma {
    let one = matches!(g.op, Op::Zext1);
    let p = s.declare("p", Sort::Bool);
    let (x, word0, want) = if one {
        let x = s.declare("x", Sort::Bool);
        let w0 = ite(&x, &lit(32, 1), &lit(32, 0));
        let want = ite(&x, &konst(1), &konst(0));
        (x, w0, want)
    } else {
        let x = s.declare("x", Sort::Bv(32));
        let want = zext(96, &x);
        (x.clone(), x, want)
    };
    let w0 = &g.words[0].name;
    let mut gives = Vec::new();
    for (j, w) in by_place(&g.words, &g.value)?.into_iter().enumerate() {
        let r = match (w.off, w.c) {
            (0, 0) if w.from == g.operand => word0.clone(),
            (32, 0) if w.from == g.operand || (one && w.from == *w0) => lit(32, 0),
            (off, c) => return Err(format!("`%{}`: fields {off} and {c}", w.name)),
        };
        gives.push(eq(&r, &bits(j as u32, &want)));
    }
    Ok((app("=>", &[&not(&p), &and(&gives)]), vec![x]))
}
