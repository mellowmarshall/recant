//! Two-word `i64` values (#496): a function with no slice parameter may
//! hold `i64` values whose high words it reads, each as two 32-bit words.
//!
//! **The form.** An `i64` value is a parameter `i64 noundef %v`, or the
//! result of `sext i32 a to i64`, `zext i32 a to i64` (#1229), `add i64
//! a, b`, `sub i64 a, b` (#536: RV32IM's split of `srem i64`), `mul i64 a, b`, `or i64 a, b` (#1011), `ashr
//! i64 a, k` (a constant `k` from 1 to 31, or 63), `sdiv i64 a, 2^k` (`k`
//! from 1 to 31), `sdiv` or `srem i64 a, d` (#498: a constant `d` from 3
//! to `2^31 - 1` that is no power of two, `crate::two64_div`), `select i1 c, i64 a, i64 b` (`a`, `b` constants), or `call i64 @llvm.smax.i64(a, b)`
//! / `@llvm.smin.i64(a, b)`, its operands such values or constants. It is
//! read only by these, by `icmp sgt`, `slt` or `ugt` (#1229) `i64 a, b`
//! and by `trunc i64 a to iK` (`K <= 32`). The real programs are `fir::round_sat_q15` and
//! `iir::round_sat_q14` (`(acc + 2^(s-1)) >> s` clamped to `i16`), and
//! `quant::saturating_rounding_doubling_high_mul` (the 64-bit product of
//! two `sext` words, `icmp sgt`, `select`, `sdiv` by `2^31`), and
//! `q16::wrap_angle` (`sdiv` and `srem` by 411,774; on RV32IM LLVM writes
//! the `srem` as `sdiv`, `mul` and `sub`), and `harmonic::exceeds`
//! (`den·p > num·p1`: two products of `zext i32` words, `icmp ugt`).
//!
//! **The reading.** Each `i64` value `%v` is the two words `%v.lo` (bits 0
//! to 31) and `%v.hi` (bits 32 to 63), and each 64-bit instruction is a
//! fixed group of 32-bit instructions on its own line (its other values
//! `%v.t1`, `%v.t2`, ...; `a.lo` of a constant is its low 32 bits), the
//! groups of `crate::two64_groups` (that file states each one).
//!
//! An `i64` parameter is the two parameters `%v.lo`, `%v.hi`, in that
//! order. The flags (`nuw nsw exact samesign`) only add poison; the groups
//! carry none. Every other construct of `i64` (a `phi`, a `zext` of `i1`,
//! an `icmp` other than `sgt`, `slt` or `ugt`, a non-local `ret i64`, ...) is
//! refused by the 32-bit reading itself, or by the group's reader here.
//!
//! **Where it applies.** The parser reads `i64` this way only when the
//! normal reading and the low-word reading (`crate::low64`) refuse a
//! function with no slice capacities, and [`check`] then holds. Else the
//! first refusal stands as it was (`crate::parse::function_with`). The
//! function is then a 32-bit function, lifted by the rule table as it is.
//! recant-smt reads the form again on its own (`llvm_two64`) and proves
//! each group against its 64-bit reading.

use crate::error::Error;
use crate::llvm::{Function, Inst, Intrinsic, Op, Operand, Term};
use crate::parse::{FLAGS, Open, Reader, group, parts};
use crate::two64_groups::{self as g, Wide};
use std::collections::BTreeSet;

/// What the refusals of the form say it is (shared by `recant-smt`'s independent
/// `llvm_two64` reader as the single authoritative diagnostic text).
pub const FORM: &str = "a two-word `i64` value is an `i64 noundef` parameter, constant-offset `load i64`, `zext i16`, `zext i32`, `sext i8`, `sext i16`, `sext i32`, `add`, `sub`, `mul`, `and`, `or`, `shl` by 1 to 31 or by a `zext nneg i32` count, `lshr` by 1 to 31, `ashr` by 0 to 31 or 63, `sdiv` by 2^1 to 2^31, `sdiv` or `srem` by 3 to 2^31 - 1 not a power of two, `freeze`, `select`, `abs`, `smax` or `smin`, read by those, by constant-offset `store i64`, by `ret i64`, by `icmp sgt`, `icmp slt` or `icmp ugt` or by `trunc` to 32 bits or fewer";

/// Read function `name` of `ir` as two-word `i64` values: the reading,
/// or why the form does not hold on it.
pub fn read(ir: &str, name: &str) -> Result<Function, Error> {
    let g = crate::gate_text::gate(ir).map_err(|e| crate::gate_text::error(name, e))?;
    read_gated(&g, name)
}

/// Read function `name` of the gated IR `gated` as two-word `i64` values:
/// the reading, or why the form does not hold on it.
pub fn read_gated(gated: &crate::Gated<'_>, name: &str) -> Result<Function, Error> {
    let res = crate::parse_mode::Resolved::of(gated, name)?;
    read_resolved(gated, &res, name)
}

pub(crate) fn read_resolved(
    gated: &crate::Gated<'_>,
    res: &crate::parse_mode::Resolved<'_>,
    name: &str,
) -> Result<Function, Error> {
    let f = crate::parse::read_resolved(gated, res, name, &[], crate::parse_mode::Mode::Two)?;
    check(&f)?;
    Ok(f)
}

/// Whether the two-word reading `f` holds: constant-offset memory only, every value read is
/// defined, and no name is defined twice (a group's name taken).
pub fn check(f: &Function) -> Result<(), Error> {
    check_with(f, false)
}

/// [`check`]; with `sliced` (#1017, `crate::wide128_two`), a function with
/// slice parameters whose run-time indexed accesses are all loads of 32
/// bits or fewer holds too.
pub(crate) fn check_with(f: &Function, sliced: bool) -> Result<(), Error> {
    let refuse = |what: String| Error::Unsupported {
        func: f.name.clone(),
        line: f.line,
        construct: format!("{what} ({FORM})"),
    };
    if let Some(m) = &f.memory {
        let narrow = |i: &crate::llvm::Inst| match i.op {
            Op::Load(..) => sliced && i.width <= 32,
            Op::Store(a, ..) => sliced && m.arrays[a].slice && i.width <= 32,
            _ => false,
        };
        let dynamic = (!f.slices.is_empty() && !sliced)
            || m.arrays
                .iter()
                .any(|a| (a.shadow.is_some() && !(sliced && a.slice)) || a.init.is_some())
            || f.blocks.iter().any(|b| {
                b.insts
                    .iter()
                    .any(|i| matches!(i.op, Op::Load(..) | Op::Store(..)) && !narrow(i))
            });
        if dynamic {
            return Err(refuse(
                "a two-word `i64` value in a function with run-time indexed arrays".into(),
            ));
        }
    }
    let mut defined = BTreeSet::new();
    let names = f
        .params
        .iter()
        .map(|(n, _)| n)
        .chain(f.blocks.iter().flat_map(|b| {
            b.phis
                .iter()
                .map(|p| &p.name)
                .chain(b.insts.iter().map(|i| &i.name))
        }));
    for n in names {
        if !defined.insert(n.as_str()) {
            return Err(refuse(format!("the two-word name `%{n}` is taken")));
        }
    }
    for b in &f.blocks {
        let phis = b
            .phis
            .iter()
            .flat_map(|p| p.incoming.iter().map(|(o, _)| o));
        let insts = b.insts.iter().flat_map(|i| i.op.operands());
        let term = match &b.term {
            Term::CondBr(c, ..) => vec![c],
            Term::Ret(vs) => vs.iter().collect(),
            Term::Br(_) | Term::Stop => vec![],
        };
        for o in phis.chain(insts).chain(term) {
            if let Operand::Local(n) = o
                && !defined.contains(n.as_str())
            {
                return Err(refuse(format!(
                    "`%{n}` is read but not defined in the two-word reading (a 64-bit value is read only through its words)"
                )));
            }
        }
    }
    Ok(())
}

/// The first token of `s` that is not a flag.
fn ty(s: &str) -> Option<&str> {
    s.split_whitespace().find(|t| !FLAGS.contains(t))
}

pub(crate) fn word_shift_counts(lines: &[(usize, String)]) -> BTreeSet<String> {
    let mut extends = BTreeSet::new();
    let mut counts = BTreeSet::new();
    for (_, line) in lines {
        let Some((name, rhs)) = crate::line::text(line)
            .ok()
            .and_then(|text| crate::line::assignment(text.trim()))
        else {
            continue;
        };
        if rhs.starts_with("zext nneg i32 ") && rhs.ends_with(" to i64") {
            extends.insert(name);
        } else if let Some(rest) = rhs.strip_prefix("shl ")
            && ty(rest) == Some("i64")
            && let [_, count] = parts(rest)[..]
            && let Some(n) = count.strip_prefix('%')
        {
            counts.insert(n.trim_matches('"').to_string());
        }
    }
    extends.retain(|n| counts.contains(n));
    extends
}

impl Reader<'_> {
    /// A parameter of type `i64` as its two words, or `None` for any other
    /// type.
    pub(crate) fn two_param(
        &self,
        line: usize,
        p: &str,
    ) -> Result<Option<Vec<(String, u32)>>, Error> {
        if self.wide128
            && let Some(words) = crate::wide128_two::param(p)
        {
            return Ok(Some(words));
        }
        let toks: Vec<&str> = p.split_whitespace().collect();
        if toks.first() != Some(&"i64") {
            return Ok(None);
        }
        let name = match toks[..] {
            ["i64", "noundef", n] => n.strip_prefix('%').map(|n| n.trim_matches('"')),
            _ => None,
        };
        match name.filter(|n| !n.is_empty()) {
            Some(n) => Ok(Some(vec![(format!("{n}.lo"), 32), (format!("{n}.hi"), 32)])),
            None => Err(self.unsupported(
                line,
                format!("64-bit parameter `{p}` other than `i64 noundef %name` ({FORM})"),
            )),
        }
    }

    /// A 64-bit instruction of the form as its group, added to `b`:
    /// `false` for any other instruction.
    pub(crate) fn two_inst(
        &self,
        line: usize,
        name: &str,
        rhs: &str,
        b: &mut Open,
    ) -> Result<bool, Error> {
        let (op, rest) = rhs.split_once(' ').unwrap_or((rhs, ""));
        if op == "phi" && self.phi64 {
            return self.two_phi(line, name, rest, b);
        }
        let refuse = |op: &str| {
            self.unsupported(
                line,
                format!("64-bit `{op}` `%{name}` outside the two-word form ({FORM})"),
            )
        };
        let wide = |t: &str| -> Result<Wide, Error> {
            let t = t.split_whitespace().last().unwrap_or_default();
            if let Some(n) = t.strip_prefix('%') {
                return Ok(Wide::Local(n.trim_matches('"').to_string()));
            }
            t.parse::<i64>()
                .map(|v| Wide::Const(v as u64))
                .map_err(|_| refuse(op))
        };
        let narrow = |t: &str, w: u32| self.operand(line, t.split_whitespace().last(), w);
        let groups = match op {
            "add" | "sub" | "mul" | "and" | "or" | "shl" | "lshr" | "ashr" | "sdiv" | "srem"
                if ty(rest) == Some("i64") =>
            {
                let [a, c] = parts(rest)[..] else {
                    return Err(refuse(op));
                };
                let (a, c) = (wide(a)?, wide(c)?);
                match (op, &c) {
                    ("add", _) => g::add(name, &a, &c),
                    ("sub", _) => g::sub(name, &a, &c),
                    ("mul", _) => g::mul(name, &a, &c),
                    ("and", _) => g::and(name, &a, &c),
                    ("or", _) => g::or(name, &a, &c),
                    ("shl", Wide::Const(k @ 1..=31)) => g::shl(name, &a, *k as u32),
                    ("shl", Wide::Local(n)) if self.word_shift_counts.contains(n) => {
                        g::shl_by_word(name, &a, c.lo())
                    }
                    ("lshr", Wide::Const(k @ 1..=31)) => g::lshr(name, &a, *k as u32),
                    ("ashr", Wide::Const(0)) => g::freeze(name, &a),
                    ("ashr", Wide::Const(k @ 1..=31)) => g::ashr(name, &a, *k as u32),
                    ("ashr", Wide::Const(63)) => crate::two64_div::sign(name, &a),
                    ("sdiv" | "srem", Wide::Const(d)) if crate::two64_div::divisor(*d) => {
                        crate::two64_div::divide(name, &a, *d, op == "srem")
                    }
                    ("sdiv", Wide::Const(d))
                        if d.is_power_of_two() && (2..=1 << 31).contains(d) =>
                    {
                        g::sdiv(name, &a, d.trailing_zeros())
                    }
                    _ => return Err(refuse(op)),
                }
            }
            "zext" | "sext" | "trunc" => {
                let (from, to) = rest.split_once(" to ").ok_or_else(|| refuse(op))?;
                match (op, ty(from), to.trim()) {
                    ("zext", Some("i16"), "i64") => g::zext(name, narrow(from, 16)?, 16),
                    ("zext", Some("i8"), "i64") if self.wide128 => {
                        g::zext(name, narrow(from, 8)?, 8)
                    }
                    ("zext", Some("i32"), "i64") => g::zext32(name, narrow(from, 32)?),
                    ("zext", _, "i64") => return Err(refuse(op)),
                    ("sext", Some(t @ ("i8" | "i16")), "i64") => {
                        let w = self.ty(line, Some(t))?;
                        g::sext_narrow(name, narrow(from, w)?, w)
                    }
                    ("sext", Some("i32"), "i64") => g::sext(name, narrow(from, 32)?),
                    ("sext", _, "i64") => return Err(refuse(op)),
                    ("trunc", Some("i64"), to) => {
                        let w = self.ty(line, Some(to))?;
                        g::trunc(name, w, &wide(from)?)
                    }
                    _ => return Ok(false),
                }
            }
            "freeze" if ty(rest) == Some("i64") => g::freeze(name, &wide(rest)?),
            "icmp" => {
                let mut toks = rest.split_whitespace().filter(|t| !FLAGS.contains(t));
                let (pred, t) = (toks.next(), toks.next());
                if t != Some("i64") {
                    return Ok(false);
                }
                let [a, c] = parts(rest)[..] else {
                    return Err(refuse(op));
                };
                match pred {
                    Some("sgt") => g::sgt(name, &wide(a)?, &wide(c)?),
                    Some("slt") => g::slt(name, &wide(a)?, &wide(c)?),
                    Some("ugt") => g::ugt(name, &wide(a)?, &wide(c)?),
                    _ => return Err(refuse(op)),
                }
            }
            "select" => {
                let [c, x, y] = parts(rest)[..] else {
                    return Ok(false);
                };
                if ty(x) != Some("i64") {
                    return Ok(false);
                }
                if ty(c) != Some("i1") || ty(y) != Some("i64") {
                    return Err(refuse(op));
                }
                // constant arms use a mask (no product for abstract-product
                // certificates); non-constant arms use `Op::Select` per word
                // so an unchosen arm's poison never leaks
                match (wide(x)?, wide(y)?) {
                    (x @ Wide::Const(_), y @ Wide::Const(_)) => {
                        g::select(name, narrow(c, 1)?, &x, &y)
                    }
                    (x, y) => g::select_val(name, narrow(c, 1)?, &x, &y),
                }
            }
            _ if op == "call" || op.ends_with("tail") => {
                let Some(at) = rhs.find("@llvm.") else {
                    return Ok(false);
                };
                let f = match rhs[at..].split('(').next() {
                    Some("@llvm.smax.i64") => Intrinsic::Smax,
                    Some("@llvm.smin.i64") => Intrinsic::Smin,
                    Some("@llvm.abs.i64") => Intrinsic::Abs,
                    _ => return Ok(false),
                };
                let args = rhs[at..]
                    .find('(')
                    .and_then(|o| group(&rhs[at..], o))
                    .map(|(a, _)| parts(a))
                    .unwrap_or_default();
                if f == Intrinsic::Abs {
                    let [a, flag] = args[..] else {
                        return Err(refuse("abs"));
                    };
                    if ty(a) != Some("i64") || !matches!(flag.trim(), "i1 true" | "i1 false") {
                        return Err(refuse("abs"));
                    }
                    g::abs(name, &wide(a)?)
                } else {
                    let what = if f == Intrinsic::Smax { "smax" } else { "smin" };
                    let [a, c] = args[..] else {
                        return Err(refuse(what));
                    };
                    if ty(a) != Some("i64") || ty(c) != Some("i64") {
                        return Err(refuse(what));
                    }
                    g::minmax(name, f, &wide(a)?, &wide(c)?)
                }
            }
            _ => return Ok(false),
        };
        let Some(groups) = groups.filter(|_| !name.is_empty()) else {
            return Err(refuse(op));
        };
        b.insts
            .extend(groups.into_iter().map(|i| Inst { line, ..i }));
        Ok(true)
    }
}

#[cfg(test)]
mod meter_tests {
    #[test]
    fn two64_read_charges_each_attempt_once() {
        let ir = "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ntarget triple = \"x86_64-unknown-linux-gnu\"\n";
        let (r, w) = recant_meter::measure(|| super::read(ir, "missing"));
        assert!(r.is_err());
        assert_eq!(w.get(recant_meter::Unit::LiftIr), ir.len() as u64);
    }
}
