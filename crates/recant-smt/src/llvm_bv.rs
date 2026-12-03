//! The QF_BV meaning of a function read by [`crate::llvm_ir`], after the
//! LLVM Language Reference: each value is a bit-vector of its own width
//! with a poison flag. This is an independent reading: it shares no code
//! with the lifter, which holds every value zero-extended in a 32-bit word
//! and ignores the flags.
//!
//! **Poison.** An instruction is poison when an operand is, and when its
//! flag fails: `nuw`/`nsw` on overflow (`add sub mul shl trunc`), `exact`
//! when a shift drops a set bit, `disjoint` when the operands share a bit,
//! `nneg` on a negative operand, `samesign` when the signs differ; a shift
//! by the width or more; a value outside a `range` attribute; `llvm.abs`
//! of INT_MIN when its `is_int_min_poison` flag is true; `udiv exact` that
//! leaves a remainder. `select` is poison when its condition or the chosen
//! operand is.
//!
//! **Undefined behaviour.** A branch on poison, an `llvm.assume` that
//! is false or poison, and a `udiv` or `urem` whose divisor is 0 or
//! poison (`crate::llvm_walk` states them, with the guard of the block). These, and parameters outside their `range`, are
//! the preconditions ([`crate::llvm_walk::Reading::pre`]): on any input that breaks one, LLVM
//! lets the function do anything, so a lifted program may give any word
//! there. Each is a named assertion of the query, never hidden. A poison
//! result is not undefined behaviour: it waives only the result word
//! ([`crate::llvm_walk::Reading::ret_poison`]), which any word refines.
//!
//! **Choices.** `undef` reads as 0, and `freeze` of poison gives the bits
//! its operand computes ignoring poison (wrapped arithmetic, 0 for an
//! oversized shift). Both are legal LLVM refinements (an `undef` use may
//! give any value; `freeze` gives some fixed value), so a program equal to
//! this reading refines the function. Parameters without `noundef` are
//! refused: rustc marks every integer parameter `noundef`.

use crate::llvm_ir::{Arg, Ins, Kind, Range};
use crate::smtlib::{Script, Sort, and, app, eq, extract, ite, lit, mul, not, or, sext, zext};
use std::collections::HashMap;

/// A value: its bits and its poison flag.
#[derive(Clone, Debug)]
pub(crate) struct V {
    /// Its bits, of width `w`.
    pub(crate) bits: String,
    /// A `Bool` term: it is poison.
    pub(crate) poison: String,
    /// Its width.
    pub(crate) w: u32,
}

/// Why a function is not read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LlvmError {
    /// Its control flow has a cycle (a loop).
    Loop(String),
    /// A block is not reachable from the entry.
    Unreachable(String),
    /// Anything else outside the reading.
    Refused(String),
}

impl From<String> for LlvmError {
    fn from(m: String) -> Self {
        LlvmError::Refused(m)
    }
}

impl std::fmt::Display for LlvmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LlvmError::Loop(m) | LlvmError::Unreachable(m) | LlvmError::Refused(m) => {
                f.write_str(m)
            }
        }
    }
}

pub(crate) fn value(bits: &str, poison: &str, w: u32) -> V {
    V {
        bits: bits.to_string(),
        poison: poison.to_string(),
        w,
    }
}

pub(crate) fn define(s: &mut Script, bits: &str, poison: &str, w: u32) -> V {
    let b = s.define("lb", Sort::Bv(w), bits);
    let p = match poison {
        "true" | "false" => poison.to_string(),
        _ => s.define("lp", Sort::Bool, poison),
    };
    value(&b, &p, w)
}

/// `x` lies in the wrapping half-open range `r` of width-`w` patterns.
pub(crate) fn within(x: &str, w: u32, r: Range) -> String {
    let (lo, hi) = (lit(w, r.lo), lit(w, r.hi));
    // x - lo < hi - lo, all modulo 2^w (LLVM ConstantRange)
    app(
        "bvult",
        &[&app("bvsub", &[x, &lo]), &app("bvsub", &[&hi, &lo])],
    )
}

pub(crate) fn operand(env: &HashMap<String, V>, a: &Arg, w: u32) -> Result<V, String> {
    let v = match a {
        Arg::Local(n) => env.get(n).cloned().ok_or(format!("%{n} is not defined"))?,
        Arg::Int(k) => value(&lit(w, *k), "false", w),
        Arg::Poison => value(&lit(w, 0), "true", w),
        Arg::Undef => value(&lit(w, 0), "false", w),
    };
    match v.w == w {
        true => Ok(v),
        false => Err(format!("{a:?} has width {}, not {w}", v.w)),
    }
}

fn any_poison(vs: &[&V]) -> String {
    or(&vs.iter().map(|v| v.poison.clone()).collect::<Vec<_>>())
}

pub(crate) fn inst(s: &mut Script, env: &HashMap<String, V>, i: &Ins) -> Result<V, String> {
    let (bits, poison) = parts(env, i)?;
    Ok(define(s, &bits, &poison, i.width))
}

/// The bits and the poison of instruction `i`, its operands from `env`:
/// [`inst`] with no definition (`crate::lift_steps` reads the bits in
/// integers, `crate::llvm_int`).
pub(crate) fn parts(env: &HashMap<String, V>, i: &Ins) -> Result<(String, String), String> {
    let w = i.width;
    Ok(match &i.kind {
        Kind::Bin { op, flags, a, b } => {
            let (a, b) = (operand(env, a, w)?, operand(env, b, w)?);
            let (bits, fail) = crate::llvm_ops::bin(op, flags, &a.bits, &b.bits, w)?;
            (bits, or(&[any_poison(&[&a, &b]), fail]))
        }
        Kind::Icmp {
            pred,
            samesign,
            w: aw,
            a,
            b,
        } => {
            let (a, b) = (operand(env, a, *aw)?, operand(env, b, *aw)?);
            let c = crate::llvm_ops::icmp(pred, &a.bits, &b.bits)?;
            let mut p = vec![any_poison(&[&a, &b])];
            if *samesign {
                let sign = |x: &str| extract(aw - 1, aw - 1, x);
                p.push(not(&eq(&sign(&a.bits), &sign(&b.bits))));
            }
            (ite(&c, &lit(1, 1), &lit(1, 0)), or(&p))
        }
        Kind::Select(c, a, b) => {
            let c = operand(env, c, 1)?;
            let (a, b) = (operand(env, a, w)?, operand(env, b, w)?);
            let on = eq(&c.bits, &lit(1, 1));
            let p = or(&[c.poison.clone(), ite(&on, &a.poison, &b.poison)]);
            (ite(&on, &a.bits, &b.bits), p)
        }
        Kind::Cast { op, flags, from, a } => {
            let a = operand(env, a, *from)?;
            let (bits, fail) = cast(op, flags, &a.bits, *from, w)?;
            (bits, or(&[a.poison.clone(), fail]))
        }
        Kind::Freeze(a) => (operand(env, a, w)?.bits, "false".to_string()),
        Kind::Intrinsic(name, args) => {
            // `llvm.abs`'s and `llvm.ctlz`'s flag is an `i1`; overflow flags take `i32`;
            // every other argument is `iw`
            let vs = args
                .iter()
                .enumerate()
                .map(|(k, (a, _))| match (name.as_str(), k) {
                    ("abs" | "ctlz", 1) => operand(env, a, 1),
                    ("sadd.overflow" | "ssub.overflow", _) => operand(env, a, 32),
                    _ => operand(env, a, w),
                })
                .collect::<Result<Vec<_>, _>>()?;
            let mut p: Vec<String> = vs.iter().map(|v| v.poison.clone()).collect();
            for ((_, r), v) in args.iter().zip(&vs) {
                if let Some(r) = r {
                    p.push(not(&within(&v.bits, w, *r)));
                }
            }
            if let [a, flag] = vs.as_slice()
                && name == "abs"
            {
                // is_int_min_poison: the result at INT_MIN is poison
                let int_min = eq(&a.bits, &lit(w, 1 << (w - 1)));
                p.push(and(&[eq(&flag.bits, &lit(1, 1)), int_min]));
            }
            if let [a, flag] = vs.as_slice()
                && name == "ctlz"
            {
                // is_zero_poison: the result at 0 is poison
                let is_zero = eq(&a.bits, &lit(w, 0));
                p.push(and(&[eq(&flag.bits, &lit(1, 1)), is_zero]));
            }
            let bits: Vec<&str> = vs.iter().map(|v| v.bits.as_str()).collect();
            (crate::llvm_ops::intrinsic(name, &bits, w)?, or(&p))
        }
        // a pure scalar call (#1026): the callee's function, uninterpreted
        // (`crate::llvm_scall::uf`), on its `noundef` arguments (a poison
        // one is undefined behaviour: the result poison)
        Kind::Call(f, args) => {
            let vs = args
                .iter()
                .map(|(aw, a)| operand(env, a, *aw))
                .collect::<Result<Vec<_>, _>>()?;
            let bits: Vec<&str> = vs.iter().map(|v| v.bits.as_str()).collect();
            let p: Vec<String> = vs.iter().map(|v| v.poison.clone()).collect();
            (app(&crate::llvm_scall::uf(f), &bits), or(&p))
        }
        Kind::Assume(_) => return Err("llvm.assume has no value".to_string()),
        Kind::NoPanic { .. } => return Err("a guarded panic has no value".to_string()),
        Kind::Store { .. } => return Err("a run-time store has no value".to_string()),
        // the word of the data memory at `base + zext(idx)`; its poison is
        // the index's (a load from a poison address is undefined behaviour,
        // which the lift certificate's `oob` claim refutes)
        Kind::Load {
            base, idx, from, ..
        } => {
            let x = operand(env, idx, *from)?;
            let idx32 = if *from > 32 {
                extract(31, 0, &x.bits)
            } else {
                crate::smtlib::zext(32 - from, &x.bits)
            };
            let addr = app("bvadd", &[&lit(32, u64::from(*base)), &idx32]);
            let word = app("select", &[crate::llvm_mem::DATA, &addr]);
            // a narrow array's word is its element zero-extended (the
            // layout, `crate::llvm_mem`): its low bits are the element
            let bits = match i.width {
                32 => word,
                w => format!("((_ extract {} 0) {word})", w - 1),
            };
            (bits, x.poison)
        }
    })
}

/// The Euclid reading of `udiv`/`urem` at width `w` (#158): fresh `q` and
/// `r` of width `w` with, when `b` is not 0, `zext(a) = zext(q)*zext(b) +
/// zext(r)` (64-bit, written as `q*b <= zext(a)` and `zext(a) - q*b =
/// zext(r)`) and `r < b`. For `b != 0` the quotient and remainder of
/// unsigned division are the unique such pair, so this is exactly
/// LangRef's `udiv`/`urem`, and SMT-LIB's `bvudiv`/`bvurem` (pinned by a
/// Z3 test at 8 bits). It is not a new trusted fact, only another equally
/// faithful reading. Division by 0 is undefined behaviour, already a
/// named precondition (`crate::llvm_walk`); there `q` and `r` are any
/// words. The structural lift check's division lemmas use it
/// (`crate::lift_div`): Z3 decides no lemma that links a 32-bit run-time
/// `bvudiv` to anything else. Every other query keeps `bvudiv`/`bvurem`
/// (`crate::llvm_ops::bin`), which Z3 decides at the widths and forms it
/// proves today. Gives `q` and `r`.
pub(crate) fn euclid(s: &mut Script, tag: &str, a: &str, b: &str, w: u32) -> (String, String) {
    let q = s.declare(&format!("euclid_q_{tag}"), Sort::Bv(w));
    let r = s.declare(&format!("euclid_r_{tag}"), Sort::Bv(w));
    let z = |x: &str| zext(64 - w, x);
    let qb = mul(64, &z(&q), &z(b));
    let holds = and(&[
        app("bvule", &[&qb, &z(a)]),
        eq(&app("bvsub", &[&z(a), &qb]), &z(&r)),
        app("bvult", &[&r, b]),
    ]);
    let nonzero = not(&eq(b, &lit(w, 0)));
    s.assert_named(&format!("euclid_{tag}"), &app("=>", &[&nonzero, &holds]));
    (q, r)
}

/// `udiv`/`urem` instruction `i` read by [`euclid`]: its value, and the
/// reading's `q` and `r`.
pub(crate) fn division(
    s: &mut Script,
    env: &HashMap<String, V>,
    i: &Ins,
) -> Result<(V, String, String), String> {
    let Kind::Bin { op, flags, a, b } = &i.kind else {
        return Err("not a division".into());
    };
    let w = i.width;
    let (a, b) = (operand(env, a, w)?, operand(env, b, w)?);
    let tag = i.name.clone().unwrap_or_default();
    let (q, r) = euclid(s, &tag, &a.bits, &b.bits, w);
    let (bits, fail) = crate::llvm_ops::division(op, flags, &q, &r, w);
    let v = define(s, &bits, &or(&[any_poison(&[&a, &b]), fail]), w);
    Ok((v, q, r))
}

/// A cast's bits and the condition under which its flags make it poison.
fn cast(
    op: &str,
    flags: &[String],
    a: &str,
    from: u32,
    to: u32,
) -> Result<(String, String), String> {
    let has = |f: &str| flags.iter().any(|x| x == f);
    let neg = eq(&extract(from - 1, from - 1, a), &lit(1, 1));
    match op {
        "zext" if to > from => Ok((
            zext(to - from, a),
            if has("nneg") { neg } else { "false".into() },
        )),
        "sext" if to > from => Ok((sext(to - from, a), "false".into())),
        "trunc" if to < from => {
            let t = extract(to - 1, 0, a);
            let mut fail = Vec::new();
            if has("nuw") {
                fail.push(not(&eq(&zext(from - to, &t), a)));
            }
            if has("nsw") {
                fail.push(not(&eq(&sext(from - to, &t), a)));
            }
            Ok((t, or(&fail)))
        }
        _ => Err(format!("cast `{op}` from i{from} to i{to}")),
    }
}

pub(crate) fn call_panic(
    env: &HashMap<String, V>,
    f: &str,
    args: &[(u32, Arg)],
) -> Result<(String, String), String> {
    let values = args
        .iter()
        .map(|(w, a)| operand(env, a, *w))
        .collect::<Result<Vec<_>, _>>()?;
    let bits = values.iter().map(|v| v.bits.as_str()).collect::<Vec<_>>();
    let panic = app(&crate::llvm_scall::panic_uf(f), &bits);
    let poison = values.into_iter().map(|v| v.poison).collect::<Vec<_>>();
    Ok((panic, or(&poison)))
}
