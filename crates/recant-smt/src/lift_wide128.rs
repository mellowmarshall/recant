//! The `lift-wide128` lemma of each four-word group (#964,
//! `crate::llvm_wide128`): the 32-bit lines that stand for an `i128` line
//! do what the 128-bit line does.
//!
//! - **`and`.** The operand is bits `x` with a poison flag `p`, and its
//!   words `x.wK`, not poison and bits `32K` to `32K + 31` of `x` when `x`
//!   is not poison. The claim: when `x` is not poison, each word `r.wJ` the
//!   group defines is bits `32J` to `32J + 31` of `x & C`, not poison.
//! - **A load.** The 32 bytes from `%p` are `b0` to `b31`; the 128-bit
//!   load is `b15 ... b0` (little-endian). The claim: each word `r.wJ` the
//!   group loads (four bytes from its offset, little-endian) is bits `32J`
//!   to `32J + 31` of the 128-bit load.
//! - **A store.** The 32 bytes from `%p` start as `m0` to `m31`. The
//!   claim: the bytes after the group's stores (each word `v.wK`, bits
//!   `32K` to `32K + 31` of the value, at its offset, in order) are the
//!   bytes after the 128-bit store.
//!
//! - **`lshr`, `trunc`, a parameter** (#1011): `crate::lift_wide128_shift`
//!   and `crate::lift_wide128_two`.
//! - **`sdiv` by a `zext i32` value** (#1224): `crate::lift_wide128_div`,
//!   a certificate with its plan's lemmas.
//!
//! Each word's place in the value is the one its name gives (`.wJ`), so a
//! word at the wrong offset, of the wrong operand word, or with the wrong
//! constant is refuted. With the 32-bit reading of the group's lines (each
//! `i128` value is read only through its words), these lemmas make a lift
//! certificate of the 32-bit function one of the `i128` function. The
//! query names its values `x`, `r`, `v` alone, so equal instances share a
//! query and its cache entry.

use crate::cert::{Certificate, Claim, two_checks};
use crate::llvm_wide128::{Group, Op, Word};
use crate::smtlib::{Script, Sort, and, app, eq, extract, lit, not};
use std::collections::BTreeMap;

/// The bytes from `%p` a load or store lemma reads.
const BYTES: u32 = 32;

/// The lemmas of `groups`, one per distinct query.
pub fn lemmas(groups: &[Group]) -> Result<Vec<Certificate>, String> {
    let mut out = BTreeMap::new();
    for g in groups {
        let c = lemma(g)?;
        out.insert(c.query.clone(), c);
    }
    Ok(out.into_values().collect())
}

/// `c`, a certificate of the 32-bit reading of a function whose groups are
/// `groups`, with their lemmas: proved only when each of them is.
pub fn attach(groups: &[Group], mut c: Certificate) -> Result<Certificate, String> {
    c.lemmas.extend(lemmas(groups)?);
    Ok(c)
}

/// The word `K` that name `n` is of value `v` (`v.wK`, `K` from 0 to 3).
pub(crate) fn place(n: &str, v: &str) -> Result<u32, String> {
    n.strip_prefix(v)
        .and_then(|s| s.strip_prefix(".w"))
        .and_then(|k| k.parse::<u32>().ok())
        .filter(|k| *k < 4)
        .ok_or(format!("`%{n}` is no word of `%{v}`"))
}

/// Bits `32k` to `32k + 31` of the 128-bit term `t`.
pub(crate) fn bits(k: u32, t: &str) -> String {
    extract(32 * k + 31, 32 * k, t)
}

/// The bytes from `%p`, `prefix0` to `prefix31`.
fn bytes(s: &mut Script, prefix: &str) -> Vec<String> {
    (0..BYTES)
        .map(|i| s.declare(&format!("{prefix}{i}"), Sort::Bv(8)))
        .collect()
}

/// The four bytes at `off` of `b`, little-endian, as one word.
fn word_at(b: &[String], off: u32) -> Result<String, String> {
    let at = off as usize;
    let four = b
        .get(at..at + 4)
        .ok_or(format!("a word at byte {off}, past the {BYTES} bytes read"))?;
    let refs: Vec<&str> = four.iter().rev().map(String::as_str).collect();
    Ok(app("concat", &refs))
}

/// Each word of `ws` by its place in `v`: every place exactly once.
pub(crate) fn by_place<'g>(ws: &'g [Word], v: &str) -> Result<Vec<&'g Word>, String> {
    let mut out: Vec<Option<&Word>> = vec![None; 4];
    for w in ws {
        let k = place(&w.name, v)? as usize;
        if out[k].replace(w).is_some() {
            return Err(format!("two words of `%{v}` at place {k}"));
        }
    }
    out.into_iter()
        .enumerate()
        .map(|(k, w)| w.ok_or(format!("no word of `%{v}` at place {k}")))
        .collect()
}

/// A 128-bit operand in a lemma: bits `x` with a poison flag `p`, and its
/// words `x_wK` with poison flags `q_wK`.
pub(crate) struct Operand {
    /// The bits.
    pub(crate) x: String,
    /// Its poison flag.
    pub(crate) p: String,
    /// Its words, least significant first.
    pub(crate) xs: Vec<String>,
    /// The words' poison flags.
    pub(crate) qs: Vec<String>,
    /// The lemma's inputs: `x`, then the words.
    pub(crate) inputs: Vec<String>,
}

/// The operand of a lemma, asserted: when `x` is not poison, each word
/// `x_wK` is not poison and is bits `32K` to `32K + 31` of `x`.
pub(crate) fn operand(s: &mut Script) -> Operand {
    let x = s.declare("x", Sort::Bv(128));
    let p = s.declare("p", Sort::Bool);
    let mut held = Vec::new();
    let mut inputs = vec![x.clone()];
    let (mut xs, mut qs) = (Vec::new(), Vec::new());
    for k in 0..4 {
        let xk = s.declare(&format!("x_w{k}"), Sort::Bv(32));
        let qk = s.declare(&format!("q_w{k}"), Sort::Bool);
        held.push(not(&qk));
        held.push(eq(&xk, &bits(k, &x)));
        inputs.push(xk.clone());
        xs.push(xk);
        qs.push(qk);
    }
    s.assert_named("operand", &app("=>", &[&not(&p), &and(&held)]));
    Operand {
        x,
        p,
        xs,
        qs,
        inputs,
    }
}

fn and_lemma(s: &mut Script, g: &Group, c: u128) -> Result<(String, Vec<String>), String> {
    let Operand {
        x,
        p,
        xs,
        qs,
        inputs,
    } = operand(s);
    let want = app("bvand", &[&x, &format!("(_ bv{c} 128)")]);
    let mut gives = Vec::new();
    for (j, w) in by_place(&g.words, &g.value)?.into_iter().enumerate() {
        let k = place(&w.from, &g.operand)? as usize;
        let r = app("bvand", &[&xs[k], &lit(32, u64::from(w.c))]);
        gives.push(not(&qs[k]));
        gives.push(eq(&r, &bits(j as u32, &want)));
    }
    Ok((app("=>", &[&not(&p), &and(&gives)]), inputs))
}

fn load_lemma(s: &mut Script, g: &Group) -> Result<(String, Vec<String>), String> {
    let b = bytes(s, "b");
    let low: Vec<&str> = b[..16].iter().rev().map(String::as_str).collect();
    let wide = app("concat", &low);
    let mut gives = Vec::new();
    for (j, w) in by_place(&g.words, &g.value)?.into_iter().enumerate() {
        gives.push(eq(&word_at(&b, w.off)?, &bits(j as u32, &wide)));
    }
    Ok((and(&gives), b))
}

fn store_lemma(s: &mut Script, g: &Group) -> Result<(String, Vec<String>), String> {
    let m = bytes(s, "m");
    let v = s.declare("v", Sort::Bv(128));
    let byte = |k: u32| extract(8 * k + 7, 8 * k, &v);
    let wide: Vec<String> = (0..BYTES)
        .map(|i| {
            if i < 16 {
                byte(i)
            } else {
                m[i as usize].clone()
            }
        })
        .collect();
    let mut words = m.clone();
    for w in &g.words {
        let k = place(&w.name, &g.value)?;
        for i in 0..4 {
            let at = (w.off + i) as usize;
            let slot = words.get_mut(at).ok_or(format!(
                "a word at byte {}, past the {BYTES} bytes read",
                w.off
            ))?;
            *slot = byte(4 * k + i);
        }
    }
    let same: Vec<String> = wide.iter().zip(&words).map(|(a, b)| eq(a, b)).collect();
    let mut inputs = m;
    inputs.push(v);
    Ok((and(&same), inputs))
}

/// The name of group `g`'s rule.
fn rule(g: &Group) -> &'static str {
    match g.op {
        Op::Load => "load",
        Op::And(_) => "and",
        Op::Store => "store",
        Op::Lshr(_) => "lshr",
        Op::Ashr(_) => "ashr",
        Op::LshrVar(_) => "lshr_var",
        Op::AshrVar(_) => "ashr_var",
        Op::Trunc => "trunc",
        Op::Trunc32 => "trunc32",
        Op::Param => "param",
        Op::Zext => "zext",
        Op::Sext => "sext",
        Op::Sext32 => "sext32",
        Op::Mul(_) => "mul",
        Op::MulPair(_) => "mul_pair",
        Op::MulU64Pair(_) => "mul_u64_pair",
        Op::Shl(_) => "shl",
        Op::Or(_) => "or",
        Op::Add(_) => "add",
        Op::AddConst(_) => "add_const",
        Op::IcmpUlt(_) => "icmp_ult",
        Op::Sub(_) => "sub",
        Op::Icmp(..) => "icmp",
        Op::Select(..) => "select",
        Op::Zext32 => "zext32",
        Op::Zext1 => "zext1",
        Op::MulGen(_) => "mul_gen",
        Op::SubFrom(_) => "sub_from",
        Op::Sdiv(_) => "sdiv",
        Op::SdivGen(_) => "sdiv4",
        Op::Freeze => "freeze",
        Op::Abs => "abs",
    }
}

/// The `lift-wide128` lemma of group `g`.
pub fn lemma(g: &Group) -> Result<Certificate, String> {
    if let Op::Mul(c) = g.op {
        return crate::lift_wide128_mul::lemma(g, c);
    }
    if matches!(g.op, Op::MulPair(_)) {
        return crate::lift_wide128_mul_pair::lemma(g);
    }
    if matches!(g.op, Op::MulU64Pair(_)) {
        return crate::lift_wide128_mul_u64::lemma(g);
    }
    if matches!(g.op, Op::MulGen(_)) {
        return crate::lift_wide128_mul_gen::lemma(g);
    }
    if matches!(g.op, Op::Sdiv(_)) {
        return crate::lift_wide128_div::lemma(g);
    }
    if matches!(g.op, Op::SdivGen(_)) {
        return crate::lift_wide128_div4::lemma(g);
    }
    if matches!(g.op, Op::LshrVar(_) | Op::AshrVar(_)) {
        return crate::lift_wide128_shift::var_cert(g);
    }
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lift-wide128 lemma: {}\nclaim: the group's four 32-bit lines do what its 128-bit line does",
        rule(g)
    ));
    let (claim, inputs) = match g.op {
        Op::And(c) => and_lemma(&mut s, g, c)?,
        Op::Load => load_lemma(&mut s, g)?,
        Op::Store => store_lemma(&mut s, g)?,
        Op::Lshr(k) => crate::lift_wide128_shift::lemma(&mut s, g, k)?,
        Op::Ashr(k) => crate::lift_wide128_shift::ashr_lemma(&mut s, g, k)?,
        Op::LshrVar(_) | Op::AshrVar(_) => unreachable!("handled above"),
        Op::Trunc => crate::lift_wide128_two::trunc(&mut s, g)?,
        Op::Trunc32 => crate::lift_wide128_two::trunc32(&mut s, g)?,
        Op::Param => crate::lift_wide128_two::param(&mut s, g)?,
        Op::Zext => crate::lift_wide128_arith::zext_lemma(&mut s, g)?,
        Op::Sext => crate::lift_wide128_arith::sext_lemma(&mut s, g)?,
        Op::Sext32 => crate::lift_wide128_arith::sext32_lemma(&mut s, g)?,
        Op::Mul(_)
        | Op::MulPair(_)
        | Op::MulU64Pair(_)
        | Op::MulGen(_)
        | Op::Sdiv(_)
        | Op::SdivGen(_) => {
            unreachable!("handled above")
        }
        Op::Freeze => crate::lift_wide128_arith::freeze_lemma(&mut s, g)?,
        Op::Abs => crate::lift_wide128_arith::abs_lemma(&mut s, g)?,
        Op::Shl(k) => crate::lift_wide128_arith::shl(&mut s, g, k)?,
        Op::Or(_) | Op::Add(_) => crate::lift_wide128_arith::pair(&mut s, g)?,
        Op::AddConst(c) => crate::lift_wide128_arith::add_const(&mut s, g, c)?,
        Op::IcmpUlt(c) => crate::lift_wide128_arith::icmp_ult(&mut s, g, c)?,
        Op::Sub(_) => crate::lift_wide128_arith::sub(&mut s, g)?,
        Op::SubFrom(c) => crate::lift_wide128_arith::sub_from(&mut s, g, c)?,
        Op::Icmp(ref p, ref b) => crate::lift_wide128_cmp::icmp(&mut s, g, p, b)?,
        Op::Select(_, ref a, ref b) => crate::lift_wide128_cmp::select(&mut s, g, a, b)?,
        Op::Zext32 | Op::Zext1 => crate::lift_wide128_cmp::zext_small(&mut s, g)?,
    };
    let premises = s.clone();
    s.assert_named("group_differs", &not(&claim));
    Ok(Certificate {
        claim: Claim::LiftRule,
        name: format!("lift-wide128 {}", rule(g)),
        query: two_checks(&premises, &s),
        inputs,
        lemmas: Vec::new(),
        refine: None,
    })
}
