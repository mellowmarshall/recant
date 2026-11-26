//! Per-call-site specialization and template well-formedness checking for
//! parameterized procedures ([`crate::params`]).
//!
//! Each distinct `(callee, resolved_args)` tuple becomes one 0-arg core
//! [`Procedure`], shared across `call` and `uncall` sites so `inv` /
//! `uncall` symmetry holds identically in core.bend, R-MIR, and PISA-T.

use crate::ast::{Expr, ExprKind, Name, Procedure, Stmt, StmtKind};
use crate::check::MAIN;
use crate::diag::{Code, Diagnostic};
use crate::engine::MAX_DEPTH;
use crate::params::{RawProc, RawStmt};
use crate::span::Span;
use std::collections::{HashMap, HashSet};

/// Peel a 0-arg `RawProc` directly into a core [`Procedure`].
pub(crate) fn peel_proc(p: RawProc) -> Procedure {
    Procedure {
        name: p.name,
        body: peel_body(p.body),
        span: p.span,
    }
}

fn peel_body(body: Vec<RawStmt>) -> Vec<Stmt> {
    body.into_iter()
        .map(|s| match s {
            RawStmt::Core(st) => st,
            RawStmt::If { c, t, f, d, span } => Stmt {
                kind: StmtKind::If {
                    c,
                    t: peel_body(t),
                    f: peel_body(f),
                    d,
                },
                span,
            },
            RawStmt::Loop { a, b, r, c, span } => Stmt {
                kind: StmtKind::Loop {
                    a,
                    b: peel_body(b),
                    r: peel_body(r),
                    c,
                },
                span,
            },
            RawStmt::Call {
                uncall, proc, span, ..
            } => Stmt {
                kind: if uncall {
                    StmtKind::Uncall(proc)
                } else {
                    StmtKind::Call(proc)
                },
                span,
            },
        })
        .collect()
}

/// Check a parameterized procedure's template body for `R-BND`, `R-CHK`, and
/// `R-SWAP`, catching mistakes even when the procedure is never called.
pub(crate) fn check_template_body(
    body: &[RawStmt],
    known: &HashSet<&str>,
    errors: &mut Vec<Diagnostic>,
) {
    for s in body {
        match s {
            RawStmt::Core(st) => match &st.kind {
                StmtKind::Skip => {}
                StmtKind::Update { x, e, .. } => {
                    check_upd(x, e, "expression of its own update", known, errors)
                }
                StmtKind::Mem { x, e, .. } => {
                    check_upd(x, e, "address of its own memory access", known, errors)
                }
                StmtKind::Park { x, .. } | StmtKind::Wake { x, .. } | StmtKind::Burn(x) => {
                    check_var(x, known, errors)
                }
                StmtKind::Swap(x, y) => {
                    check_var(x, known, errors);
                    check_var(y, known, errors);
                    if x.text == y.text {
                        errors.push(Diagnostic::new(
                            Code::SelfSwap,
                            y.span,
                            format!(
                                "`{}` is swapped with itself; `x ^= x` fails R-CHK (R-SWAP)",
                                x.text
                            ),
                        ));
                    }
                }
                StmtKind::If { .. }
                | StmtKind::Loop { .. }
                | StmtKind::Call(_)
                | StmtKind::Uncall(_) => {}
            },
            RawStmt::If { c, t, f, d, .. } => {
                check_expr(c, known, errors);
                check_template_body(t, known, errors);
                check_template_body(f, known, errors);
                check_expr(d, known, errors);
            }
            RawStmt::Loop { a, b, r, c, .. } => {
                check_expr(a, known, errors);
                check_template_body(b, known, errors);
                check_template_body(r, known, errors);
                check_expr(c, known, errors);
            }
            RawStmt::Call { .. } => {}
        }
    }
}

fn check_var(x: &Name, known: &HashSet<&str>, errors: &mut Vec<Diagnostic>) {
    if !known.contains(x.text.as_str()) {
        errors.push(Diagnostic::new(
            Code::Undeclared,
            x.span,
            format!("variable `{}` is not declared (R-BND)", x.text),
        ));
    }
}

fn check_upd(x: &Name, e: &Expr, what: &str, known: &HashSet<&str>, errors: &mut Vec<Diagnostic>) {
    check_var(x, known, errors);
    check_expr(e, known, errors);
    if let Some(at) = expr_occurs(&x.text, e) {
        errors.push(Diagnostic::new(
            Code::SelfUpdate,
            at,
            format!(
                "`{}` occurs in the {what}, so it could not be undone (R-CHK)",
                x.text
            ),
        ));
    }
}

fn check_expr(e: &Expr, known: &HashSet<&str>, errors: &mut Vec<Diagnostic>) {
    match &e.kind {
        ExprKind::Lit(_) => {}
        ExprKind::Var(x) => check_var(x, known, errors),
        ExprKind::Bin(_, a, b) => {
            check_expr(a, known, errors);
            check_expr(b, known, errors);
        }
        ExprKind::Not(a) | ExprKind::Shift(_, a, _) => check_expr(a, known, errors),
    }
}

fn expr_occurs(x: &str, e: &Expr) -> Option<Span> {
    match &e.kind {
        ExprKind::Lit(_) => None,
        ExprKind::Var(y) => (y.text == x).then_some(y.span),
        ExprKind::Bin(_, a, b) => expr_occurs(x, a).or_else(|| expr_occurs(x, b)),
        ExprKind::Not(a) | ExprKind::Shift(_, a, _) => expr_occurs(x, a),
    }
}

/// Specialize all reachable parameterized procedure calls into 0-arg core
/// procedures, memoized by `(callee_idx, resolved_arg_names)`.
pub(crate) fn specialize_all(
    procs: &[RawProc],
    by_name: &HashMap<&str, usize>,
    errors: &mut Vec<Diagnostic>,
) -> Option<Vec<Procedure>> {
    let mut taken: HashSet<String> = procs.iter().map(|p| p.name.text.clone()).collect();
    taken.insert(MAIN.to_string());
    let mut sp = Specializer {
        procs,
        by_name,
        taken,
        cache: HashMap::new(),
        specs: Vec::new(),
    };
    let empty = HashMap::new();
    let mut plain = Vec::new();
    let mut main = None;
    for p in procs.iter().filter(|p| p.params.is_empty()) {
        let body = sp.rewrite_body(&p.body, &empty, errors)?;
        let proc = Procedure {
            name: p.name.clone(),
            body,
            span: p.span,
        };
        if p.name.text == MAIN {
            main = Some(proc);
        } else {
            plain.push(proc);
        }
    }
    plain.extend(sp.specs);
    if let Some(m) = main {
        plain.push(m);
    }
    Some(plain)
}

struct Specializer<'a> {
    procs: &'a [RawProc],
    by_name: &'a HashMap<&'a str, usize>,
    taken: HashSet<String>,
    cache: HashMap<(usize, Vec<String>), String>,
    specs: Vec<Procedure>,
}

impl Specializer<'_> {
    fn fresh_name(&mut self, base: &str, args: &[String]) -> String {
        let stem = format!("{base}__{}", args.join("_"));
        let mut name = stem.clone();
        let mut k = 0usize;
        while self.taken.contains(&name) {
            k += 1;
            name = format!("{stem}_{k}");
        }
        self.taken.insert(name.clone());
        name
    }

    fn specialize(
        &mut self,
        callee_idx: usize,
        args: Vec<String>,
        call_span: Span,
        errors: &mut Vec<Diagnostic>,
    ) -> Option<String> {
        let key = (callee_idx, args);
        if let Some(name) = self.cache.get(&key) {
            return Some(name.clone());
        }
        if self.cache.len() >= MAX_DEPTH {
            errors.push(Diagnostic::new(
                Code::TooDeep,
                call_span,
                format!("program requires more than {MAX_DEPTH} procedure specializations"),
            ));
            return None;
        }
        let callee = &self.procs[callee_idx];
        let spec_name = self.fresh_name(&callee.name.text, &key.1);
        self.cache.insert(key.clone(), spec_name.clone());
        let env: HashMap<&str, &str> = callee
            .params
            .iter()
            .zip(&key.1)
            .map(|(p, a)| (p.text.as_str(), a.as_str()))
            .collect();
        let body = self.rewrite_body(&callee.body, &env, errors)?;
        self.specs.push(Procedure {
            name: Name {
                text: spec_name.clone(),
                span: callee.name.span,
            },
            body,
            span: callee.span,
        });
        Some(spec_name)
    }

    fn rewrite_body(
        &mut self,
        body: &[RawStmt],
        env: &HashMap<&str, &str>,
        errors: &mut Vec<Diagnostic>,
    ) -> Option<Vec<Stmt>> {
        let mut out = Vec::with_capacity(body.len());
        for s in body {
            out.push(self.rewrite_stmt(s, env, errors)?);
        }
        Some(out)
    }

    fn rewrite_stmt(
        &mut self,
        s: &RawStmt,
        env: &HashMap<&str, &str>,
        errors: &mut Vec<Diagnostic>,
    ) -> Option<Stmt> {
        Some(match s {
            RawStmt::Core(st) => subst_core(st, env),
            RawStmt::If { c, t, f, d, span } => Stmt {
                kind: StmtKind::If {
                    c: subst_expr(c, env),
                    t: self.rewrite_body(t, env, errors)?,
                    f: self.rewrite_body(f, env, errors)?,
                    d: subst_expr(d, env),
                },
                span: *span,
            },
            RawStmt::Loop { a, b, r, c, span } => Stmt {
                kind: StmtKind::Loop {
                    a: subst_expr(a, env),
                    b: self.rewrite_body(b, env, errors)?,
                    r: self.rewrite_body(r, env, errors)?,
                    c: subst_expr(c, env),
                },
                span: *span,
            },
            RawStmt::Call {
                uncall,
                proc,
                args,
                span,
            } => {
                let target = if args.is_empty() {
                    proc.clone()
                } else {
                    let callee_idx = *self.by_name.get(proc.text.as_str())?;
                    let mapped: Vec<String> = args
                        .iter()
                        .map(|a| {
                            env.get(a.name.text.as_str())
                                .map_or_else(|| a.name.text.clone(), |&t| t.to_string())
                        })
                        .collect();
                    let spec = self.specialize(callee_idx, mapped, *span, errors)?;
                    Name {
                        text: spec,
                        span: proc.span,
                    }
                };
                Stmt {
                    kind: if *uncall {
                        StmtKind::Uncall(target)
                    } else {
                        StmtKind::Call(target)
                    },
                    span: *span,
                }
            }
        })
    }
}

fn subst_name(x: &Name, env: &HashMap<&str, &str>) -> Name {
    match env.get(x.text.as_str()) {
        Some(&target) => Name {
            text: target.to_string(),
            span: x.span,
        },
        None => x.clone(),
    }
}

fn subst_core(st: &Stmt, env: &HashMap<&str, &str>) -> Stmt {
    let kind = match &st.kind {
        StmtKind::Skip => StmtKind::Skip,
        StmtKind::Update { op, x, e } => StmtKind::Update {
            op: *op,
            x: subst_name(x, env),
            e: subst_expr(e, env),
        },
        StmtKind::Swap(x, y) => StmtKind::Swap(subst_name(x, env), subst_name(y, env)),
        StmtKind::Mem { op, x, e } => StmtKind::Mem {
            op: *op,
            x: subst_name(x, env),
            e: subst_expr(e, env),
        },
        StmtKind::Park { z, x } => StmtKind::Park {
            z: *z,
            x: subst_name(x, env),
        },
        StmtKind::Wake { z, x } => StmtKind::Wake {
            z: *z,
            x: subst_name(x, env),
        },
        StmtKind::Burn(x) => StmtKind::Burn(subst_name(x, env)),
        StmtKind::If { .. } | StmtKind::Loop { .. } | StmtKind::Call(_) | StmtKind::Uncall(_) => {
            st.kind.clone()
        }
    };
    Stmt {
        kind,
        span: st.span,
    }
}

fn subst_expr(e: &Expr, env: &HashMap<&str, &str>) -> Expr {
    let kind = match &e.kind {
        ExprKind::Lit(v) => ExprKind::Lit(*v),
        ExprKind::Var(x) => ExprKind::Var(subst_name(x, env)),
        ExprKind::Bin(op, a, b) => ExprKind::Bin(
            *op,
            Box::new(subst_expr(a, env)),
            Box::new(subst_expr(b, env)),
        ),
        ExprKind::Not(a) => ExprKind::Not(Box::new(subst_expr(a, env))),
        ExprKind::Shift(op, a, k) => ExprKind::Shift(*op, Box::new(subst_expr(a, env)), *k),
    };
    Expr { kind, span: e.span }
}
