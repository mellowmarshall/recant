//! Stores at a run-time index in the structural lift check (#403, part of
//! #51; [`crate::lift_struct`]), written apart from the lifter's
//! (`recant_lift::store`). Trusted code, with the rest of the check.
//!
//! **The form.** A function with a written array (`crate::llvm_store`)
//! is lifted as `C; out ^= r; inv(C)` with `C` doing its work on each
//! written array's shadow:
//!
//! - **The fill** ([`fill`]): `C` starts with `x <=> m[s + i]` (EXCH) for
//!   each word of each written array, in word order, `x` the input
//!   variable of the word's parameter `<array>@<byte>` and `s + i` the
//!   word's shadow word in the checker's own layout. After it, `x` holds
//!   no value: no read of the path may reach it.
//! - **A store** ([`St::store`]): `h ^= v; h <=> m[base + x]`, `v` and `x`
//!   the reads of the stored value and the index, `base` the store's
//!   [`Kind::Store`] base, and `h` a fresh ancilla of no value (0 before).
//!   After it, `h` holds no value either.
//! - **The copies** ([`copies`]): each result word of a written array is
//!   `out ^= m[s + i]` (MXOR), in place of `out ^= r`, in the reading's
//!   order (`crate::llvm_store::results`).
//!
//! **The memory relation.** At each point of a path through `C`, at
//! every word `a` of the data memory: the R-MIR word is the LLVM memory's
//! word (the reading's `M`, `crate::llvm_store`) unless LLVM's word at
//! `a` is poison (it was last stored from a poison value); in a written
//! array's shadow it is below `2^w`, `w` the array's width; outside the
//! shadows it is the data memory's word. Poison is tracked word by word,
//! as LLVM does: the relation waives exactly LLVM's poison words, no more
//! (a waiver for more words would weaken the claim).
//!
//! - After the fill it holds with no poison word: `M` starts as the data
//!   memory with each shadow word the parameter's word, and the input
//!   variables hold the parameters' words (below `2^w`).
//! - **The store lemma** ([`store_lemma`]): from the relation at any word
//!   `a`, the store keeps it at `a` (the word stored is poison exactly
//!   where the value is). Its premise is the store's bound, which the
//!   store's **bound lemma** proves (`crate::lift_load`'s, on the store).
//!   The lemma is proved for a free `a`, so the relation holds at every
//!   word.
//! - **The history lemma** ([`history_lemma`]): `h` then holds the LLVM
//!   word the store overwrote, unless it is poison. `inv(C)` gives it
//!   back to the memory (core's inverse theorem, whatever `C` writes).
//! - **A load of a written array** ([`load_lemma`]): from the relation at
//!   its word, the MXOR's word is the reading's load unless LLVM's load is
//!   poison (its index, or the word), and below `2^w`.
//! - A load of an array that no store writes reads the data memory
//!   (`crate::lift_load`'s lemmas): the relation keeps every word outside
//!   the shadows unchanged, and the shadows are after the arrays.
//! - At the return, each copy reads its shadow word: the reading's
//!   result word unless LLVM's word is poison.
//!
//! A read-modify-write (a load, an add and a store of one pointer) is
//! `crate::lift_rmw`'s form, with no history word; its lemma keeps this
//! relation too.
//!
//! **Refused by name:** a store in an in-place loop (`crate::lift_loop`;
//! the lifter refuses it too, #403), and a written array under the
//! consuming contract.

use crate::cert::{Certificate, Claim, two_checks};
use crate::lift_rules::below;
use crate::lift_struct_path::{Path, RetRead, St, xor};
use crate::llvm_bv::{self, V};
use crate::llvm_ir::{Arg, Func, Ins, Kind};
use crate::llvm_store::Mem;
use crate::smtlib::{Script, Sort, and, app, eq, ite, lit, not, zext};
use recant_lift::ops;
use recant_syntax::ast::{Expr, MemOp, Name, Stmt, StmtKind};
use recant_syntax::span::Span;
use std::collections::HashMap;

fn mem(op: MemOp, x: &str, e: Expr) -> Stmt {
    Stmt {
        kind: StmtKind::Mem {
            op,
            x: Name {
                text: x.to_string(),
                span: Span::default(),
            },
            e,
        },
        span: Span::default(),
    }
}

/// SMT-LIB encoding of [`recant_lift::store::bounded_address`] (#490).
pub(crate) fn smt_bounded_address(base: u32, len: u32, x0: &str) -> String {
    if len == 1 {
        return lit(32, u64::from(base));
    }
    let idx = if len > 1 && len.is_power_of_two() {
        app("bvand", &[x0, &lit(32, u64::from(len - 1))])
    } else {
        x0.to_string()
    };
    match base {
        0 => idx,
        b => app("bvadd", &[&lit(32, u64::from(b)), &idx]),
    }
}

/// The written words of `f`, each with its parameter's name and its
/// shadow word, in word order.
fn written(f: &Func) -> Vec<(String, u32)> {
    let Some(m) = &f.memory else {
        return Vec::new();
    };
    let words = m.words.iter().filter_map(|w| {
        let a = &m.arrays[w.array];
        let s = a.shadow?;
        Some((
            format!("{}@{}", a.name, w.index * (a.width / 8)),
            s + w.index,
        ))
    });
    words.collect()
}

/// Check that `body` starts with the fill (the module documentation),
/// with `vars` the store's variables in the parameters' order; the
/// statements it takes. Each filled input then holds no value.
pub(crate) fn fill(f: &Func, vars: &[&str], p: &mut Path, body: &[Stmt]) -> Result<usize, String> {
    let words = written(f);
    for (k, (param, s)) in words.iter().enumerate() {
        let j = f
            .params
            .iter()
            .position(|q| q.name == *param)
            .ok_or(format!("no parameter `%{param}`"))?;
        let x = vars.get(j).ok_or("no input variable")?;
        if body.get(k) != Some(&mem(MemOp::Exch, x, ops::lit(*s))) {
            return Err(format!(
                "the fill of `%{param}` is not `{x} <=> m[{s}]` (statement {k})"
            ));
        }
        p.env.remove(param);
        p.held.remove(*x);
        p.written.insert(x.to_string());
    }
    Ok(words.len())
}

/// Build one copy statement into `o` from return read `r` (refusing any
/// forwarded load whose index reads an output variable).
fn copy_stmt(outs: &[&str], o: &str, r: &RetRead) -> Result<Stmt, String> {
    match r {
        RetRead::Expr(e) => Ok(xor(o, e.clone())),
        RetRead::Load { base, len, idx } => {
            if outs.iter().any(|u| ops::reads(idx, u)) {
                return Err(format!(
                    "forwarded load copy into `{o}` reads an output variable"
                ));
            }
            Ok(recant_lift::rules::load(o, (*base, *len), idx.clone()))
        }
    }
}

/// The copies into `outs` of a return whose returned words read `ret`:
/// each result word in the reading's order (`crate::llvm_store::results`),
/// a written array's from its shadow word, and a forwarded read-only table
/// load directly as `out ^= m[base + bounded(idx)]` (#683).
pub(crate) fn copies(f: &Func, outs: &[&str], ret: &[RetRead]) -> Result<Vec<Stmt>, String> {
    let Some(m) = f.memory.as_ref().filter(|m| m.written()) else {
        if ret.len() != outs.len() {
            let (r, o) = (ret.len(), outs.len());
            return Err(format!("{r} returned words for {o} outputs"));
        }
        return outs
            .iter()
            .zip(ret)
            .map(|(o, r)| copy_stmt(outs, o, r))
            .collect();
    };
    let fixed = m.words.iter().filter(|w| w.stored);
    let fixed = fixed.filter(|w| m.arrays[w.array].shadow.is_none()).count();
    let n = ret
        .len()
        .checked_sub(fixed)
        .ok_or("too few return operands")?;
    let mut from: Vec<Stmt> = Vec::new();
    let mut rest = ret[n..].iter();
    for w in m.words.iter().filter(|w| w.stored) {
        let k = n + from.len();
        let o = outs.get(k).ok_or("too few outputs")?;
        from.push(match m.arrays[w.array].shadow {
            Some(s) => mem(MemOp::Xor, o, ops::lit(s + w.index)),
            None => copy_stmt(outs, o, rest.next().ok_or("too few return operands")?)?,
        });
    }
    let mut out: Vec<Stmt> = outs
        .iter()
        .zip(&ret[..n])
        .map(|(o, r)| copy_stmt(outs, o, r))
        .collect::<Result<_, _>>()?;
    out.extend(from);
    if out.len() != outs.len() {
        return Err(format!("{} copies for {} outputs", out.len(), outs.len()));
    }
    Ok(out)
}

type StoreParts<'a> = ((u32, u32), &'a Arg, u32, &'a Arg);

/// The store's `(base, len)`, index, index width and value.
fn parts(i: &Ins) -> Result<StoreParts<'_>, String> {
    match &i.kind {
        Kind::Store {
            base,
            len,
            idx,
            from,
            val,
            ..
        } => Ok(((*base, *len), idx, *from, val)),
        _ => Err("not a run-time store".into()),
    }
}

impl St<'_> {
    /// Is `h` an ancilla of no value, not scratch, and not written on
    /// path `p` (so 0 there)?
    pub(crate) fn no_value(&self, p: &Path, h: &str) -> bool {
        self.ancillas.contains(h)
            && !self.scratch.contains(h)
            && !self.value_vars.contains(h)
            && !p.written.contains(h)
    }

    /// Run-time store `i` against `stmts` (from `at`): the template (the
    /// module documentation) and its lemmas.
    pub(crate) fn store(
        &mut self,
        p: &mut Path,
        i: &Ins,
        stmts: &[Stmt],
        at: &mut usize,
    ) -> Result<(), String> {
        let ((base, len), idx, _, val) = parts(i)?;
        let (x, v) = (self.read(p, idx)?, self.read(p, val)?);
        let got = stmts.get(*at..*at + 2).ok_or("no statements for a store")?;
        let StmtKind::Update { x: h, .. } = &got[0].kind else {
            return Err("a store's first statement is not an update".into());
        };
        let h = h.text.clone();
        if !self.no_value(p, &h) {
            return Err(format!(
                "a store's history word `{h}` is not a fresh ancilla"
            ));
        }
        let want = [
            xor(&h, v.clone()),
            mem(
                MemOp::Exch,
                &h,
                recant_lift::store::bounded_address(base, len, x.clone()),
            ),
        ];
        if got != want || ops::reads(&x, &h) || ops::reads(&v, &h) {
            return Err(format!(
                "a store into word {base}: not its rule store's instance"
            ));
        }
        *at += 2;
        self.instances += 1;
        for c in lemmas(self.f, i)? {
            self.lemmas.entry(c.query.clone()).or_insert(c);
        }
        // `h` now holds the overwritten word: no value of the path
        p.written.insert(h);
        Ok(())
    }
}

/// The store, history and bound lemmas of run-time store `i` of `f`.
pub fn lemmas(f: &Func, i: &Ins) -> Result<Vec<Certificate>, String> {
    Ok(vec![
        store_lemma(f, i)?,
        history_lemma(i)?,
        crate::lift_load::bound(f, i)?,
    ])
}

/// The words of the array `i` reaches in `f`: its shadow's first word and
/// its length, and its width.
pub(crate) fn shadow(f: &Func, i: &Ins) -> Result<(u32, u32, u32), String> {
    let (Kind::Store { array, .. } | Kind::Load { array, .. }) = &i.kind else {
        return Err("not a run-time access".into());
    };
    let a = f
        .memory
        .as_ref()
        .map(|m| &m.arrays[*array])
        .ok_or("no memory")?;
    let s = a.shadow.ok_or("an array that no store writes")?;
    Ok((s, a.bytes / (a.width / 8), a.width))
}

/// Operand `k` of width `w`, `a` its argument: the reading's value and
/// the R-MIR word, with the premise that the word is below `2^w` and is
/// the bits unless poison (a local); a constant's word and bits.
pub(crate) fn operand(s: &mut Script, k: usize, a: &Arg, w: u32) -> Result<(V, String), String> {
    match a {
        Arg::Local(_) => {
            let b = s.declare(&format!("b{k}"), Sort::Bv(w));
            let p = s.declare(&format!("p{k}"), Sort::Bool);
            let x = s.declare(&format!("x{k}"), Sort::Bv(32));
            let held = app("=>", &[&not(&p), &eq(&x, &zext(32 - w, &b))]);
            s.assert_named(&format!("operand_{k}"), &and(&[held, below(&x, w)]));
            Ok((llvm_bv::value(&b, &p, w), x))
        }
        _ => {
            let v = llvm_bv::operand(&HashMap::new(), a, w)?;
            Ok((v, word_of(a)))
        }
    }
}

/// The R-MIR word of a constant operand (the lifter's read: its value,
/// or 0 for poison and undef).
fn word_of(a: &Arg) -> String {
    match a {
        Arg::Int(v) => lit(32, *v & 0xffff_ffff),
        _ => lit(32, 0),
    }
}

/// The memory relation at word `a` (the module documentation) between
/// R-MIR memory `lm` and the reading's memory `mm`, `q` LLVM's poison at
/// `a`, and `inside` whether `a` is in the array's shadow.
pub(crate) fn relation(lm: &str, mm: &str, a: &str, q: &str, (inside, w): (&str, u32)) -> String {
    let r = app("select", &[lm, a]);
    let same = eq(&r, &app("select", &[mm, a]));
    and(&[
        app("=>", &[&not(q), &same]),
        app("=>", &[inside, &below(&r, w)]),
    ])
}

/// Is word `a` in the shadow from `s` of `n` words?
pub(crate) fn within(a: &str, (s, n): (u32, u32)) -> String {
    let lo = app("bvuge", &[a, &lit(32, u64::from(s))]);
    let hi = app("bvult", &[a, &lit(32, u64::from(s + n))]);
    and(&[lo, hi])
}

/// The common part of the store lemmas: the memories, the operands, the
/// bound premise, and the R-MIR address `base + x0`.
struct Setup {
    s: Script,
    idx: V,
    val: V,
    addr: String,
    v0: String,
}

fn setup(i: &Ins, what: &str) -> Result<Setup, String> {
    let ((base, len), idx, from, val) = parts(i)?;
    let mut s = Script::new();
    s.comment(&what.replace("{base}", &base.to_string()));
    s.declare("lm", Sort::Mem);
    s.declare("mm", Sort::Mem);
    s.declare("q", Sort::Bool);
    let (iv, x0) = operand(&mut s, 0, idx, from)?;
    let (vv, v0) = operand(&mut s, 1, val, i.width)?;
    s.assert_named("bound", &bounded(&iv, from, len));
    let addr = smt_bounded_address(base, len, &x0);
    Ok(Setup {
        s,
        idx: iv,
        val: vv,
        addr,
        v0,
    })
}

/// The bound premise of an access of `len` words at index `x`: unless
/// poison, below `len` (proven by the access's bound lemma).
pub(crate) fn bounded(x: &V, from: u32, len: u32) -> String {
    let inside = if from > 32 {
        app("bvult", &[&x.bits, &lit(from, u64::from(len))])
    } else {
        app(
            "bvult",
            &[&zext(32 - from, &x.bits), &lit(32, u64::from(len))],
        )
    };
    app("=>", &[&not(&x.poison), &inside])
}

/// The store lemma (the module documentation).
pub fn store_lemma(f: &Func, i: &Ins) -> Result<Certificate, String> {
    let (s0, n, w) = shadow(f, i)?;
    let Kind::Store { from, base, .. } = &i.kind else {
        return Err("not a run-time store".into());
    };
    let mut t = setup(
        i,
        "recant-smt lift-rule lemma: store at base {base}\nclaim: from the memory relation at word a, `h ^= v; h <=> m[base + x0]` keeps it at a: the R-MIR word is the LLVM memory's unless that word is poison, below 2^w in the shadow, unchanged outside it",
    )?;
    let s = &mut t.s;
    let a = s.declare("a", Sort::Bv(32));
    let inside = within(&a, (s0, n));
    s.assert_named("relation", &relation("lm", "mm", &a, "q", (&inside, w)));
    let premises = s.clone();
    // R-MIR: `h ^= v` from 0, then the exchange at `base + x0`
    let h1 = app("bvxor", &[&lit(32, 0), &t.v0]);
    let lm2 = s.define("lm2", Sort::Mem, &app("store", &["lm", &t.addr, &h1]));
    // the reading's store, and LLVM's poison word by word
    let mm2 = crate::llvm_store::store(
        s,
        &Mem {
            bits: "mm".into(),
            poison: None,
        },
        (*base, &t.idx, *from),
        &t.val,
    );
    let raddr = crate::llvm_store::address(*base, &t.idx, *from);
    let q2 = ite(&eq(&a, &raddr), &t.val.poison, "q");
    let kept = and(&[
        relation(&lm2, &mm2.bits, &a, &q2, (&inside, w)),
        app(
            "=>",
            &[
                &not(&inside),
                &eq(&app("select", &[&lm2, &a]), &app("select", &["lm", &a])),
            ],
        ),
    ]);
    s.assert_named(
        "store_differs",
        &not(&app("=>", &[&not(&t.idx.poison), &kept])),
    );
    Ok(Certificate {
        claim: Claim::LiftRule,
        name: "lift-rule store".into(),
        query: two_checks(&premises, s),
        inputs: vec![a],
        lemmas: Vec::new(),
        refine: None,
    })
}

/// The history lemma (the module documentation).
pub fn history_lemma(i: &Ins) -> Result<Certificate, String> {
    let Kind::Store { from, base, .. } = &i.kind else {
        return Err("not a run-time store".into());
    };
    let mut t = setup(
        i,
        "recant-smt lift-rule lemma: store history at base {base}\nclaim: after `h ^= v; h <=> m[base + x0]` from h = 0, h holds the LLVM memory's word before the store, unless it or the index is poison",
    )?;
    let s = &mut t.s;
    let same = eq(
        &app("select", &["lm", &t.addr]),
        &app("select", &["mm", &t.addr]),
    );
    s.assert_named("relation", &app("=>", &[&not("q"), &same]));
    let premises = s.clone();
    // the exchange gives `h` the old word (and the memory `h ^ 0 = v`)
    let h2 = app("select", &["lm", &t.addr]);
    let raddr = crate::llvm_store::address(*base, &t.idx, *from);
    let old = app("select", &["mm", &raddr]);
    let defined = and(&[not(&t.idx.poison), not("q")]);
    s.assert_named(
        "history_differs",
        &not(&app("=>", &[&defined, &eq(&h2, &old)])),
    );
    Ok(Certificate {
        claim: Claim::LiftRule,
        name: "lift-rule store history".into(),
        query: two_checks(&premises, s),
        inputs: vec![t.addr],
        lemmas: Vec::new(),
        refine: None,
    })
}

/// The value lemma of run-time load `i` of a written array of `f` (the
/// module documentation).
pub fn load_lemma(f: &Func, i: &Ins) -> Result<Certificate, String> {
    let (s0, n, w) = shadow(f, i)?;
    let Kind::Load {
        base,
        len,
        idx,
        from,
        ..
    } = &i.kind
    else {
        return Err("not a run-time load".into());
    };
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lift-rule lemma: load at base {base} of a written array\nclaim: from the memory relation at its word, the R-MIR word of m[base + x0] is the LLVM reading's load unless LLVM's load is poison, and below 2^w"
    ));
    s.declare("lm", Sort::Mem);
    s.declare("mm", Sort::Mem);
    s.declare("q", Sort::Bool);
    let (x, x0) = operand(&mut s, 0, idx, *from)?;
    let addr = smt_bounded_address(*base, *len, &x0);
    let inside = within(&addr, (s0, n));
    s.assert_named("relation", &relation("lm", "mm", &addr, "q", (&inside, w)));
    s.assert_named("bound", &bounded(&x, *from, *len));
    let premises = s.clone();
    let got = app("select", &["lm", &addr]);
    let v = crate::llvm_store::load(
        &Mem {
            bits: "mm".into(),
            poison: None,
        },
        *base,
        &x,
        *from,
        i.width,
    );
    let exact = app("=>", &[&not("q"), &eq(&got, &zext(32 - i.width, &v.bits))]);
    let claim = app(
        "=>",
        &[&not(&x.poison), &and(&[exact, below(&got, i.width)])],
    );
    s.assert_named("rule_differs", &not(&claim));
    Ok(Certificate {
        claim: Claim::LiftRule,
        name: "lift-rule load of a written array".into(),
        query: two_checks(&premises, &s),
        inputs: vec![got],
        lemmas: Vec::new(),
        refine: None,
    })
}

#[cfg(test)]
mod tests {
    use recant_lift::ops::lit;

    /// With no written array, a return of more words than outputs is
    /// refused: the pairing drops no word (#403's review).
    #[test]
    fn copies_refuse_a_return_longer_than_the_outputs() {
        let ir = "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f(i32 noundef %x) {\nstart:\n  ret i32 %x\n}\n";
        let f = crate::llvm_ir::read(ir, "f").expect("reads");
        let ret = [super::RetRead::Expr(lit(1)), super::RetRead::Expr(lit(2))];
        let e = super::copies(&f, &["o"], &ret).expect_err("refused");
        assert!(e.contains("2 returned words for 1 outputs"), "{e}");
        let both = super::copies(&f, &["o", "p"], &ret).map(|c| c.len());
        assert_eq!(both, Ok(2));
        // #683: a forwarded load copy whose index reads an output variable is refused.
        let bad_load = [super::RetRead::Load {
            base: 0,
            len: 8,
            idx: recant_lift::ops::var("o"),
        }];
        let e = super::copies(&f, &["o"], &bad_load).expect_err("refused");
        assert!(e.contains("reads an output variable"), "{e}");
    }
}
