//! The lemma of each two-word group (#496, `crate::llvm_two64`): the
//! 32-bit instructions that stand for a 64-bit instruction give its two
//! words. The 64-bit side is the 64-bit reading (`crate::llvm_bv`), poison
//! included; the group is read by the same reading at 32 bits. Each
//! 64-bit operand `%a` is bits `b` with its words `a.lo`, `a.hi`, each
//! with a poison flag: when `b` is not poison, the words are not poison
//! and are bits 0 to 31 and 32 to 63 of `b`. The claim: when the 64-bit
//! instruction is not poison, its result's words (a 64-bit result) or its
//! result (`trunc`) are the group's, not poison.
//!
//! **How the lemmas compose.** The two-word reading is a 32-bit function
//! in which each 64-bit value is read only through its words (the reading
//! refuses any other read, `crate::llvm_two64`). By the lemmas, in the
//! order of the values (SSA: each operand is defined before it is read),
//! each 64-bit value that is not poison has its words in its two 32-bit
//! values, and a `trunc` gives the 64-bit reading's result. An `i64`
//! parameter is its two words (`noundef`, never poison). So on every run
//! the 32-bit function gives the 64-bit function's result wherever that is
//! not poison, and a lift certificate of the 32-bit function, with these
//! lemmas, is one of the 64-bit function.
//!
//! The query names its operands `a0`, `a1` and its result `r` (as the
//! rule lemmas do, `crate::lift_rules`), so equal instances share a query
//! and its cache entry.

use crate::cert::{Certificate, Claim, two_checks};
use crate::llvm_bv::{self, V};
use crate::llvm_ir::{Arg, Func, Ins, Kind};
use crate::llvm_two64::{Group, operands};
use crate::smtlib::{Script, Sort, and, app, eq, extract, lit, not};
use std::collections::{BTreeMap, HashMap};

/// The lemmas of `f`'s groups, one per distinct query (none for a
/// function that is not a two-word reading).
pub fn lemmas(f: &Func) -> Result<Vec<Certificate>, String> {
    let mut out = BTreeMap::new();
    for g in &f.groups {
        let c = lemma(g)?;
        out.insert(c.query.clone(), c);
    }
    Ok(out.into_values().collect())
}

/// `c`, a certificate of the 32-bit function `f`, with `f`'s group
/// lemmas: proved only when each of them is (a two-word reading's lift
/// certificate is then one of the 64-bit function).
pub fn attach(f: &Func, mut c: Certificate) -> Result<Certificate, String> {
    c.lemmas.extend(lemmas(f)?);
    Ok(c)
}

/// An operand of a group's 64-bit instruction: its name, and whether it
/// is 64 bits (read through its words) or narrow (read as it is).
type Operand = Option<(String, bool)>;

/// The canonical name of `n` in group `g` with operands `ops`: operand `k`
/// (a constant counts) is `a{k}` (a 64-bit one's words `a{k}.lo`,
/// `a{k}.hi`), the result `r` (its group's values `r.*`).
fn canonical(n: &str, v: &str, ops: &[Operand]) -> Result<String, String> {
    for (k, o) in ops.iter().enumerate() {
        match o {
            Some((o, false)) if n == o => return Ok(format!("a{k}")),
            Some((o, true)) => {
                for w in ["lo", "hi"] {
                    if n == format!("{o}.{w}") {
                        return Ok(format!("a{k}.{w}"));
                    }
                }
            }
            _ => {}
        }
    }
    if n == v {
        return Ok("r".into());
    }
    match n.strip_prefix(v).and_then(|s| s.strip_prefix('.')) {
        Some(s) => Ok(format!("r.{s}")),
        None => Err(format!("`%{n}` is not a value of the group of `%{v}`")),
    }
}

/// The width of each operand of a 64-bit instruction of the form.
fn widths(k: &Kind) -> Vec<u32> {
    match k {
        Kind::Select(..) => vec![1, 64, 64],
        Kind::Cast { from, .. } => vec![*from],
        Kind::Icmp { w, .. } => vec![*w, *w],
        Kind::Freeze(_) => vec![64],
        Kind::Intrinsic(f, _) if f == "abs" => vec![64, 1],
        _ => vec![64, 64],
    }
}

fn renamed(i: &Ins, v: &str, ops: &[Operand]) -> Result<Ins, String> {
    let mut i = i.clone();
    if let Some(n) = &i.name {
        i.name = Some(canonical(n, v, ops)?);
    }
    let mut err = Ok(());
    let mut f = |a: &mut Arg| {
        if let Arg::Local(n) = a {
            match canonical(n, v, ops) {
                Ok(c) => *n = c,
                Err(e) => err = Err(e),
            }
        }
    };
    match &mut i.kind {
        Kind::Bin { a, b, .. } | Kind::Icmp { a, b, .. } => {
            f(a);
            f(b);
        }
        Kind::Select(c, a, b) => {
            f(c);
            f(a);
            f(b);
        }
        Kind::Cast { a, .. } | Kind::Freeze(a) => f(a),
        Kind::Intrinsic(_, args) => args.iter_mut().for_each(|(a, _)| f(a)),
        _ => return Err("an instruction outside the two-word groups".into()),
    }
    err.map(|()| i)
}

/// The name of group `g`'s rule: its 64-bit opcode, `icmp.<pred>`, or
/// the intrinsic.
pub(crate) fn rule(g: &Group) -> String {
    match &g.wide.kind {
        Kind::Bin { op, .. } | Kind::Cast { op, .. } => op.clone(),
        Kind::Icmp { pred, .. } => format!("icmp.{pred}"),
        Kind::Intrinsic(f, _) => f.clone(),
        Kind::Select(..) => "select".into(),
        Kind::Freeze(_) => "freeze".into(),
        _ => "?".into(),
    }
}

/// The operands of group `g`'s 64-bit instruction declared in `s`.
pub(crate) struct Operands {
    /// The 64-bit reading's operands (`a0`, `a1`, ...).
    pub(crate) env64: HashMap<String, V>,
    /// The group's operands (`a0.lo`, `a0.hi`, ... or `a0`), then its
    /// values (`r.*`, [`read_words`]).
    pub(crate) env32: HashMap<String, V>,
    /// The query's inputs.
    pub(crate) inputs: Vec<String>,
    /// Each operand's words as terms (a constant's are literals).
    pub(crate) terms: Vec<(String, String)>,
    ops: Vec<Operand>,
    v: String,
}

/// The value of group `g`, and `g`'s operands as [`Operand`]s.
fn names(g: &Group) -> Result<(String, Vec<Operand>), String> {
    let v = g.wide.name.clone().unwrap_or_default();
    let ws = widths(&g.wide.kind);
    let mut ops: Vec<Operand> = Vec::new();
    for (a, w) in operands(&g.wide.kind).into_iter().zip(&ws) {
        match a {
            Arg::Local(n) if *n == v => return Err(format!("`%{v}` reads itself")),
            Arg::Local(n) => ops.push(Some((n.clone(), *w == 64))),
            _ => ops.push(None),
        }
    }
    Ok((v, ops))
}

/// Declare the operands of group `g` in `s`: each 64-bit operand `%a` is
/// bits `b{k}` with a poison flag `p{k}`, and its words, not poison and
/// bits 0 to 31 and 32 to 63 of `b{k}` when `b{k}` is not poison.
pub(crate) fn declare(s: &mut Script, g: &Group) -> Result<Operands, String> {
    let (v, ops) = names(g)?;
    let ws = widths(&g.wide.kind);
    let (mut env64, mut env32): (HashMap<String, V>, HashMap<String, V>) = Default::default();
    let mut inputs = Vec::new();
    let mut terms: Vec<(String, String)> = Vec::new();
    for (k, (a, w)) in operands(&g.wide.kind).into_iter().zip(&ws).enumerate() {
        match (a, *w) {
            (Arg::Local(_), 64) => {
                let b = s.declare(&format!("b{k}"), Sort::Bv(64));
                let p = s.declare(&format!("p{k}"), Sort::Bool);
                let mut held = vec![];
                for (w, (hi, lo)) in [("lo", (31, 0)), ("hi", (63, 32))] {
                    let x = s.declare(&format!("x{k}_{w}"), Sort::Bv(32));
                    let q = s.declare(&format!("q{k}_{w}"), Sort::Bool);
                    held.push(not(&q));
                    held.push(eq(&x, &extract(hi, lo, &b)));
                    env32.insert(format!("a{k}.{w}"), llvm_bv::value(&x, &q, 32));
                    inputs.push(x);
                }
                s.assert_named(
                    &format!("operand_{k}"),
                    &app("=>", &[&not(&p), &and(&held)]),
                );
                env64.insert(format!("a{k}"), llvm_bv::value(&b, &p, 64));
                terms.push((format!("x{k}_lo"), format!("x{k}_hi")));
            }
            (Arg::Local(_), w) => {
                // a narrow operand: the same value on both sides
                let x = s.declare(&format!("x{k}"), Sort::Bv(w));
                let q = s.declare(&format!("q{k}"), Sort::Bool);
                env64.insert(format!("a{k}"), llvm_bv::value(&x, &q, w));
                env32.insert(format!("a{k}"), llvm_bv::value(&x, &q, w));
                inputs.push(x);
                terms.push((String::new(), String::new()));
            }
            (Arg::Int(c), _) => terms.push((lit(32, c & 0xffff_ffff), lit(32, c >> 32))),
            _ => terms.push((String::new(), String::new())),
        }
    }
    Ok(Operands {
        env64,
        env32,
        inputs,
        terms,
        ops,
        v,
    })
}

/// Read group `g`'s 32-bit instructions in `s` into `o.env32`, each by
/// its canonical name (`r`, `r.*`).
pub(crate) fn read_words(s: &mut Script, g: &Group, o: &mut Operands) -> Result<(), String> {
    for w in &g.words {
        let w = renamed(w, &o.v, &o.ops)?;
        let name = w.name.clone().ok_or("a group instruction with no name")?;
        let got = llvm_bv::inst(s, &o.env32, &w)?;
        o.env32.insert(name, got);
    }
    Ok(())
}

/// The claim's conclusion: group `g`'s result (its words, a 64-bit
/// result) is `want`'s, not poison.
pub(crate) fn gives(g: &Group, env32: &HashMap<String, V>, want: &V) -> Result<String, String> {
    let word = |n: &str| {
        env32
            .get(n)
            .cloned()
            .ok_or(format!("the group gives no `{n}`"))
    };
    Ok(if g.wide.width == 64 {
        let (lo, hi) = (word("r.lo")?, word("r.hi")?);
        and(&[
            not(&lo.poison),
            not(&hi.poison),
            eq(&lo.bits, &extract(31, 0, &want.bits)),
            eq(&hi.bits, &extract(63, 32, &want.bits)),
        ])
    } else {
        let r = word("r")?;
        and(&[not(&r.poison), eq(&r.bits, &want.bits)])
    })
}

/// The comment line of group `g`'s lemma.
pub(crate) fn heading(g: &Group) -> String {
    format!(
        "recant-smt lift-rule lemma (two-word): {}\nclaim: when the 64-bit instruction is not poison, its group of 32-bit instructions gives its words, not poison",
        rule(g)
    )
}

/// The lemma of group `g` (a division by a constant other than `2^k`:
/// `crate::lift_two64_div`).
pub fn lemma(g: &Group) -> Result<Certificate, String> {
    if crate::lift_two64_div::applies(g) {
        return crate::lift_two64_div::lemma(g);
    }
    let mut wide = g.wide.clone();
    crate::lift_rules::rename_operands(&mut wide.kind);
    wide.name = Some("r".into());
    let mut s = Script::new();
    s.comment(&heading(g));
    let mut o = declare(&mut s, g)?;
    let want = match &mut wide.kind {
        Kind::Bin { op, flags, a, b } if op == "sdiv" => {
            crate::lift_two64_mul::sdiv(&mut s, &o.env64, flags, (a, b))?
        }
        Kind::Bin { op, flags, .. } => {
            // `mul nsw` reads a 128-bit product; the claim without the
            // flags is stronger (no flag adds a word, only poison)
            if op == "mul" {
                flags.clear();
            }
            llvm_bv::inst(&mut s, &o.env64, &wide)?
        }
        _ => llvm_bv::inst(&mut s, &o.env64, &wide)?,
    };
    read_words(&mut s, g, &mut o)?;
    let mut plan = Vec::new();
    if let Kind::Bin { op, a, b, .. } = &g.wide.kind
        && op == "mul"
    {
        let env32 = &o.env32;
        let t = |n: &str| {
            env32
                .get(&format!("r.{n}"))
                .map(|v| v.bits.clone())
                .ok_or(format!("the product's group gives no `{n}`"))
        };
        match (a, b) {
            (Arg::Local(_), Arg::Local(_)) => {
                let (x, y) = (&o.terms[0], &o.terms[1]);
                crate::lift_two64_mul::instances(&mut s, (&x.0, &x.1), (&y.0, &y.1), &t)?;
                plan = crate::lift_two64_mul::lemmas();
            }
            (Arg::Local(_), Arg::Int(k)) | (Arg::Int(k), Arg::Local(_)) if *k >= 2 => {
                let const_is_lhs = matches!(a, Arg::Int(_));
                let v = if const_is_lhs {
                    &o.terms[1]
                } else {
                    &o.terms[0]
                };
                if *k <= 0xffff {
                    crate::lift_two64_mul::instances_u16(
                        &mut s,
                        (&v.0, &v.1),
                        *k,
                        const_is_lhs,
                        &t,
                    )?;
                    plan = crate::lift_two64_mul::lemmas_u16(const_is_lhs);
                } else {
                    crate::lift_two64_mul::instances_const(&mut s, (&v.0, &v.1), *k, const_is_lhs);
                    plan = crate::lift_two64_mul::lemmas_const((*k >> 32) == 0, const_is_lhs);
                }
            }
            _ => {}
        }
    }
    let gives = gives(g, &o.env32, &want)?;
    let premises = s.clone();
    let claim = match &g.wide.kind {
        Kind::Freeze(Arg::Local(_)) => {
            let lo = o.env32.get("r.lo").ok_or("the group gives no `r.lo`")?;
            let hi = o.env32.get("r.hi").ok_or("the group gives no `r.hi`")?;
            let p0 = &o.env64.get("a0").ok_or("no a0")?.poison;
            let bits = and(&[
                eq(&lo.bits, &extract(31, 0, &want.bits)),
                eq(&hi.bits, &extract(63, 32, &want.bits)),
            ]);
            and(&[
                not(&lo.poison),
                not(&hi.poison),
                app("=>", &[&not(p0), &bits]),
            ])
        }
        _ => app("=>", &[&not(&want.poison), &gives]),
    };
    s.assert_named("group_differs", &not(&claim));
    Ok(Certificate {
        claim: Claim::LiftRule,
        name: format!("lift-rule two-word {}", rule(g)),
        query: two_checks(&premises, &s),
        inputs: o.inputs,
        lemmas: plan,
        refine: None,
    })
}
