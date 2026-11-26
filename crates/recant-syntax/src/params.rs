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

use crate::ast::{Expr, ExprKind, Name, Procedure, Stmt, StmtKind};
use crate::check::MAIN;
use crate::diag::{Code, Diagnostic};
use crate::span::Span;
use crate::specialize::{check_template_body, peel_proc, specialize_all};
use std::collections::{HashMap, HashSet};

/// How a call argument resolved in its enclosing scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VarKind {
    /// A declared global variable of the program.
    Global,
    /// A parameter of the enclosing procedure.
    Param,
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
}

/// A parsed procedure before parameterized-procedure specialization.
#[derive(Clone, Debug)]
pub(crate) struct RawProc {
    pub(crate) name: Name,
    pub(crate) params: Vec<Name>,
    pub(crate) params_span: Option<Span>,
    pub(crate) body: Vec<RawStmt>,
    pub(crate) span: Span,
}

/// Expand parameterized procedures into core 0-arg procedures.
///
/// When the program uses no procedure parameters and no call arguments,
/// statements peel straight to core [`Procedure`]s so every existing
/// check-phase diagnostic stays unchanged.
pub(crate) fn expand(
    vars: &[Name],
    slots: &[Name],
    procs: Vec<RawProc>,
    errors: &mut Vec<Diagnostic>,
) -> Option<Vec<Procedure>> {
    let uses_params = procs
        .iter()
        .any(|p| !p.params.is_empty() || body_has_args(&p.body));
    if !uses_params {
        return errors
            .is_empty()
            .then(|| procs.into_iter().map(peel_proc).collect());
    }
    let table = ProcTable::new(vars, slots, &procs, errors);
    table.check_all(errors);
    if !errors.is_empty() {
        return None;
    }
    specialize_all(&procs, &table.by_name, errors)
}

fn body_has_args(body: &[RawStmt]) -> bool {
    body.iter().any(|s| match s {
        RawStmt::Core(_) => false,
        RawStmt::Call { args, .. } => !args.is_empty(),
        RawStmt::If { t, f, .. } => body_has_args(t) || body_has_args(f),
        RawStmt::Loop { b, r, .. } => body_has_args(b) || body_has_args(r),
    })
}

/// Static analysis table over all procedures of a program.
struct ProcTable<'a> {
    procs: &'a [RawProc],
    declared: HashSet<&'a str>,
    slots: HashSet<&'a str>,
    /// First declaration index of each procedure name.
    by_name: HashMap<&'a str, usize>,
    /// Directed call edges `u -> v` (for known callees).
    edges: Vec<Vec<usize>>,
    /// Declared globals referenced directly or transitively by each proc.
    reachable_globals: Vec<HashSet<&'a str>>,
    /// For each proc `i` and parameter `k`, whether `i` writes param `k`.
    writes_param: Vec<Vec<bool>>,
}

impl<'a> ProcTable<'a> {
    fn new(
        vars: &'a [Name],
        slots: &'a [Name],
        procs: &'a [RawProc],
        errors: &mut Vec<Diagnostic>,
    ) -> Self {
        let declared: HashSet<&str> = vars.iter().map(|v| v.text.as_str()).collect();
        let slot_set: HashSet<&str> = slots.iter().map(|s| s.text.as_str()).collect();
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
        let n = procs.len();
        let mut edges = vec![Vec::new(); n];
        let mut globals = vec![HashSet::new(); n];
        let mut writes: Vec<Vec<bool>> =
            procs.iter().map(|p| vec![false; p.params.len()]).collect();
        let mut param_edges: Vec<Vec<(usize, usize, usize)>> = vec![Vec::new(); n];
        for (i, p) in procs.iter().enumerate() {
            let param_idx: HashMap<&str, usize> = p
                .params
                .iter()
                .enumerate()
                .map(|(k, x)| (x.text.as_str(), k))
                .collect();
            let mut acc = Direct {
                declared: &declared,
                param_idx: &param_idx,
                by_name: &by_name,
                procs,
                edges: &mut edges[i],
                globals: &mut globals[i],
                writes: &mut writes[i],
                param_edges: &mut param_edges[i],
            };
            acc.body(&p.body);
        }
        propagate_globals(&edges, &mut globals);
        propagate_writes(&param_edges, &mut writes);
        ProcTable {
            procs,
            declared,
            slots: slot_set,
            by_name,
            edges,
            reachable_globals: globals,
            writes_param: writes,
        }
    }

    fn can_reach(&self, start: usize, target: usize) -> bool {
        let mut stack = vec![start];
        let mut seen = vec![false; self.procs.len()];
        while let Some(u) = stack.pop() {
            if u == target {
                return true;
            }
            if seen[u] {
                continue;
            }
            seen[u] = true;
            stack.extend(&self.edges[u]);
        }
        false
    }

    fn check_all(&self, errors: &mut Vec<Diagnostic>) {
        for (i, p) in self.procs.iter().enumerate() {
            self.check_calls(i, &p.body, errors);
            if !p.params.is_empty() {
                let mut known: HashSet<&str> =
                    self.declared.iter().chain(&self.slots).copied().collect();
                known.extend(p.params.iter().map(|x| x.text.as_str()));
                check_template_body(&p.body, &known, errors);
            }
        }
    }

    fn check_calls(&self, caller: usize, body: &[RawStmt], errors: &mut Vec<Diagnostic>) {
        for s in body {
            match s {
                RawStmt::Core(_) => {}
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
        if !self.procs[caller].params.is_empty() && self.can_reach(callee_idx, caller) {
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
            if matches!(arg.kind, VarKind::Local { index: true })
                && self.writes_param[callee_idx][k]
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
            if arg.kind == VarKind::Free {
                continue;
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
            } else if arg.kind == VarKind::Global
                && self.reachable_globals[callee_idx].contains(arg.name.text.as_str())
            {
                errors.push(Diagnostic::new(
                    Code::AliasedArgument,
                    arg.name.span,
                    format!(
                        "argument `{}` aliases global variable `{}` referenced in `{}` (L2 aliasing)",
                        arg.source, arg.name.text, callee.name.text
                    ),
                ));
            }
        }
    }
}

struct Direct<'a, 'b> {
    declared: &'b HashSet<&'a str>,
    param_idx: &'b HashMap<&'a str, usize>,
    by_name: &'b HashMap<&'a str, usize>,
    procs: &'a [RawProc],
    edges: &'b mut Vec<usize>,
    globals: &'b mut HashSet<&'a str>,
    writes: &'b mut [bool],
    param_edges: &'b mut Vec<(usize, usize, usize)>,
}

impl<'a> Direct<'a, '_> {
    fn write(&mut self, x: &'a Name) {
        if let Some(&k) = self.param_idx.get(x.text.as_str()) {
            self.writes[k] = true;
        } else if self.declared.contains(x.text.as_str()) {
            self.globals.insert(x.text.as_str());
        }
    }

    fn expr(&mut self, e: &'a Expr) {
        match &e.kind {
            ExprKind::Lit(_) => {}
            ExprKind::Var(x) => {
                if !self.param_idx.contains_key(x.text.as_str())
                    && self.declared.contains(x.text.as_str())
                {
                    self.globals.insert(x.text.as_str());
                }
            }
            ExprKind::Bin(_, a, b) => {
                self.expr(a);
                self.expr(b);
            }
            ExprKind::Not(a) | ExprKind::Shift(_, a, _) => self.expr(a),
        }
    }

    fn body(&mut self, body: &'a [RawStmt]) {
        for s in body {
            match s {
                RawStmt::Core(st) => match &st.kind {
                    StmtKind::Skip => {}
                    StmtKind::Update { x, e, .. } | StmtKind::Mem { x, e, .. } => {
                        self.write(x);
                        self.expr(e);
                    }
                    StmtKind::Swap(x, y) => {
                        self.write(x);
                        self.write(y);
                    }
                    StmtKind::Park { x, .. } | StmtKind::Wake { x, .. } | StmtKind::Burn(x) => {
                        self.write(x);
                    }
                    StmtKind::If { .. }
                    | StmtKind::Loop { .. }
                    | StmtKind::Call(_)
                    | StmtKind::Uncall(_) => {}
                },
                RawStmt::If { c, t, f, d, .. } => {
                    self.expr(c);
                    self.expr(d);
                    self.body(t);
                    self.body(f);
                }
                RawStmt::Loop { a, b, r, c, .. } => {
                    self.expr(a);
                    self.expr(c);
                    self.body(b);
                    self.body(r);
                }
                RawStmt::Call { proc, args, .. } => {
                    if proc.text != MAIN
                        && let Some(&dst) = self.by_name.get(proc.text.as_str())
                    {
                        self.edges.push(dst);
                        if args.len() == self.procs[dst].params.len() {
                            for (k, arg) in args.iter().enumerate() {
                                if let Some(&pk) = self.param_idx.get(arg.name.text.as_str()) {
                                    self.param_edges.push((dst, k, pk));
                                }
                            }
                        }
                    }
                    for arg in args {
                        if arg.kind == VarKind::Global {
                            self.globals.insert(arg.name.text.as_str());
                        }
                    }
                }
            }
        }
    }
}

fn propagate_globals<'a>(edges: &[Vec<usize>], globals: &mut [HashSet<&'a str>]) {
    loop {
        let mut changed = false;
        for u in 0..edges.len() {
            let add: Vec<&'a str> = edges[u]
                .iter()
                .flat_map(|&v| globals[v].iter().copied())
                .filter(|g| !globals[u].contains(g))
                .collect();
            for g in add {
                changed |= globals[u].insert(g);
            }
        }
        if !changed {
            break;
        }
    }
}

fn propagate_writes(param_edges: &[Vec<(usize, usize, usize)>], writes: &mut [Vec<bool>]) {
    loop {
        let mut changed = false;
        for (i, edges) in param_edges.iter().enumerate() {
            for &(dst, k, pk) in edges {
                if writes[dst][k] && !writes[i][pk] {
                    writes[i][pk] = true;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
}
