//! Per-call-site specialization and template well-formedness checking for
//! parameterized procedures ([`crate::params`]).
//!
//! Each distinct `(callee, resolved_args)` tuple becomes one 0-arg core
//! [`Procedure`], shared across `call` and `uncall` sites so `inv` /
//! `uncall` symmetry holds identically in core.bend, R-MIR, and PISA-T.

use crate::arrays::{
    self, ArrayAccessKind, ArrayLayout, ParamKind, check_scalar_expr, check_scalar_var, expr_occurs,
};
use crate::ast::{Expr, ExprKind, Name, Procedure, Stmt, StmtKind};
use crate::borrow::Borrows;
use crate::check::MAIN;
use crate::diag::{Code, Diagnostic};
use crate::engine::MAX_DEPTH;
use crate::loop_spec::{Loops, raw_loops};
use crate::params::{RawProc, RawStmt};
use crate::span::Span;
use crate::structs::StructLayout;
use std::collections::{HashMap, HashSet};

/// Peel a 0-arg `RawProc` directly into a core [`Procedure`], lowering any
/// bounds-checked array statements onto core `m[base + index]`.
pub(crate) fn peel_proc(p: RawProc, layout: &ArrayLayout) -> Procedure {
    Procedure {
        name: p.name,
        body: peel_body(p.body, layout),
        span: p.span,
    }
}

fn peel_body(body: Vec<RawStmt>, layout: &ArrayLayout) -> Vec<Stmt> {
    let mut out = Vec::with_capacity(body.len());
    for s in body {
        match s {
            RawStmt::PendingWith(_) => unreachable!("with already resolved"),
            RawStmt::Core(st) => out.push(st),
            RawStmt::If {
                c, t, f, d, span, ..
            } => {
                let d = d.unwrap_or_else(|| c.clone());
                out.push(Stmt {
                    kind: StmtKind::If {
                        c,
                        t: peel_body(t, layout),
                        f: peel_body(f, layout),
                        d,
                    },
                    span,
                });
            }
            RawStmt::Loop {
                a, b, r, c, span, ..
            } => out.push(Stmt {
                kind: StmtKind::Loop {
                    a,
                    b: peel_body(b, layout),
                    r: peel_body(r, layout),
                    c,
                },
                span,
            }),
            RawStmt::Call {
                uncall, proc, span, ..
            } => out.push(Stmt {
                kind: if uncall {
                    StmtKind::Uncall(proc)
                } else {
                    StmtKind::Call(proc)
                },
                span,
            }),
            RawStmt::ArrayAccess {
                kind,
                array,
                index,
                inverted,
                span,
            } => {
                if let Some(&info) = layout.arrays.get(&array.text) {
                    out.extend(arrays::lower_access(kind, info, index, inverted, span));
                }
            }
        }
    }
    out
}

/// Check a parameterized procedure's template body for `R-BND`, `R-CHK`, and
/// `R-SWAP`, catching mistakes even when the procedure is never called.
pub(crate) fn check_template_body(
    body: &[RawStmt],
    known: &HashSet<String>,
    suppressed: &HashSet<String>,
    errors: &mut Vec<Diagnostic>,
) {
    for s in body {
        match s {
            RawStmt::PendingWith(w) => {
                check_template_body(&w.block.setup, known, suppressed, errors);
                check_template_body(&w.block.body, known, suppressed, errors);
            }
            RawStmt::Core(st) => match &st.kind {
                StmtKind::Skip => {}
                StmtKind::Update { x, e, .. } => check_upd(
                    x,
                    e,
                    "expression of its own update",
                    known,
                    suppressed,
                    errors,
                ),
                StmtKind::Mem { x, e, .. } => check_upd(
                    x,
                    e,
                    "address of its own memory access",
                    known,
                    suppressed,
                    errors,
                ),
                StmtKind::Park { x, .. }
                | StmtKind::Wake { x, .. }
                | StmtKind::Burn(x)
                | StmtKind::InExch(x)
                | StmtKind::OutCommit(x) => check_scalar_var(x, known, suppressed, errors),
                StmtKind::Swap(x, y) => {
                    check_scalar_var(x, known, suppressed, errors);
                    check_scalar_var(y, known, suppressed, errors);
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
                check_scalar_expr(c, known, suppressed, errors);
                check_template_body(t, known, suppressed, errors);
                check_template_body(f, known, suppressed, errors);
                if let Some(d) = d {
                    check_scalar_expr(d, known, suppressed, errors);
                }
            }
            RawStmt::Loop { a, b, r, c, .. } => {
                check_scalar_expr(a, known, suppressed, errors);
                check_template_body(b, known, suppressed, errors);
                check_template_body(r, known, suppressed, errors);
                check_scalar_expr(c, known, suppressed, errors);
            }
            RawStmt::ArrayAccess { kind, index, .. } => {
                arrays::check_access(kind, index, known, suppressed, errors);
            }
            RawStmt::Call { .. } => {}
        }
    }
}

fn check_upd(
    x: &Name,
    e: &Expr,
    what: &str,
    known: &HashSet<String>,
    suppressed: &HashSet<String>,
    errors: &mut Vec<Diagnostic>,
) {
    check_scalar_var(x, known, suppressed, errors);
    check_scalar_expr(e, known, suppressed, errors);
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

/// Specialize all reachable parameterized procedure calls into 0-arg core
/// procedures, memoized by `(callee_idx, resolved_arg_names)`, returning the
/// core procedures, a map from each specialized name to its source
/// procedure name, and each core procedure's loop specs
/// ([`crate::loop_spec`]).
#[derive(Default)]
pub(crate) struct ExpandedProcs {
    pub(crate) procs: Vec<Procedure>,
    pub(crate) origins: HashMap<String, String>,
    pub(crate) loops: Loops,
    pub(crate) borrows: Borrows,
}

pub(crate) fn specialize_all(
    procs: &[RawProc],
    by_name: &HashMap<&str, usize>,
    layout: &ArrayLayout,
    structs: &StructLayout,
    errors: &mut Vec<Diagnostic>,
) -> Option<ExpandedProcs> {
    let mut taken: HashSet<String> = procs.iter().map(|p| p.name.text.clone()).collect();
    taken.insert(MAIN.to_string());
    let mut sp = Specializer {
        procs,
        by_name,
        layout,
        structs,
        taken,
        cache: HashMap::new(),
        specs: Vec::new(),
        loops: Loops::new(),
        borrows: Borrows::new(),
    };
    let empty = HashMap::new();
    let mut plain = Vec::new();
    let mut main = None;
    for p in procs.iter().filter(|p| p.params.is_empty()) {
        let body = sp.rewrite_body(&p.body, &empty, errors)?;
        (sp.loops).insert(p.name.text.clone(), raw_loops(&p.body, &empty));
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
    let origins: HashMap<String, String> = sp
        .cache
        .into_iter()
        .map(|((callee_idx, _), spec_name)| (spec_name, procs[callee_idx].name.text.clone()))
        .collect();
    plain.extend(sp.specs);
    if let Some(m) = main {
        plain.push(m);
    }
    Some(ExpandedProcs {
        procs: plain,
        origins,
        loops: sp.loops,
        borrows: sp.borrows,
    })
}

/// The specializer of one program (or one contract template,
/// [`crate::contracts_template`]): `taken` holds every name a specialized
/// procedure must avoid.
pub(crate) struct Specializer<'a> {
    pub(crate) procs: &'a [RawProc],
    pub(crate) by_name: &'a HashMap<&'a str, usize>,
    pub(crate) layout: &'a ArrayLayout,
    pub(crate) structs: &'a StructLayout,
    pub(crate) taken: HashSet<String>,
    pub(crate) cache: HashMap<(usize, Vec<String>), String>,
    pub(crate) specs: Vec<Procedure>,
    /// Each specialized procedure's loop specs, renamed as its body is.
    pub(crate) loops: Loops,
    pub(crate) borrows: Borrows,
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
        let mut env: HashMap<String, String> = HashMap::new();
        let mut borrowed = Vec::new();
        for (p, a) in callee.params.iter().zip(&key.1) {
            env.insert(p.name.text.clone(), a.clone());
            if p.borrow.shared() {
                match p.kind {
                    ParamKind::Scalar(_) => borrowed.push(a.clone()),
                    ParamKind::Struct { .. } => {
                        if let Some(inst) = self.structs.instances.get(a) {
                            borrowed.extend(inst.ordered_slots.iter().cloned());
                        }
                    }
                    ParamKind::Array { .. } => {}
                }
            }
            if let ParamKind::Struct { .. } = &p.kind
                && let Some(inst) = self.structs.instances.get(a)
            {
                for (rel, slot) in &inst.scalars {
                    env.insert(format!("{}.{rel}", p.name.text), slot.clone());
                }
                for (rel, (arr_key, _, _)) in &inst.arrays {
                    env.insert(format!("{}.{rel}", p.name.text), arr_key.clone());
                }
                for (rel, sub_key) in &inst.sub_structs {
                    env.insert(format!("{}.{rel}", p.name.text), sub_key.clone());
                }
            } else if let ParamKind::Struct { type_name, .. } = &p.kind {
                crate::local_records::specialize_fields(
                    &mut env,
                    &mut borrowed,
                    self.structs,
                    p,
                    a,
                    type_name,
                );
            }
        }
        if !borrowed.is_empty() {
            borrowed.sort_unstable();
            borrowed.dedup();
            self.borrows.insert(spec_name.clone(), borrowed);
        }
        let body = self.rewrite_body(&callee.body, &env, errors)?;
        (self.loops).insert(spec_name.clone(), raw_loops(&callee.body, &env));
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

    pub(crate) fn rewrite_body(
        &mut self,
        body: &[RawStmt],
        env: &HashMap<String, String>,
        errors: &mut Vec<Diagnostic>,
    ) -> Option<Vec<Stmt>> {
        let mut out = Vec::with_capacity(body.len());
        for s in body {
            out.extend(self.rewrite_stmt(s, env, errors)?);
        }
        Some(out)
    }

    fn rewrite_stmt(
        &mut self,
        s: &RawStmt,
        env: &HashMap<String, String>,
        errors: &mut Vec<Diagnostic>,
    ) -> Option<Vec<Stmt>> {
        Some(match s {
            RawStmt::PendingWith(_) => unreachable!("with already resolved"),
            RawStmt::Core(st) => vec![subst_core(st, env)],
            RawStmt::If {
                c, t, f, d, span, ..
            } => {
                let c_rw = subst_expr(c, env);
                let d_rw = match d {
                    Some(d) => subst_expr(d, env),
                    None => c_rw.clone(),
                };
                vec![Stmt {
                    kind: StmtKind::If {
                        c: c_rw,
                        t: self.rewrite_body(t, env, errors)?,
                        f: self.rewrite_body(f, env, errors)?,
                        d: d_rw,
                    },
                    span: *span,
                }]
            }
            RawStmt::Loop {
                a, b, r, c, span, ..
            } => vec![Stmt {
                kind: StmtKind::Loop {
                    a: subst_expr(a, env),
                    b: self.rewrite_body(b, env, errors)?,
                    r: self.rewrite_body(r, env, errors)?,
                    c: subst_expr(c, env),
                },
                span: *span,
            }],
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
                                .cloned()
                                .unwrap_or_else(|| a.name.text.clone())
                        })
                        .collect();
                    let spec = self.specialize(callee_idx, mapped, *span, errors)?;
                    Name {
                        text: spec,
                        span: proc.span,
                    }
                };
                vec![Stmt {
                    kind: if *uncall {
                        StmtKind::Uncall(target)
                    } else {
                        StmtKind::Call(target)
                    },
                    span: *span,
                }]
            }
            RawStmt::ArrayAccess {
                kind,
                array,
                index,
                inverted,
                span,
            } => {
                let concrete = env
                    .get(array.text.as_str())
                    .map_or(array.text.as_str(), String::as_str);
                let &info = self.layout.arrays.get(concrete)?;
                let subst_kind = match kind {
                    ArrayAccessKind::Mem { op, x, lane } => ArrayAccessKind::Mem {
                        op: *op,
                        x: subst_name(x, env),
                        lane: *lane,
                    },
                    ArrayAccessKind::Update { op, slot, rhs } => ArrayAccessKind::Update {
                        op: *op,
                        slot: slot.clone(),
                        rhs: subst_expr(rhs, env),
                    },
                };
                arrays::lower_access(subst_kind, info, subst_expr(index, env), *inverted, *span)
            }
        })
    }
}

fn subst_name(x: &Name, env: &HashMap<String, String>) -> Name {
    match env.get(x.text.as_str()) {
        Some(target) => Name {
            text: target.clone(),
            span: x.span,
        },
        None => x.clone(),
    }
}

fn subst_core(st: &Stmt, env: &HashMap<String, String>) -> Stmt {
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
        StmtKind::InExch(x) => StmtKind::InExch(subst_name(x, env)),
        StmtKind::OutCommit(x) => StmtKind::OutCommit(subst_name(x, env)),
        StmtKind::If { .. } | StmtKind::Loop { .. } | StmtKind::Call(_) | StmtKind::Uncall(_) => {
            st.kind.clone()
        }
    };
    Stmt {
        kind,
        span: st.span,
    }
}

fn subst_expr(e: &Expr, env: &HashMap<String, String>) -> Expr {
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
