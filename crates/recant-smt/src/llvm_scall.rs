//! Calls of pure scalar functions of the module in the checker's reading
//! (#1026), written apart from the lifter's (`recant_lift::scall`).
//! Trusted code.
//!
//! A line of the gate's `scall` production (`crate::llvm_gate_scall`) is
//! read as [`Kind::Call`]: the callee's symbol and each argument with its
//! width, the instruction's width the result's ([`line`]). The function
//! read, each call is checked against its callee's `define` line
//! ([`check`]): parameters and result all `i1`, `i8`, `i16` or `i32`, the
//! arguments the parameters in number and width, the result the callee's.
//! [`callees`] reads every callee, transitively, once each, each after its
//! own callees; a call of a function on the chain of calls being read is
//! refused by name (`a recursive call of `@f``).

use crate::llvm_ir::{Func, Gated, Kind, arg, parens, split_top, width};
use crate::llvm_line::{Line, ins};

/// The words of a call's arguments `args` (inside its parentheses): each
/// one's width (its first word) and value (its last).
fn arguments(args: &str) -> Result<Vec<(u32, crate::llvm_ir::Arg)>, String> {
    split_top(args)
        .into_iter()
        .map(|a| {
            let w = width(a.split_whitespace().next().unwrap_or_default())?;
            Ok((w, arg(a.split_whitespace().last().unwrap_or_default(), w)?))
        })
        .collect()
}

/// `%name = ... call ... ret @callee(args)` (the gate's `scall`).
pub(crate) fn line(
    name: Option<String>,
    (callee, ret): (&str, &str),
    args: &str,
) -> Result<Line, String> {
    let w = width(ret)?;
    let args = arguments(args)?;
    ins(
        name,
        w,
        Kind::Call(callee.trim_matches('"').to_string(), args),
    )
}

/// The width of type word `t` when it is one of the four.
fn scalar(t: &str) -> Option<u32> {
    width(t).ok()
}

/// The widths of `@f`'s parameters and result as its `define` line in
/// `ir` writes them (`None`: a type outside the four), when the module
/// defines `@f`.
fn signature(ir: &str, f: &str) -> Option<(Vec<Option<u32>>, Option<u32>)> {
    let head = format!("@{f}(");
    let l = ir
        .lines()
        .find(|l| l.starts_with("define ") && l.contains(&head))?;
    let at = l.find(&head)?;
    let ret = l[..at].split_whitespace().last().and_then(scalar);
    let params = parens(l, at + head.len() - 1).ok()?;
    let params = split_top(params)
        .into_iter()
        .map(|p| p.split_whitespace().next().and_then(scalar))
        .collect();
    Some((params, ret))
}

/// Each call of `func` against its callee's `define` line in `ir`
/// (module doc): `Err` naming the first that is not the callee's.
pub(crate) fn check(ir: &str, func: &Func) -> Result<(), String> {
    for i in func.blocks.iter().flat_map(|b| &b.insts) {
        let Kind::Call(f, args) = &i.kind else {
            continue;
        };
        let Some((ps, r)) = signature(ir, f) else {
            return Err(format!(
                "the callee `@{f}` is no function the module defines"
            ));
        };
        let (Some(r), false) = (r, ps.contains(&None)) else {
            return Err(format!(
                "a call of `@{f}`, whose parameters and result are not all `i1`, `i8`, `i16` or `i32`"
            ));
        };
        if args.len() != ps.len() {
            return Err(format!(
                "a call of `@{f}` with {} arguments, the callee takes {}",
                args.len(),
                ps.len()
            ));
        }
        for (k, ((w, _), p)) in args.iter().zip(&ps).enumerate() {
            if Some(*w) != *p {
                return Err(format!(
                    "argument {k} of the call of `@{f}` an `i{w}`, the callee takes an `i{}`",
                    p.unwrap_or_default()
                ));
            }
        }
        if i.width != r {
            return Err(format!(
                "a call of `@{f}` for an `i{}`, the callee returns an `i{r}`",
                i.width
            ));
        }
    }
    Ok(())
}

/// The callees of `f`'s calls, each once in the order of its first call.
pub fn called(f: &Func) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for i in f.blocks.iter().flat_map(|b| &b.insts) {
        if let Kind::Call(g, _) = &i.kind
            && !out.contains(g)
        {
            out.push(g.clone());
        }
    }
    out
}

/// `f` with its calls checked ([`check`]) and its callees read
/// ([`callees`]).
pub(crate) fn with_callees(gated: &Gated<'_>, mut f: Func) -> Result<Func, String> {
    check(gated.ir(), &f)?;
    f.callees = callees(gated, &f)?;
    Ok(f)
}

/// Every callee of `f` in `gated`, read once, each after its own callees
/// (module doc).
pub fn callees(gated: &Gated<'_>, f: &Func) -> Result<Vec<Func>, String> {
    let mut out = Vec::new();
    down(gated, f, &mut vec![f.name.clone()], &mut out)?;
    Ok(out)
}

fn down(
    gated: &Gated<'_>,
    f: &Func,
    stack: &mut Vec<String>,
    out: &mut Vec<Func>,
) -> Result<(), String> {
    for g in called(f) {
        if stack.contains(&g) {
            return Err(format!("`@{}`: a recursive call of `@{g}`", f.name));
        }
        if out.iter().any(|c| c.name == g) {
            continue;
        }
        let c = crate::llvm_ir::read_alone(gated, &g, &[])
            .map_err(|e| format!("the callee `@{g}`: {e}"))?;
        check(gated.ir(), &c)?;
        stack.push(g);
        down(gated, &c, stack, out)?;
        stack.pop();
        out.push(c);
    }
    Ok(())
}

/// The uninterpreted function that stands for callee `@f` in a whole-run
/// encoding (#1026): `scall.` and its symbol, every character outside
/// `[A-Za-z0-9_]` `_`.
pub fn uf(f: &str) -> String {
    let id: String = f
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    format!("scall.{id}")
}

pub(crate) fn panic_uf(f: &str) -> String {
    format!("panic.{}", uf(f))
}

pub(crate) fn guarded(f: &Func, sym: &str) -> bool {
    let mut needed = vec![sym.to_string()];
    for callee in f.callees.iter().rev() {
        if needed.contains(&callee.name) {
            if direct_panic(callee) {
                return true;
            }
            needed.extend(called(callee));
        }
    }
    false
}

pub(crate) fn direct_panic(f: &Func) -> bool {
    f.blocks
        .iter()
        .flat_map(|b| &b.insts)
        .any(|i| matches!(i.kind, Kind::NoPanic { .. }))
}

/// Declare in `s` the function of each callee `f` calls ([`uf`]), once:
/// its arguments' and result's widths, as the calls state them (each the
/// callee's, [`check`]).
pub(crate) fn declare(s: &mut crate::smtlib::Script, f: &Func) {
    for i in f.blocks.iter().flat_map(|b| &b.insts) {
        if let Kind::Call(g, args) = &i.kind {
            let ps: Vec<String> = args
                .iter()
                .map(|(w, _)| format!("(_ BitVec {w})"))
                .collect();
            let decl = format!(
                "(declare-fun {} ({}) (_ BitVec {}))",
                uf(g),
                ps.join(" "),
                i.width
            );
            s.declare_fun(&decl);
            if guarded(f, g) {
                s.declare_fun(&format!(
                    "(declare-fun {} ({}) Bool)",
                    panic_uf(g),
                    ps.join(" ")
                ));
            }
        }
    }
}
