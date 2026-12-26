//! The callees of a lifted function (#1026, `crate::scall`): each pure
//! scalar function it calls, lifted once under the copy contract and
//! added to its program as a procedure of its own.
//!
//! **Which.** The callees of the function's calls ([`called`]), each once
//! in the order of its first call, each after its own callees
//! (transitively, each once), so the list is a function of the module
//! alone. A call of the function itself, or of a function on the chain of
//! calls being lifted, is refused by name (`a recursive call of `@f``).
//! A callee must lift alone under the copy contract, touch no array, have
//! no slice capacity, and return one word. The
//! caller may touch arrays (#1031): its wrap (`crate::wrap`) keeps the
//! procedures, which touch none, before `main`.
//!
//! **The store.** The caller's own variables first (inputs, outputs,
//! ancillas), then each callee's own inputs and ancillas in the list's
//! order, each renamed `<p>__<name>` (`crate::scall::var_name`, `p` the
//! callee's procedure): input `k` `in{k}`, an ancilla its own name. The
//! callee's output is the site's value (`crate::scall`), no variable of
//! the caller. A callee's callees' variables are already named so, and
//! are not renamed again.
//!
//! **The procedures.** One per callee, in the list's order: the compute
//! half `C` of the callee's own `main` ([`split`]) with its variables
//! renamed; `main` last.

use crate::embed::{FUEL, Lifted};
use crate::error::Error;
use crate::llvm::{Function, Op};
use crate::scall::{Callee, proc_name, var_name};
use recant_ast::ast::{Expr, ExprKind, Name, Procedure, Stmt, StmtKind, UpdateOp};
use recant_ast::span::Span;
use std::collections::HashMap;

/// The lift of a callee under the copy contract, with the lifts under way.
pub(crate) type LiftCallee<'a> = &'a dyn Fn(&str, &[String]) -> Result<Lifted, Error>;

/// The callees of `f`'s calls, each once in the order of its first call,
/// with the line of that call.
pub(crate) fn called(f: &Function) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = Vec::new();
    for i in f.blocks.iter().flat_map(|b| &b.insts) {
        if let Op::Call(c, _) = &i.op
            && !out.iter().any(|(s, _)| s == c)
        {
            out.push((c.clone(), i.line));
        }
    }
    out
}

/// Each callee of `f` lifted once (module doc), `stack` the functions
/// whose lifts are under way (outermost first, `f` not in it), `lift`
/// the lift of a callee under the copy contract with its own stack.
pub(crate) fn callees(
    f: &Function,
    stack: &[String],
    lift: LiftCallee<'_>,
) -> Result<Vec<Callee>, Error> {
    callees_with(f, stack, lift, false)
}

pub(crate) fn non_self_callees(
    f: &Function,
    stack: &[String],
    lift: LiftCallee<'_>,
) -> Result<Vec<Callee>, Error> {
    callees_with(f, stack, lift, true)
}

fn callees_with(
    f: &Function,
    stack: &[String],
    lift: LiftCallee<'_>,
    skip_self: bool,
) -> Result<Vec<Callee>, Error> {
    let mut out: Vec<Callee> = Vec::new();
    let mut inner = stack.to_vec();
    inner.push(f.name.clone());
    for (sym, line) in called(f) {
        if skip_self && crate::parse::names(&sym, &f.name) {
            continue;
        }
        let refuse = |construct: String| Error::Unsupported {
            func: f.name.clone(),
            line,
            construct,
        };
        if inner
            .iter()
            .any(|s| crate::parse::names(&sym, s) || crate::parse::names(s, &sym))
        {
            return Err(refuse(format!("a recursive call of `@{sym}`")));
        }
        if out.iter().any(|c| c.symbol == sym) {
            continue;
        }
        let l = lift(&sym, &inner)?;
        let why = if l.memory.is_some() {
            Some("touches an array")
        } else if !l.slices.is_empty() {
            Some("reads a slice")
        } else if l.outputs.len() != 1 {
            Some("returns other than one word")
        } else if split(&l).is_none() {
            Some("lifts to no copy of its result")
        } else {
            None
        };
        if let Some(w) = why {
            return Err(refuse(format!("a call of `@{sym}`, which {w}")));
        }
        for c in &l.callees {
            if !out.iter().any(|o| o.symbol == c.symbol) {
                out.push(c.clone());
            }
        }
        out.push(Callee {
            proc: proc_name(&sym),
            symbol: sym,
            lifted: l,
        });
    }
    Ok(out)
}

/// The variables of callee `c` it owns but its output (inputs,
/// ancillas), each with its name in a caller's store (module doc).
fn own(c: &Callee) -> Vec<(String, String)> {
    let l = &c.lifted;
    let (n, k) = (l.inputs.len(), l.outputs.len());
    let vars = &l.program.vars[..n + k + l.roles.len()];
    let named = |(j, v): (usize, &Name)| {
        let to = if j < n {
            format!("in{j}")
        } else {
            v.text.clone()
        };
        (v.text.clone(), var_name(&c.proc, &to))
    };
    vars.iter()
        .enumerate()
        .filter(|(j, _)| !(n..n + k).contains(j))
        .map(named)
        .collect()
}

/// The compute half `C` of a one-word copy-contract lift `l`'s `main`,
/// and its copy `out op= r`: the statements before the first that writes
/// the output, and that one (`C` neither reads nor writes `out`).
pub(crate) fn split(l: &Lifted) -> Option<(&[Stmt], &Stmt)> {
    let out = &l.program.vars.get(*l.outputs.first()?)?.text;
    let main = l
        .program
        .procs
        .iter()
        .find(|p| p.name.text == recant_ast::check::MAIN)?;
    let writes = |s: &Stmt| matches!(&s.kind, StmtKind::Update { x, .. } if x.text == *out);
    let at = main.body.iter().position(writes)?;
    Some((&main.body[..at], &main.body[at]))
}

/// Each callee's copy (module doc), its variables renamed, by symbol: what
/// a call site writes into its value's ancilla (`crate::scall`).
pub(crate) fn copies(callees: &[Callee]) -> HashMap<String, (UpdateOp, Expr)> {
    let mut out = HashMap::new();
    for c in callees {
        let map: HashMap<String, String> = own(c).into_iter().collect();
        if let Some((_, s)) = split(&c.lifted)
            && let StmtKind::Update { op, e, .. } = &s.kind
        {
            out.insert(c.symbol.clone(), (*op, expr(e, &map)));
        }
    }
    out
}

/// The store variables and procedures `callees` add to a caller (module
/// doc).
pub(crate) fn procs(callees: &[Callee]) -> (Vec<String>, Vec<Procedure>) {
    let (mut vars, mut procs) = (Vec::new(), Vec::new());
    for c in callees {
        let own = own(c);
        vars.extend(own.iter().map(|(_, to)| to.clone()));
        let map: HashMap<String, String> = own.into_iter().collect();
        let body = split(&c.lifted)
            .map(|(cc, _)| stmts(cc, &map))
            .unwrap_or_default();
        procs.push(Procedure {
            name: Name {
                text: c.proc.clone(),
                span: Span::default(),
            },
            body,
            span: Span::default(),
        });
    }
    (vars, procs)
}

/// The fuel a program with `callees` needs: [`FUEL`], or one more than
/// its deepest callee's (a call runs its callee with one unit less).
pub(crate) fn fuel(callees: &[Callee]) -> u32 {
    callees
        .iter()
        .map(|c| 1 + c.lifted.fuel())
        .max()
        .unwrap_or(FUEL)
        .max(FUEL)
}

fn name(x: &Name, map: &HashMap<String, String>) -> Name {
    Name {
        text: map.get(&x.text).cloned().unwrap_or_else(|| x.text.clone()),
        span: x.span,
    }
}

fn expr(e: &Expr, map: &HashMap<String, String>) -> Expr {
    let kind = match &e.kind {
        ExprKind::Lit(v) => ExprKind::Lit(*v),
        ExprKind::Var(x) => ExprKind::Var(name(x, map)),
        ExprKind::Bin(op, a, b) => {
            ExprKind::Bin(*op, Box::new(expr(a, map)), Box::new(expr(b, map)))
        }
        ExprKind::Not(a) => ExprKind::Not(Box::new(expr(a, map))),
        ExprKind::Shift(op, a, k) => ExprKind::Shift(*op, Box::new(expr(a, map)), *k),
        ExprKind::Wide(lane, args) => {
            ExprKind::Wide(*lane, Box::new(args.each_ref().map(|a| expr(a, map))))
        }
    };
    Expr { kind, span: e.span }
}

/// `body` with every variable `map` names renamed (procedure names kept).
fn stmts(body: &[Stmt], map: &HashMap<String, String>) -> Vec<Stmt> {
    body.iter()
        .map(|s| {
            let kind = match &s.kind {
                StmtKind::Update { op, x, e } => StmtKind::Update {
                    op: *op,
                    x: name(x, map),
                    e: expr(e, map),
                },
                StmtKind::Swap(x, y) => StmtKind::Swap(name(x, map), name(y, map)),
                StmtKind::Mem { op, x, e } => StmtKind::Mem {
                    op: *op,
                    x: name(x, map),
                    e: expr(e, map),
                },
                StmtKind::Park { z, x } => StmtKind::Park {
                    z: *z,
                    x: name(x, map),
                },
                StmtKind::Wake { z, x } => StmtKind::Wake {
                    z: *z,
                    x: name(x, map),
                },
                StmtKind::Burn(x) => StmtKind::Burn(name(x, map)),
                StmtKind::InExch(x) => StmtKind::InExch(name(x, map)),
                StmtKind::InEnd(x) => StmtKind::InEnd(name(x, map)),
                StmtKind::OutCommit(x) => StmtKind::OutCommit(name(x, map)),
                StmtKind::If { c, t, f, d } => StmtKind::If {
                    c: expr(c, map),
                    t: stmts(t, map),
                    f: stmts(f, map),
                    d: expr(d, map),
                },
                StmtKind::Loop { a, b, r, c } => StmtKind::Loop {
                    a: expr(a, map),
                    b: stmts(b, map),
                    r: stmts(r, map),
                    c: expr(c, map),
                },
                k @ (StmtKind::Skip | StmtKind::Call(_) | StmtKind::Uncall(_)) => k.clone(),
            };
            Stmt { kind, span: s.span }
        })
        .collect()
}
