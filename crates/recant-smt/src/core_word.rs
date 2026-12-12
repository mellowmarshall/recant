//! The words of the core terms in QF_BV, read from spec/core/core.bend's
//! `eval` and `apply` (rules R-EXP, R-MUL, R-SHIFT, R-ROT), for the
//! `lower` certificates. It shares no code with recant-mir, nor with the
//! R-MIR encoding (`rmir_word`): each operator is written here from its
//! core.bend definition, so the two sides of a `lower` certificate are
//! two readings.
//!
//! - `ENot`, `EEq`, `ELt` give 1 for true and 0 for false (`b2w`); `ELt`
//!   is unsigned (`Word.cmp`).
//! - `EShl{a, k}` and `EShr{a, k}` shift by the constant `k` one bit at a
//!   time (`shlk`, `shrk`), so `k` ≥ 32 gives 0: the low `32 - k` bits move
//!   up (down) and zeros come in.
//! - `rotl=` and `rotr=` turn the word by `amt(k)`, the low 5 bits of the
//!   operand, one bit at a time (`rotlk`, `rotrk`; left moves bit i to bit
//!   i + 1): the high (low) half of the word doubled and shifted.
//! - `EMul` is the low 32 bits of the product, `(mul32 a b)`, the product
//!   the scripts define once (`crate::smtlib`).

use crate::core_terms::{Bin, Exp, Op};
use crate::smtlib::{app, eq, extract, ite, lit, mul, not, sext, zext};

/// Parse a 32-bit SMT-LIB bit-vector literal `(_ bv<v> 32)`.
pub(crate) fn bv32(term: &str) -> Option<u32> {
    term.strip_prefix("(_ bv")?
        .strip_suffix(" 32)")?
        .parse()
        .ok()
}

/// Whether `term` is an SMT-LIB bit-vector literal `(_ bv<v> <w>)`.
pub(crate) fn is_bv_lit(term: &str) -> bool {
    let Some((val, width)) = term
        .strip_prefix("(_ bv")
        .and_then(|r| r.strip_suffix(')'))
        .and_then(|r| r.split_once(' '))
    else {
        return false;
    };
    !val.is_empty()
        && val.bytes().all(|b| b.is_ascii_digit())
        && !width.is_empty()
        && width.bytes().all(|b| b.is_ascii_digit())
}

/// Whether `term` is one balanced SMT-LIB atom or parenthesized form.
pub(crate) fn is_single_term(term: &str) -> bool {
    if term.is_empty() {
        return false;
    }
    if !term.starts_with('(') {
        return !term.contains([' ', '(', ')']);
    }
    let mut depth = 0usize;
    for (i, ch) in term.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return i + 1 == term.len();
                }
            }
            _ => {}
        }
    }
    false
}

/// Boolean negation folded on constants and double negations.
pub(crate) fn not_bool(b: &str) -> String {
    match b {
        "true" => "false".to_string(),
        "false" => "true".to_string(),
        _ => {
            if let Some(inner) = b.strip_prefix("(not ").and_then(|r| r.strip_suffix(')'))
                && is_single_term(inner)
            {
                return inner.to_string();
            }
            not(b)
        }
    }
}

/// The word of `e` on a store whose variable `i` is the term `store[i]`;
/// `None` when `e` reads a variable the store has not (core.bend `vars_in`
/// rules this out for a checked term).
pub fn eval(e: &Exp, store: &[String]) -> Option<String> {
    Some(match e {
        Exp::Lit(v) => lit(32, u64::from(*v)),
        Exp::Var(x) => store.get(*x)?.clone(),
        Exp::Bin(op, a, b) => fold_bin(*op, eval(a, store)?, eval(b, store)?),
        Exp::Not(a) => {
            let a = eval(a, store)?;
            match bv32(&a) {
                Some(v) => lit(32, u64::from(v == 0)),
                None => b2w(&not_bool(&truth(&a))),
            }
        }
        Exp::Shl(a, k) => {
            let a = eval(a, store)?;
            match (*k, bv32(&a)) {
                (0, _) => a,
                (k, _) if k >= 32 => lit(32, 0),
                (k, Some(av)) => lit(32, u64::from(av << k)),
                (k, None) => app("concat", &[&extract(31 - k, 0, &a), &lit(k, 0)]),
            }
        }
        Exp::Shr(a, k) => {
            let a = eval(a, store)?;
            match (*k, bv32(&a)) {
                (0, _) => a,
                (k, _) if k >= 32 => lit(32, 0),
                (k, Some(av)) => lit(32, u64::from(av >> k)),
                (k, None) => app("concat", &[&lit(k, 0), &extract(31, k, &a)]),
            }
        }
    })
}

fn fold_bin(op: Bin, a: String, b: String) -> String {
    let (av, bv) = (bv32(&a), bv32(&b));
    if let (Some(av), Some(bv)) = (av, bv) {
        let v = match op {
            Bin::Add => av.wrapping_add(bv),
            Bin::Sub => av.wrapping_sub(bv),
            Bin::Xor => av ^ bv,
            Bin::And => av & bv,
            Bin::Or => av | bv,
            Bin::Eq => u32::from(av == bv),
            Bin::Lt => u32::from(av < bv),
            Bin::Mul => av.wrapping_mul(bv),
            Bin::Shl => av.checked_shl(bv).unwrap_or(0),
            Bin::Shr => av.checked_shr(bv).unwrap_or(0),
            Bin::Sar => ((av as i32) >> bv.min(31)) as u32,
        };
        return lit(32, u64::from(v));
    }
    match op {
        Bin::Add => match (av, bv) {
            (Some(0), _) => b,
            (_, Some(0)) => a,
            _ => app("bvadd", &[&a, &b]),
        },
        Bin::Sub => match bv {
            Some(0) => a,
            _ if a == b => lit(32, 0),
            _ => app("bvsub", &[&a, &b]),
        },
        Bin::Xor => match (av, bv) {
            (Some(0), _) => b,
            (_, Some(0)) => a,
            _ if a == b => lit(32, 0),
            _ => app("bvxor", &[&a, &b]),
        },
        Bin::And => match (av, bv) {
            (Some(0), _) | (_, Some(0)) => lit(32, 0),
            (Some(u32::MAX), _) => b,
            (_, Some(u32::MAX)) => a,
            _ if a == b => a,
            _ => app("bvand", &[&a, &b]),
        },
        Bin::Or => match (av, bv) {
            (Some(0), _) => b,
            (_, Some(0)) => a,
            (Some(u32::MAX), _) | (_, Some(u32::MAX)) => lit(32, u64::from(u32::MAX)),
            _ if a == b => a,
            _ => app("bvor", &[&a, &b]),
        },
        Bin::Eq => match a == b {
            true => lit(32, 1),
            false => b2w(&eq(&a, &b)),
        },
        Bin::Lt => match (av, bv) {
            (_, Some(0)) | (Some(u32::MAX), _) => lit(32, 0),
            _ if a == b => lit(32, 0),
            _ => b2w(&app("bvult", &[&a, &b])),
        },
        Bin::Mul => match (av, bv) {
            (Some(0), _) | (_, Some(0)) => lit(32, 0),
            (Some(1), _) => b,
            (_, Some(1)) => a,
            _ => mul(32, &a, &b),
        },
        Bin::Shl => match (av, bv) {
            (Some(0), _) => lit(32, 0),
            (_, Some(0)) => a,
            (_, Some(k)) if k >= 32 => lit(32, 0),
            (_, Some(k)) => app("concat", &[&extract(31 - k, 0, &a), &lit(k, 0)]),
            _ => app("bvshl", &[&a, &b]),
        },
        Bin::Shr => match (av, bv) {
            (Some(0), _) => lit(32, 0),
            (_, Some(0)) => a,
            (_, Some(k)) if k >= 32 => lit(32, 0),
            (_, Some(k)) => app("concat", &[&lit(k, 0), &extract(31, k, &a)]),
            _ => app("bvlshr", &[&a, &b]),
        },
        Bin::Sar => match (av, bv) {
            (Some(0), _) => lit(32, 0),
            (Some(u32::MAX), _) => lit(32, u64::from(u32::MAX)),
            (_, Some(0)) => a,
            (_, Some(k)) => {
                let s = k.min(31);
                sext(s, &extract(31, s, &a))
            }
            _ => app("bvashr", &[&a, &b]),
        },
    }
}

/// A word is true when it is not zero (core.bend `truth`).
pub fn truth(w: &str) -> String {
    if let Some(v) = bv32(w) {
        return (v != 0).to_string();
    }
    if let Some(cond) = w
        .strip_prefix("(ite ")
        .and_then(|r| r.strip_suffix(" (_ bv1 32) (_ bv0 32))"))
        && is_single_term(cond)
    {
        return cond.to_string();
    }
    not(&eq(w, &lit(32, 0)))
}

/// 1 for true, 0 for false (core.bend `b2w`).
fn b2w(b: &str) -> String {
    match b {
        "true" => lit(32, 1),
        "false" => lit(32, 0),
        _ => ite(b, &lit(32, 1), &lit(32, 0)),
    }
}

/// `apply(op, h, k)`.
pub fn apply(op: Op, h: &str, k: &str) -> String {
    let (hv, kv) = (bv32(h), bv32(k));
    if let (Some(hv), Some(kv)) = (hv, kv) {
        let v = match op {
            Op::Add => hv.wrapping_add(kv),
            Op::Sub => hv.wrapping_sub(kv),
            Op::Xor => hv ^ kv,
            Op::Rotl => hv.rotate_left(kv & 31),
            Op::Rotr => hv.rotate_right(kv & 31),
        };
        return lit(32, u64::from(v));
    }
    match op {
        Op::Add => match (hv, kv) {
            (Some(0), _) => k.to_string(),
            (_, Some(0)) => h.to_string(),
            _ => app("bvadd", &[h, k]),
        },
        Op::Sub => match kv {
            Some(0) => h.to_string(),
            _ if h == k => lit(32, 0),
            _ => app("bvsub", &[h, k]),
        },
        Op::Xor => match (hv, kv) {
            (Some(0), _) => k.to_string(),
            (_, Some(0)) => h.to_string(),
            _ if h == k => lit(32, 0),
            _ => app("bvxor", &[h, k]),
        },
        Op::Rotl => match (hv, kv) {
            (Some(0), _) => lit(32, 0),
            (Some(u32::MAX), _) => lit(32, u64::from(u32::MAX)),
            (_, Some(kv)) => match kv & 31 {
                0 => h.to_string(),
                r => app("concat", &[&extract(31 - r, 0, h), &extract(31, 32 - r, h)]),
            },
            _ => {
                let amt = zext(59, &extract(4, 0, k));
                let twice = app("concat", &[h, h]);
                extract(63, 32, &app("bvshl", &[&twice, &amt]))
            }
        },
        Op::Rotr => match (hv, kv) {
            (Some(0), _) => lit(32, 0),
            (Some(u32::MAX), _) => lit(32, u64::from(u32::MAX)),
            (_, Some(kv)) => match kv & 31 {
                0 => h.to_string(),
                r => app("concat", &[&extract(r - 1, 0, h), &extract(31, r, h)]),
            },
            _ => {
                let amt = zext(59, &extract(4, 0, k));
                let twice = app("concat", &[h, h]);
                extract(31, 0, &app("bvlshr", &[&twice, &amt]))
            }
        },
    }
}
