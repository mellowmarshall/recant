//! Parameterized reversible procedures as a derived core form
//! (spec/lang/README.md, Derived forms): `procedure p(p1, ..., pk) b` with
//! `call p(a1, ..., ak)` and `uncall p(a1, ..., ak)`.
//!
//! Static rules checked before [`crate::specialize::specialize_all`]:
//! - `main` takes no parameters, and every `call`/`uncall` matches its
//!   callee's parameter count (`R-WF-011` `wrong-arity`);
//! - L2 strict disjoint aliasing: no variable is passed twice to one call,
//!   and no argument aliases a declared global referenced directly or
//!   transitively by the callee (`R-WF-012` `aliased-argument`);
//! - parameterized procedures cannot be recursive, directly or indirectly
//!   (`R-WF-013` `param-recursion`);
//! - a `for` loop index cannot be passed to a parameter written by the
//!   callee (`R-WF-009` `index-write`);
//! - every parameterized procedure's body is checked for `R-WF-003`,
//!   `R-WF-004`, and `R-WF-005` even when never called.

use crate::arrays::{self, ArrayAccessKind, ArrayLayout, Param, ParamKind};
use crate::ast::{Expr, Name, Procedure, Stmt};
use crate::callgraph::CallGraph;
use crate::check::MAIN;
use crate::diag::{Code, Diagnostic};
use crate::span::Span;
use crate::specialize::{check_template_body, peel_proc, specialize_all};
use std::collections::{HashMap, HashSet};

/// How a call argument resolved in its enclosing scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VarKind {
    /// A declared global scalar variable of the program.
    Global,
    /// A declared top-level array of the given length.
    GlobalArray(u32),
    /// A scalar parameter of the enclosing procedure.
    Param,
    /// An array parameter of the enclosing procedure, with its length.
    ArrayParam(u32),
    /// An in-scope `local` or `for` slot (`index` is true for a `for` index).
    Local { index: bool },
    /// Not in scope (undeclared).
    Free,
}

/// One argument of a `call` or `uncall` statement.
#[derive(Clone, Debug)]
pub(crate) struct Arg {
    /// Resolved store/parameter name, with the argument token's span.
    pub(crate) name: Name,
    /// Source identifier text (before slot renaming).
    pub(crate) source: String,
    /// Scope kind of the resolved name.
    pub(crate) kind: VarKind,
}

/// Surface statement after `local`/`for`/`~` expansion, before
/// parameterized-procedure specialization.
#[derive(Clone, Debug)]
pub(crate) enum RawStmt {
    /// A core statement with no nested bodies or call arguments.
    Core(Stmt),
    /// `if c then t else f fi d`
    If {
        c: Expr,
        t: Vec<RawStmt>,
        f: Vec<RawStmt>,
        d: Expr,
        span: Span,
    },
    /// `from a do b loop r until c`
    Loop {
        a: Expr,
        b: Vec<RawStmt>,
        r: Vec<RawStmt>,
        c: Expr,
        span: Span,
    },
    /// `call p(...)` or `uncall p(...)` (empty `args` for 0-arg calls).
    Call {
        uncall: bool,
        proc: Name,
        args: Vec<Arg>,
        span: Span,
    },
    /// Bounds-checked array operation lowered onto core `m[base + index]`.
    ArrayAccess {
        kind: ArrayAccessKind,
        array: Name,
        index: Expr,
        span: Span,
    },
}

/// A parsed procedure before parameterized-procedure specialization.
#[derive(Clone, Debug)]
pub(crate) struct RawProc {
    pub(crate) name: Name,
    pub(crate) params: Vec<Param>,
    pub(crate) params_span: Option<Span>,
    pub(crate) body: Vec<RawStmt>,
    pub(crate) span: Span,
}

/// Expand parameterized procedures and named arrays into core 0-arg procedures.
///
/// When the program uses no procedure parameters, no call arguments, and no
/// arrays, statements peel straight to core [`Procedure`]s so every existing
/// check-phase diagnostic stays unchanged.
pub(crate) fn expand(
    vars: &[Name],
    slots: &[Name],
    layout: &ArrayLayout,
    procs: Vec<RawProc>,
    errors: &mut Vec<Diagnostic>,
) -> Option<Vec<Procedure>> {
    let uses_params = procs
        .iter()
        .any(|p| !p.params.is_empty() || body_has_args(&p.body));
    let uses_arrays = !layout.arrays.is_empty() || procs.iter().any(|p| body_has_arrays(&p.body));
    if !uses_params {
        if uses_arrays {
            let known_scalars: HashSet<&str> =
                vars.iter().chain(slots).map(|v| v.text.as_str()).collect();
            let known_arrays: HashSet<&str> = layout.arrays.keys().map(String::as_str).collect();
            for p in &procs {
                arrays::check_body_accesses(&p.body, &known_scalars, &known_arrays, errors);
            }
        }
        return errors
            .is_empty()
            .then(|| procs.into_iter().map(|p| peel_proc(p, layout)).collect());
    }
    let table = ProcTable::new(vars, slots, layout, uses_arrays, &procs, errors);
    table.check_all(errors);
    if !errors.is_empty() {
        return None;
    }
    specialize_all(&procs, &table.by_name, layout, errors)
}

fn body_has_args(body: &[RawStmt]) -> bool {
    body.iter().any(|s| match s {
        RawStmt::Core(_) | RawStmt::ArrayAccess { .. } => false,
        RawStmt::Call { args, .. } => !args.is_empty(),
        RawStmt::If { t, f, .. } => body_has_args(t) || body_has_args(f),
        RawStmt::Loop { b, r, .. } => body_has_args(b) || body_has_args(r),
    })
}

fn body_has_arrays(body: &[RawStmt]) -> bool {
    body.iter().any(|s| match s {
        RawStmt::ArrayAccess { .. } => true,
        RawStmt::Core(_) | RawStmt::Call { .. } => false,
        RawStmt::If { t, f, .. } => body_has_arrays(t) || body_has_arrays(f),
        RawStmt::Loop { b, r, .. } => body_has_arrays(b) || body_has_arrays(r),
    })
}

/// Static analysis table over all procedures of a program.
struct ProcTable<'a> {
    procs: &'a [RawProc],
    declared: HashSet<&'a str>,
    slots: HashSet<&'a str>,
    layout: &'a ArrayLayout,
    uses_arrays: bool,
    /// First declaration index of each procedure name.
    by_name: HashMap<&'a str, usize>,
    /// Call-graph reachability and parameter-write facts.
    graph: CallGraph<'a>,
}

impl<'a> ProcTable<'a> {
    fn new(
        vars: &'a [Name],
        slots: &'a [Name],
        layout: &'a ArrayLayout,
        uses_arrays: bool,
        procs: &'a [RawProc],
        errors: &mut Vec<Diagnostic>,
    ) -> Self {
        let declared: HashSet<&str> = vars.iter().map(|v| v.text.as_str()).collect();
        let slot_set: HashSet<&str> = slots.iter().map(|s| s.text.as_str()).collect();
        let declared_arrays: HashSet<&str> = layout.arrays.keys().map(String::as_str).collect();
        let mut by_name = HashMap::new();
        for (i, p) in procs.iter().enumerate() {
            if *by_name.entry(p.name.text.as_str()).or_insert(i) != i {
                errors.push(Diagnostic::new(
                    Code::Duplicate,
                    p.name.span,
                    format!("procedure `{}` is declared twice", p.name.text),
                ));
            }
            if p.name.text == MAIN && !p.params.is_empty() {
                errors.push(Diagnostic::new(
                    Code::WrongArity,
                    p.params_span.unwrap_or(p.name.span),
                    format!("procedure `{MAIN}` takes no parameters"),
                ));
            }
        }
        let graph = CallGraph::analyze(&declared, &declared_arrays, &by_name, procs);
        ProcTable {
            procs,
            declared,
            slots: slot_set,
            layout,
            uses_arrays,
            by_name,
            graph,
        }
    }

    fn check_all(&self, errors: &mut Vec<Diagnostic>) {
        let base_scalars: HashSet<&str> =
            self.declared.iter().chain(&self.slots).copied().collect();
        let base_arrays: HashSet<&str> = self.layout.arrays.keys().map(String::as_str).collect();
        for (i, p) in self.procs.iter().enumerate() {
            self.check_calls(i, &p.body, errors);
            if !p.params.is_empty() {
                let mut known = base_scalars.clone();
                let mut known_arrays = base_arrays.clone();
                for param in &p.params {
                    match param.kind {
                        ParamKind::Scalar => {
                            known.insert(param.name.text.as_str());
                        }
                        ParamKind::Array { .. } => {
                            known_arrays.insert(param.name.text.as_str());
                        }
                    }
                }
                check_template_body(&p.body, &known, &known_arrays, errors);
            } else if self.uses_arrays {
                arrays::check_body_accesses(&p.body, &base_scalars, &base_arrays, errors);
            }
        }
    }

    fn check_calls(&self, caller: usize, body: &[RawStmt], errors: &mut Vec<Diagnostic>) {
        for s in body {
            match s {
                RawStmt::Core(_) | RawStmt::ArrayAccess { .. } => {}
                RawStmt::If { t, f, .. } => {
                    self.check_calls(caller, t, errors);
                    self.check_calls(caller, f, errors);
                }
                RawStmt::Loop { b, r, .. } => {
                    self.check_calls(caller, b, errors);
                    self.check_calls(caller, r, errors);
                }
                RawStmt::Call {
                    proc, args, span, ..
                } => self.check_call(caller, proc, args, *span, errors),
            }
        }
    }

    fn check_call(
        &self,
        caller: usize,
        proc: &Name,
        args: &[Arg],
        span: Span,
        errors: &mut Vec<Diagnostic>,
    ) {
        for arg in args {
            if arg.kind == VarKind::Free && !self.slots.contains(arg.name.text.as_str()) {
                errors.push(Diagnostic::new(
                    Code::Undeclared,
                    arg.name.span,
                    format!("variable `{}` is not declared (R-BND)", arg.name.text),
                ));
            }
        }
        if proc.text == MAIN {
            errors.push(Diagnostic::new(
                Code::UnknownProcedure,
                proc.span,
                format!("`{MAIN}` is the program, not a procedure of the table (R-WF)"),
            ));
            return;
        }
        let Some(&callee_idx) = self.by_name.get(proc.text.as_str()) else {
            errors.push(Diagnostic::new(
                Code::UnknownProcedure,
                proc.span,
                format!("no procedure `{}` (R-WF)", proc.text),
            ));
            return;
        };
        let callee = &self.procs[callee_idx];
        if !self.procs[caller].params.is_empty() && self.graph.can_reach(callee_idx, caller) {
            let msg = if callee_idx == caller {
                format!(
                    "parameterized procedure `{}` cannot call itself recursively",
                    self.procs[caller].name.text
                )
            } else {
                format!(
                    "parameterized procedure `{}` cannot recurse through `{}`",
                    self.procs[caller].name.text, callee.name.text
                )
            };
            errors.push(Diagnostic::new(Code::ParamRecursion, proc.span, msg));
        }
        let (want, got) = (callee.params.len(), args.len());
        if got != want {
            let noun = if want == 1 { "argument" } else { "arguments" };
            let msg = match (want, got) {
                (0, g) => format!(
                    "procedure `{}` takes no arguments, found {g}",
                    callee.name.text
                ),
                (w, 0) => format!(
                    "procedure `{}` takes {w} {noun}, found none",
                    callee.name.text
                ),
                (w, g) => format!(
                    "procedure `{}` takes {w} {noun}, found {g}",
                    callee.name.text
                ),
            };
            errors.push(Diagnostic::new(Code::WrongArity, span, msg));
            return;
        }
        if want == 0 {
            return;
        }
        self.check_args(callee_idx, args, errors);
    }

    fn check_args(&self, callee_idx: usize, args: &[Arg], errors: &mut Vec<Diagnostic>) {
        let callee = &self.procs[callee_idx];
        let mut seen = HashSet::new();
        for (k, arg) in args.iter().enumerate() {
            if !arrays::check_arg_kind(&callee.params[k], arg, &callee.name.text, errors) {
                continue;
            }
            if matches!(arg.kind, VarKind::Local { index: true })
                && self.graph.writes_param[callee_idx][k]
            {
                errors.push(Diagnostic::new(
                    Code::IndexWrite,
                    arg.name.span,
                    format!(
                        "this call passes `{}`, the index of its `for` loop, to a parameter that `{}` writes",
                        arg.source, callee.name.text
                    ),
                ));
            }
            if !seen.insert(arg.name.text.as_str()) {
                errors.push(Diagnostic::new(
                    Code::AliasedArgument,
                    arg.name.span,
                    format!(
                        "argument `{}` is passed more than once to `{}` (L2 aliasing)",
                        arg.source, callee.name.text
                    ),
                ));
            } else if matches!(arg.kind, VarKind::Global | VarKind::GlobalArray(_))
                && self.graph.reachable_globals[callee_idx].contains(arg.name.text.as_str())
            {
                let what = match arg.kind {
                    VarKind::GlobalArray(_) => "declared array",
                    _ => "global variable",
                };
                errors.push(Diagnostic::new(
                    Code::AliasedArgument,
                    arg.name.span,
                    format!(
                        "argument `{}` aliases {what} `{}` referenced in `{}` (L2 aliasing)",
                        arg.source, arg.name.text, callee.name.text
                    ),
                ));
            }
        }
    }
}
