//! One instruction line of the LLVM IR subset (`crate::llvm_ir` reads the
//! function around it).

use crate::llvm_ir::{
    Arg, Ins, Kind, Param, Phi, Range, Term, arg, parens, range_with, split_top, width_with,
};
use std::collections::HashMap;

/// Function-scoped `{ i32, i1 }` signed overflow calls (`is_add, a, b`).
pub(crate) type Overflows = HashMap<String, (bool, Arg, Arg)>;

/// What a line holds.
pub(crate) enum Line {
    /// A `phi`.
    Phi(Phi),
    /// Another instruction.
    Ins(Ins),
    /// A terminator.
    Term(Term),
    /// Nothing that computes (a debug intrinsic call).
    Skip,
    /// A call, with no result, of a function that is not an intrinsic
    /// (`crate::llvm_panic`).
    Call(String),
    /// `unreachable`.
    Unreachable,
}

const BINS: [&str; 11] = [
    "add", "sub", "mul", "and", "or", "xor", "shl", "lshr", "ashr", "udiv", "urem",
];
const BIN_FLAGS: [&str; 4] = ["nuw", "nsw", "exact", "disjoint"];
const CASTS: [&str; 3] = ["zext", "sext", "trunc"];
const CAST_FLAGS: [&str; 3] = ["nneg", "nuw", "nsw"];
const PREDS: [&str; 10] = [
    "eq", "ne", "ugt", "uge", "ult", "ule", "sgt", "sge", "slt", "sle",
];
const INTRINSICS: [&str; 13] = [
    "fshl",
    "fshr",
    "umin",
    "umax",
    "smin",
    "smax",
    "abs",
    "bitreverse",
    "bswap",
    "scmp",
    "ctpop",
    "usub.sat",
    "ctlz",
];

/// `ty v` as `v` at the width of `ty`.
fn typed(s: &str, allow_64: bool) -> Result<(u32, Arg), String> {
    let (ty, v) = s.trim().split_once(' ').ok_or(format!("operand `{s}`"))?;
    let w = width_with(ty, allow_64)?;
    Ok((w, arg(v, w)?))
}

/// Read one line (comments and metadata already cut).
pub(crate) fn line_with(text: &str, allow_64: bool) -> Result<Line, String> {
    line_with_overflows(text, allow_64, &mut Overflows::new())
}

/// Read one line, tracking `{ i32, i1 }` signed overflow aggregates in `overflows`.
pub(crate) fn line_with_overflows(
    text: &str,
    allow_64: bool,
    overflows: &mut Overflows,
) -> Result<Line, String> {
    let (name, rest) = match text.split_once(" = ") {
        Some((n, r)) if n.starts_with('%') => (Some(n[1..].trim_matches('"').to_string()), r),
        _ => (None, text),
    };
    let (op, tail) = rest.split_once(' ').unwrap_or((rest, ""));
    match (name, op) {
        (None, "br") => branch(tail, allow_64).map(Line::Term),
        (None, "unreachable") if tail.is_empty() => Ok(Line::Unreachable),
        (Some(n), "phi") => phi(n, tail, allow_64).map(Line::Phi),
        (Some(n), o) if BINS.contains(&o) => bin(n, o, tail, allow_64),
        // a 64-bit `sdiv` (#496) or `srem` (#498) for the two-word
        // reading's groups; no other reading evaluates them
        // (`crate::llvm_ops::bin` refuses them)
        (Some(n), o @ ("sdiv" | "srem")) if allow_64 => match bin(n, o, tail, true)? {
            Line::Ins(i) if i.width == 64 => Ok(Line::Ins(i)),
            _ => Err(format!("`{o}` below 64 bits is outside the subset")),
        },
        (Some(n), "icmp") => icmp(n, tail, allow_64),
        (Some(n), "select") => {
            let ops = split_top(tail);
            let [c, a, b] = ops.as_slice() else {
                return Err("select needs three operands".to_string());
            };
            let (cw, c) = typed(c, allow_64)?;
            let ((w, a), (bw, b)) = (typed(a, allow_64)?, typed(b, allow_64)?);
            if cw != 1 || w != bw {
                return Err("select operand widths".to_string());
            }
            ins(Some(n), w, Kind::Select(c, a, b))
        }
        (Some(n), o) if CASTS.contains(&o) => cast(n, o, tail, allow_64),
        (Some(n), "freeze") => {
            let (w, a) = typed(tail, allow_64)?;
            ins(Some(n), w, Kind::Freeze(a))
        }
        (Some(n), "extractvalue") => extractvalue(n, tail, overflows),
        (n, "call" | "tail") => call(n, rest, allow_64, overflows),
        (_, o) => Err(format!("`{o}` is outside the subset")),
    }
}

fn extractvalue(name: String, tail: &str, overflows: &Overflows) -> Result<Line, String> {
    let rest = tail
        .strip_prefix("{ i32, i1 } ")
        .ok_or_else(|| "`extractvalue` of another type".to_string())?;
    let ops = split_top(rest);
    let [agg, idx] = ops.as_slice() else {
        return Err("extractvalue form".to_string());
    };
    let agg = agg
        .trim()
        .strip_prefix('%')
        .map(|n| n.trim_matches('"'))
        .ok_or_else(|| "extractvalue aggregate".to_string())?;
    let (is_add, a, b) = overflows
        .get(agg)
        .cloned()
        .ok_or_else(|| format!("`extractvalue` of aggregate `%{agg}`"))?;
    match idx.trim() {
        "0" => ins(
            Some(name),
            32,
            Kind::Bin {
                op: if is_add { "add" } else { "sub" }.to_string(),
                flags: Vec::new(),
                a,
                b,
            },
        ),
        "1" => ins(
            Some(name),
            1,
            Kind::Intrinsic(
                if is_add {
                    "sadd.overflow"
                } else {
                    "ssub.overflow"
                }
                .to_string(),
                vec![(a, None), (b, None)],
            ),
        ),
        other => Err(format!("`extractvalue` index `{other}` out of bounds")),
    }
}

pub(crate) fn ins(name: Option<String>, width: u32, kind: Kind) -> Result<Line, String> {
    Ok(Line::Ins(Ins { name, width, kind }))
}

/// Leading flags of `allowed` off `s`, then the rest.
fn flags<'s>(s: &'s str, allowed: &[&str]) -> (Vec<String>, &'s str) {
    let mut fl = Vec::new();
    let mut s = s.trim();
    while let Some((f, r)) = s.split_once(' ') {
        if !allowed.contains(&f) {
            break;
        }
        fl.push(f.to_string());
        s = r.trim();
    }
    (fl, s)
}

fn branch(tail: &str, allow_64: bool) -> Result<Term, String> {
    let label = |s: &str| {
        s.trim()
            .strip_prefix("label %")
            .map(|l| l.trim_matches('"').to_string())
            .ok_or(format!("branch target `{s}`"))
    };
    match split_top(tail).as_slice() {
        [l] => Ok(Term::Br(label(l)?)),
        [c, t, f] => match typed(c, allow_64)? {
            (1, c) => Ok(Term::CondBr(c, label(t)?, label(f)?)),
            _ => Err("branch condition is not i1".to_string()),
        },
        _ => Err("branch form".to_string()),
    }
}

fn phi(name: String, tail: &str, allow_64: bool) -> Result<Phi, String> {
    let (ty, list) = tail.trim().split_once(' ').ok_or("phi")?;
    let w = width_with(ty, allow_64)?;
    let incoming = split_top(list)
        .into_iter()
        .map(|edge| {
            let inner = edge
                .trim()
                .strip_prefix('[')
                .and_then(|e| e.strip_suffix(']'))
                .ok_or(format!("phi edge `{edge}`"))?;
            let (v, l) = inner.split_once(',').ok_or(format!("phi edge `{edge}`"))?;
            let l = l
                .trim()
                .strip_prefix('%')
                .ok_or(format!("phi label `{l}`"))?;
            Ok((arg(v, w)?, l.trim_matches('"').to_string()))
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(Phi {
        name,
        width: w,
        incoming,
    })
}

fn bin(name: String, op: &str, tail: &str, allow_64: bool) -> Result<Line, String> {
    let (fl, rest) = flags(tail, &BIN_FLAGS);
    let (ty, ops) = rest.split_once(' ').ok_or("binary operands")?;
    let w = width_with(ty, allow_64)?;
    let [a, b] = split_top(ops)[..] else {
        return Err("binary operands".to_string());
    };
    let (a, b) = (arg(a, w)?, arg(b, w)?);
    let kind = Kind::Bin {
        op: op.to_string(),
        flags: fl,
        a,
        b,
    };
    ins(Some(name), w, kind)
}

fn icmp(name: String, tail: &str, allow_64: bool) -> Result<Line, String> {
    let (fl, rest) = flags(tail, &["samesign"]);
    let (pred, rest) = rest.split_once(' ').ok_or("icmp")?;
    if !PREDS.contains(&pred) {
        return Err(format!("predicate `{pred}`"));
    }
    let (ty, ops) = rest.split_once(' ').ok_or("icmp operands")?;
    let w = width_with(ty, allow_64)?;
    let [a, b] = split_top(ops)[..] else {
        return Err("icmp operands".to_string());
    };
    let kind = Kind::Icmp {
        pred: pred.to_string(),
        samesign: !fl.is_empty(),
        w,
        a: arg(a, w)?,
        b: arg(b, w)?,
    };
    ins(Some(name), 1, kind)
}

fn cast(name: String, op: &str, tail: &str, allow_64: bool) -> Result<Line, String> {
    let (fl, rest) = flags(tail, &CAST_FLAGS);
    let (src, to) = rest.split_once(" to ").ok_or("cast form")?;
    let (from, a) = typed(src, allow_64)?;
    let w = width_with(to.trim(), allow_64)?;
    let kind = Kind::Cast {
        op: op.to_string(),
        flags: fl,
        from,
        a,
    };
    ins(Some(name), w, kind)
}

/// The declaration of a `noalias` scope, dropped ([`call`]).
const NOALIAS_SCOPE: &str = "llvm.experimental.noalias.scope.decl";

/// `[tail] call [attributes] ty @llvm.<f>.<ty>(args)`.
fn call(
    name: Option<String>,
    rest: &str,
    allow_64: bool,
    overflows: &mut Overflows,
) -> Result<Line, String> {
    let at = rest.find('@').ok_or("a call without a callee")?;
    let open = rest[at..].find('(').ok_or("call arguments")? + at;
    let callee = &rest[at + 1..open];
    if name.is_none() && !callee.starts_with("llvm.") {
        return Ok(Line::Call(callee.trim_matches('"').to_string()));
    }
    let ret = rest[..at].split_whitespace().last().unwrap_or_default();
    if name.is_some() && !callee.starts_with("llvm.") {
        // a pure scalar function of the module (`crate::llvm_scall`)
        return crate::llvm_scall::line(name, (callee, ret), parens(rest, open)?);
    }
    let args = split_top(parens(rest, open)?).into_iter().map(
        |a| -> Result<(u32, Arg, Option<Range>), String> {
            let toks: Vec<&str> = a.split_whitespace().collect();
            let (first, last) = (toks.first().copied(), toks.last().copied());
            let w = width_with(first.unwrap_or_default(), allow_64)?;
            Ok((
                w,
                arg(last.unwrap_or_default(), w)?,
                range_with(a, allow_64)?,
            ))
        },
    );
    if callee.starts_with("llvm.dbg.") {
        return Ok(Line::Skip);
    }
    // the scope of `!alias.scope` and `!noalias` metadata, which this
    // reading never reads: those only add undefined behaviour (an access
    // that aliases another scope's), so a reading without them claims its
    // results on every run LLVM defines, and more (#387)
    if callee == NOALIAS_SCOPE {
        return match (name, rest[open..].trim()) {
            (None, a) if a.starts_with("(metadata !") && a.ends_with(')') => Ok(Line::Skip),
            _ => Err(format!("@{NOALIAS_SCOPE} form")),
        };
    }
    let args = args.collect::<Result<Vec<_>, _>>()?;
    if callee == "llvm.assume" {
        return match (name, args.as_slice()) {
            (None, [(1, a, None)]) => ins(None, 1, Kind::Assume(a.clone())),
            _ => Err("llvm.assume form".to_string()),
        };
    }
    if matches!(
        callee,
        "llvm.sadd.with.overflow.i32" | "llvm.ssub.with.overflow.i32"
    ) {
        if !rest[..at].trim_end().ends_with("{ i32, i1 }") {
            return Err(format!("a call of @{callee}"));
        }
        return match (name, args.as_slice()) {
            (Some(n), [(32, a, None), (32, b, None)]) => {
                overflows.insert(
                    n,
                    (
                        callee == "llvm.sadd.with.overflow.i32",
                        a.clone(),
                        b.clone(),
                    ),
                );
                Ok(Line::Skip)
            }
            _ => Err(format!("@{callee} form")),
        };
    }
    let w = width_with(ret, allow_64)?;
    // `llvm.<f>.<ret>`, or `llvm.scmp.<ret>.<ret>`: this reading takes
    // the three-way compare only on operands of the result's width;
    // `usub.sat` and `ctlz` are `i32`-only (#640), and `bswap` (#722)
    let base = match callee == format!("llvm.scmp.{ret}.{ret}") {
        true => Some("scmp"),
        false => callee
            .strip_prefix("llvm.")
            .and_then(|c| c.strip_suffix(&format!(".{ret}")))
            .filter(|c| {
                *c != "scmp"
                    && INTRINSICS.contains(c)
                    && (!matches!(*c, "usub.sat" | "ctlz" | "bswap") || w == 32)
            }),
    }
    .ok_or(format!("a call of @{callee}"))?;
    // `llvm.abs`'s last argument is its `i1` constant flag; `llvm.ctlz.i32`
    // takes `i1 false` (`is_zero_poison = false`) only
    let flag = match (base, args.last()) {
        ("abs", Some((1, Arg::Int(_), None))) => 1,
        ("abs", _) => return Err("llvm.abs needs an i1 constant flag".to_string()),
        ("ctlz", Some((1, Arg::Int(0), None))) => 1,
        ("ctlz", _) => {
            return Err("llvm.ctlz.i32 with is_zero_poison other than i1 false".to_string());
        }
        _ => 0,
    };
    if args[..args.len() - flag].iter().any(|(aw, _, _)| *aw != w) {
        return Err("intrinsic argument widths".to_string());
    }
    let args = args.into_iter().map(|(_, a, r)| (a, r)).collect();
    ins(name, w, Kind::Intrinsic(base.to_string(), args))
}

/// The implicit label of an unnamed entry block after numbered parameters `ps`.
pub(crate) fn entry_slot(ps: &[&str]) -> String {
    ps.iter()
        .filter_map(|p| p.split_whitespace().last()?.strip_prefix('%'))
        .filter(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
        .filter_map(|d| d.parse::<u32>().ok())
        .fold(0u64, |acc, v| acc.max(u64::from(v) + 1))
        .to_string()
}

/// Parse one scalar parameter of a `define` line.
pub(crate) fn param(p: &str, allow_64: bool) -> Result<Param, String> {
    let toks: Vec<&str> = p.split_whitespace().collect();
    let name = toks
        .last()
        .and_then(|t| t.strip_prefix('%'))
        .ok_or(format!("parameter `{p}` has no name"))?;
    Ok(Param {
        name: name.trim_matches('"').to_string(),
        width: width_with(toks[0], allow_64)?,
        noundef: toks.contains(&"noundef"),
        range: range_with(p, allow_64)?,
    })
}
