//! Calls of pure scalar functions of the module (#1026): `%v = call iW
//! @f(iK a, ...)` where `@f` is a `define` of the module whose parameters
//! and result are all integers of widths `1 8 16 32` (the gate's `scall`
//! production, `crate::gate_scall`). The inliner leaves such a call in
//! place; the reader reads it as [`Op::Call`] when the call's arguments
//! and result are the callee's parameters and result in number and width
//! (else it is refused by name), and the walk emits at its site:
//!
//! ```text
//! P__in0 ^= a0; ...; P__in{n-1} ^= a{n-1};   the arguments in
//! call P;                                     C: the callee's compute half
//! v op= r;                                    its copy, into v's ancilla
//! uncall P;                                   inv(C)
//! P__in{n-1} ^= a{n-1}; ...; P__in0 ^= a0;   the arguments out
//! ```
//!
//! The callee is lifted once alone under the copy contract
//! (`crate::scall_module`), to `C; out op= r; inv(C)`; its procedure `P`
//! ([`proc_name`]) is `C` with the callee's variables renamed into the
//! caller's store ([`var_name`]), and the site's `v op= r` is the copy
//! with `out` renamed `v`. So the site's middle three statements are the
//! callee's certified program itself (`uncall P` runs `inv(C)`, core's
//! inverse): from its inputs and zero ancillas it ends with its inputs
//! kept, `f(a)` in `v` and every ancilla 0, so every store variable of `P`
//! is 0 again after the site, whatever the caller's state, and the site
//! writes no caller variable but `v`. The site is its own inverse
//! statement list, so the caller's `inv(C)` runs it again: `v` back to 0.
//! (`P` holds `C` alone, not `C; copy; inv(C)`: half the code, which
//! keeps `aes128::sbox`'s procedure within PISA-T's signed 16-bit exit
//! offset, and two runs of `C` a site, not four.)

use crate::error::Error;
use crate::gate_index::ModuleIndex;
use crate::llvm::{Inst, Op, Operand};
use crate::parse::{Open, Reader, parts};
use crate::walk::{Bind, Role, Walk, ident, stmt, update};
use recant_ast::ast::{Expr, Name, Stmt, StmtKind, UpdateOp};
use recant_ast::span::Span;
use std::collections::HashMap;

/// The signature of a function the module defines: each parameter's
/// width and the result's (`None`: a type outside `i1 i8 i16 i32`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Sig {
    /// Each parameter's width.
    pub(crate) params: Vec<Option<u32>>,
    /// The result's width.
    pub(crate) ret: Option<u32>,
}

/// The scalar width of type word `t`.
fn scalar(t: &str) -> Option<u32> {
    match t {
        "i1" => Some(1),
        "i8" => Some(8),
        "i16" => Some(16),
        "i32" => Some(32),
        _ => None,
    }
}

/// The signature of every function the module defines, by symbol: each
/// parameter's first word and the word before the symbol; none when the
/// function body calls no function but an intrinsic.
pub(crate) fn signatures(index: &ModuleIndex<'_>, body_lines: &[&str]) -> HashMap<String, Sig> {
    let mut out = HashMap::new();
    let mut body = body_lines
        .get(1..)
        .unwrap_or_default()
        .iter()
        .take_while(|l| !l.starts_with('}'));
    if !body.any(|l| l.contains(" call ") && !l.contains("@llvm.")) {
        return out;
    }
    for l in index
        .defines()
        .iter()
        .map(|d| d.line)
        .filter(|l| l.starts_with("define "))
    {
        let Some(at) = l.find('@') else { continue };
        let Some(open) = l[at..].find('(').map(|o| at + o) else {
            continue;
        };
        let Some((params, _)) = crate::parse::group(l, open) else {
            continue;
        };
        let ret = l[..at].split_whitespace().last().and_then(scalar);
        let params = parts(params)
            .iter()
            .map(|p| p.split_whitespace().next().and_then(scalar))
            .collect();
        out.insert(l[at + 1..open].to_string(), Sig { params, ret });
    }
    out
}

/// The procedure a callee is lifted into: `p_` and its symbol as an
/// identifier, so no name of the caller's store or `main` is one.
pub fn proc_name(symbol: &str) -> String {
    format!("p_{}", ident(symbol))
}

/// Store variable `k` of procedure `p`'s inputs (`in{k}`), its output
/// (`out`) or an ancilla (its name in the callee's own lift):
/// `<p>__<name>`.
pub fn var_name(p: &str, name: &str) -> String {
    format!("{p}__{name}")
}

impl Reader<'_> {
    /// The call `s` of `@callee` (its arguments `args`, result type word
    /// `ret`) defining `name`, added to `b` as [`Op::Call`]; refused by
    /// name when its callee is no function of the module of scalar
    /// parameters and result, or its arguments and result are not the
    /// callee's in number and width.
    pub(crate) fn scall(
        &self,
        line: usize,
        (name, callee): (String, &str),
        (args, ret): (&str, Option<&str>),
        b: &mut Open,
    ) -> Result<(), Error> {
        let refuse = |m: String| Err(self.unsupported(line, m));
        let Some(sig) = self.sigs.get(callee) else {
            return refuse(format!(
                "call to `@{callee}`, no function the module defines"
            ));
        };
        if name.is_empty() {
            return refuse(format!("a call of `@{callee}` that defines no value"));
        }
        if sig.params.contains(&None) || sig.ret.is_none() {
            return refuse(format!(
                "a call of `@{callee}`, whose parameters and result are not all `i1`, `i8`, `i16` or `i32`"
            ));
        }
        let args = parts(args);
        if args.len() != sig.params.len() {
            return refuse(format!(
                "a call of `@{callee}` with {} arguments, the callee takes {}",
                args.len(),
                sig.params.len()
            ));
        }
        let mut ops = Vec::with_capacity(args.len());
        for (k, (a, p)) in args.iter().zip(&sig.params).enumerate() {
            let (w, x) = self.typed(line, a)?;
            if Some(w) != *p {
                return refuse(format!(
                    "argument {k} of the call of `@{callee}` an `i{w}`, the callee takes an `i{}`",
                    p.unwrap_or_default()
                ));
            }
            ops.push(x);
        }
        let width = self.ty(line, ret)?;
        if Some(width) != sig.ret {
            return refuse(format!(
                "a call of `@{callee}` for an `i{width}`, the callee returns an `i{}`",
                sig.ret.unwrap_or_default()
            ));
        }
        b.insts.push(Inst {
            name,
            width,
            arg_width: width,
            op: Op::Call(callee.to_string(), ops),
            line,
        });
        Ok(())
    }
}

/// `call p` (`back`: `uncall p`).
fn call(p: &str, back: bool) -> Stmt {
    let n = Name {
        text: p.to_string(),
        span: Span::default(),
    };
    stmt(if back {
        StmtKind::Uncall(n)
    } else {
        StmtKind::Call(n)
    })
}

/// The statements of a call site of procedure `p` (module doc), its
/// arguments read from `reads` and its copy `copy` (the callee's, renamed)
/// into `v`.
pub fn site(p: &str, reads: &[Expr], (op, copy): (UpdateOp, Expr), v: &str) -> Vec<Stmt> {
    let arg = |k: usize| {
        update(
            UpdateOp::Xor,
            &var_name(p, &format!("in{k}")),
            reads[k].clone(),
        )
    };
    let mut out: Vec<Stmt> = (0..reads.len()).map(arg).collect();
    out.push(call(p, false));
    out.push(update(op, v, copy));
    out.push(call(p, true));
    out.extend((0..reads.len()).rev().map(arg));
    out
}

impl Walk<'_> {
    /// The statements of the call `%name = call @callee(args)` (outside
    /// loops; [`site`]): its value then held by its own ancilla.
    pub(crate) fn call_site(
        &mut self,
        name: &str,
        (callee, args): (&str, &[Operand]),
    ) -> Result<Vec<Stmt>, Error> {
        let reads = args
            .iter()
            .map(|a| self.read(a, None).map(|r| r.e))
            .collect::<Result<Vec<_>, _>>()?;
        let copy = self.copies.get(callee).cloned().ok_or_else(|| {
            Error::Internal(format!(
                "the call `%{name}` of `@{callee}`, lifted no callee"
            ))
        })?;
        let v = self.var_for(name, Role::Value);
        self.path.wrote(&v, name);
        self.env.insert(name.to_string(), Bind::Var(v.clone()));
        Ok(site(&proc_name(callee), &reads, copy, &v))
    }
}

/// A callee of a lifted function (#1026, `crate::scall_module`), lifted
/// once.
#[derive(Clone, Debug)]
pub struct Callee {
    /// Its symbol.
    pub symbol: String,
    /// Its procedure ([`proc_name`]).
    pub proc: String,
    /// Its lift alone under the copy contract, `C; out op= r; inv(C)`:
    /// the procedure is `C` with its own variables renamed ([`var_name`]).
    pub lifted: crate::embed::Lifted,
}

impl crate::embed::Lifted {
    /// The fuel the program needs: `crate::FUEL`, or one more than its
    /// deepest callee's (a call runs its callee with one unit less), or
    /// one more than its deepest nesting of loops (a store loop's marks,
    /// `crate::store_loop`).
    pub fn fuel(&self) -> u32 {
        let main = self
            .program
            .procs
            .last()
            .map_or(0, |p| crate::store_loop::depth(&p.body));
        crate::scall_module::fuel(&self.callees).max(1 + main)
    }
}
