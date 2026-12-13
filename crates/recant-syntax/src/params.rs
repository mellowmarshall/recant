//! Parameterized reversible procedures as a derived core form
//! (spec/lang/README.md, Derived forms): `procedure p(p1, ..., pk) b` with
//! `call p(a1, ..., ak)` and `uncall p(a1, ..., ak)`.
//!
//! Static rules checked before [`crate::specialize::specialize_all`]:
//! - `main` takes no parameters, and every `call`/`uncall` matches its
//!   callee's parameter count (`R-WF-011` `wrong-arity`);
//! - L2 strict disjoint aliasing: no variable, array, struct, or overlapping
//!   struct/field is passed twice to one call, and no argument aliases a
//!   declared global variable, array, or struct field referenced directly or
//!   transitively by the callee (`R-WF-012` `aliased-argument`);
//! - a parameterized procedure on a call-graph cycle has no fixed-length
//!   array parameter and no record parameter with an array field
//!   (`R-WF-013` `param-recursion`); the others take homes
//!   ([`crate::param_homes`]); slice arguments follow [`crate::slice_check`];
//! - a `for` loop index cannot be passed to a parameter written by the
//!   callee (`R-WF-009` `index-write`);
//! - every parameterized procedure's body is checked for `R-WF-003`,
//!   `R-WF-004`, and `R-WF-005` even when never called.

use crate::arrays::{self, ArrayAccessKind, ArrayLayout, Param, ParamKind};
use crate::borrow::{self, CallBorrows};
use crate::callgraph::CallGraph;
use crate::loop_spec::raw_loops;
use crate::secret;
use crate::specialize::{ExpandedProcs, check_template_body, peel_proc, specialize_all};
use crate::structs::StructLayout;
use crate::structs_args;
use crate::types::ScalarType;
use crate::with_uncompute::WithBlock;
use recant_ast::ast::{Expr, Name, Stmt};
use recant_ast::check::MAIN;
use recant_ast::contracts::{LoopSpec, Loops};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::{HashMap, HashSet};

/// How a call argument resolved in its enclosing scope.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum VarKind {
    /// A declared global scalar variable of the program.
    Global(ScalarType),
    /// A declared top-level array of the given length and element type.
    GlobalArray(u32, ScalarType),
    /// A declared top-level struct of the given type name.
    GlobalStruct(String),
    /// A field of a declared top-level struct (lowered to its core word).
    GlobalField(ScalarType),
    /// A scalar parameter of the enclosing procedure.
    Param(ScalarType),
    /// An array parameter of the enclosing procedure, with length and element type.
    ArrayParam(u32, ScalarType),
    /// A slice parameter of the enclosing procedure, with its element type.
    SliceParam(ScalarType),
    /// A struct parameter of the enclosing procedure, with its type name.
    StructParam(String),
    /// A field of a struct parameter (`s.f`) of the enclosing procedure.
    ParamField(ScalarType),
    /// An in-scope `local` or `for` slot (`index` is true for a `for` index).
    Local { index: bool, ty: ScalarType },
    /// Not in scope (undeclared).
    Free,
    /// Already diagnosed during reading (suppresses cascade errors).
    Invalid,
}

/// One argument of a `call` or `uncall` statement.
#[derive(Clone, Debug)]
pub(crate) struct Arg {
    pub(crate) dims: Vec<u32>,
    pub(crate) indexed: Option<Box<crate::indexed_calls::IndexedBorrow>>,
    /// The bounds `lo` and `hi` of a slice argument `a[lo..hi]`.
    pub(crate) range: Option<Box<[Expr; 2]>>,
    /// Resolved store/parameter name, with the argument token's span.
    pub(crate) name: Name,
    /// Source spelling (before slot/field lowering).
    pub(crate) source: String,
    /// Scope kind of the resolved name.
    pub(crate) kind: VarKind,
    pub(crate) borrow: crate::borrow::Borrow,
    /// Its secret leaves (Law L8, [`crate::secret::Locals::arg_leaves`]):
    /// `""` for a secret word or array, the relative paths of a struct's
    /// secret leaf fields; empty when public.
    pub(crate) secret: Vec<String>,
}

/// Surface statement after `local`/`for`/`~`/`const` expansion, before
/// parameterized-procedure specialization.
#[derive(Clone, Debug)]
pub(crate) enum RawStmt {
    PendingWith(Box<crate::read_with::PendingWith>),
    /// A core statement with no nested bodies or call arguments.
    Core(Stmt),
    /// `if c then t [else f] fi [d]` (`d == None` reuses `c` when unmodified)
    If {
        for_bounds: bool,
        c: Expr,
        t: Vec<RawStmt>,
        f: Vec<RawStmt>,
        d: Option<Expr>,
        fi_span: Span,
        span: Span,
    },
    /// `from a do b loop r until c`, and its spec, erased before the
    /// core program ([`crate::loop_spec`])
    Loop {
        a: Expr,
        b: Vec<RawStmt>,
        r: Vec<RawStmt>,
        c: Expr,
        spec: Option<Box<LoopSpec>>,
        counted: Option<(Name, u32, u32)>,
        span: Span,
    },
    /// `call p(...)` or `uncall p(...)` (empty `args` for 0-arg calls).
    Call {
        uncall: bool,
        proc: Name,
        args: Vec<Arg>,
        /// The words of the caller's open scopes ([`crate::frames`]).
        frame: Vec<String>,
        span: Span,
    },
    /// Bounds-checked array operation lowered onto core `m[base + index]`;
    /// `inverted`, core.bend's `inv` of that lowering (the uncomputation of
    /// a `with` setup, [`crate::with_invert`]).
    ArrayAccess {
        kind: ArrayAccessKind,
        array: Name,
        index: Expr,
        inverted: bool,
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
    /// Its `with`s, for the L6 check ([`crate::with_uncompute`]).
    pub(crate) withs: Vec<WithBlock>,
}

fn uses_params(procs: &[RawProc]) -> bool {
    (procs.iter()).any(|p| !p.params.is_empty() || body_has_args(&p.body))
}

/// Check the calls and parameterized procedures of a program, before
/// [`expand`]; returns which procedures take homes
/// ([`crate::param_homes::homed`]).
pub(crate) fn check(
    vars: &[Name],
    slots: &[Name],
    layout: &ArrayLayout,
    structs: &StructLayout,
    suppressed: &HashSet<String>,
    procs: &[RawProc],
    errors: &mut Vec<Diagnostic>,
) -> Vec<bool> {
    if uses_params(procs) {
        let table = ProcTable::new(vars, slots, layout, structs, suppressed, procs, errors);
        table.check_all(errors);
        return table.homed;
    }
    if !layout.arrays.is_empty() || procs.iter().any(|p| body_has_arrays(&p.body)) {
        let known_scalars: HashSet<String> =
            vars.iter().chain(slots).map(|v| v.text.clone()).collect();
        let mut sup = suppressed.clone();
        sup.extend(layout.arrays.keys().cloned());
        for p in procs {
            arrays::check_body_accesses(&p.body, &known_scalars, &sup, errors);
        }
    }
    Vec::new()
}

/// Expand parameterized procedures and named arrays into core 0-arg procedures.
///
/// When the program uses no procedure parameters and no call arguments,
/// statements peel straight to core [`Procedure`]s.
pub(crate) fn expand(
    layout: &ArrayLayout,
    structs: &StructLayout,
    procs: Vec<RawProc>,
    errors: &mut Vec<Diagnostic>,
) -> Option<ExpandedProcs> {
    if !errors.is_empty() {
        return None;
    }
    if !uses_params(&procs) {
        let empty = HashMap::new();
        let loops: Loops = (procs.iter())
            .map(|p| (p.name.text.clone(), raw_loops(&p.body, &empty)))
            .collect();
        return Some(ExpandedProcs {
            procs: procs.into_iter().map(|p| peel_proc(p, layout)).collect(),
            loops,
            ..ExpandedProcs::default()
        });
    }
    let mut by_name = HashMap::new();
    for (i, p) in procs.iter().enumerate() {
        by_name.entry(p.name.text.as_str()).or_insert(i);
    }
    specialize_all(&procs, &by_name, layout, structs, errors)
}

/// Run call-level checks (arity, argument kind/size, L2 aliasing, `for` index
/// writes, parameter recursion) on isolated imported procedures before their
/// spans are re-anchored, returning `(proc_idx, diagnostic)` pairs.
pub(crate) fn check_imported(
    slots: &[Name],
    structs: &StructLayout,
    suppressed: &HashSet<String>,
    procs: &[RawProc],
) -> Vec<(usize, Diagnostic)> {
    let empty_vars = Vec::new();
    let empty_layout = ArrayLayout::default();
    let mut table_errs = Vec::new();
    let table = ProcTable::new(
        &empty_vars,
        slots,
        &empty_layout,
        structs,
        suppressed,
        procs,
        &mut table_errs,
    );
    let mut out = Vec::new();
    for (i, p) in procs.iter().enumerate() {
        let mut proc_errs = Vec::new();
        table.check_calls(i, &p.body, &mut proc_errs);
        for d in proc_errs {
            if !matches!(d.code, Code::UnknownProcedure | Code::Undeclared) {
                out.push((i, d));
            }
        }
    }
    out
}

fn body_has_args(body: &[RawStmt]) -> bool {
    body.iter().any(|s| match s {
        RawStmt::PendingWith(_) => unreachable!("with already resolved"),
        RawStmt::Core(_) | RawStmt::ArrayAccess { .. } => false,
        RawStmt::Call { args, .. } => !args.is_empty(),
        RawStmt::If { t, f, .. } => body_has_args(t) || body_has_args(f),
        RawStmt::Loop { b, r, .. } => body_has_args(b) || body_has_args(r),
    })
}

fn body_has_arrays(body: &[RawStmt]) -> bool {
    body.iter().any(|s| match s {
        RawStmt::PendingWith(_) => unreachable!("with already resolved"),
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
    structs: &'a StructLayout,
    suppressed: &'a HashSet<String>,
    uses_arrays: bool,
    /// First declaration index of each procedure name.
    by_name: HashMap<&'a str, usize>,
    /// Call-graph reachability and parameter-write facts.
    graph: CallGraph,
    /// Which procedures take homes ([`crate::param_homes`]).
    homed: Vec<bool>,
}

impl<'a> ProcTable<'a> {
    fn new(
        vars: &'a [Name],
        slots: &'a [Name],
        layout: &'a ArrayLayout,
        structs: &'a StructLayout,
        suppressed: &'a HashSet<String>,
        procs: &'a [RawProc],
        errors: &mut Vec<Diagnostic>,
    ) -> Self {
        let uses_arrays =
            !layout.arrays.is_empty() || procs.iter().any(|p| body_has_arrays(&p.body));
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
        let graph = CallGraph::analyze(&declared, &declared_arrays, structs, &by_name, procs);
        let homed = crate::param_homes::homed(procs, structs);
        ProcTable {
            procs,
            declared,
            slots: slot_set,
            layout,
            structs,
            suppressed,
            uses_arrays,
            by_name,
            graph,
            homed,
        }
    }

    fn check_all(&self, errors: &mut Vec<Diagnostic>) {
        let base_scalars: HashSet<String> = self
            .declared
            .iter()
            .chain(&self.slots)
            .map(|&s| s.to_string())
            .collect();
        let mut base_suppressed = self.suppressed.clone();
        base_suppressed.extend(self.layout.arrays.keys().cloned());
        base_suppressed.extend(self.structs.vars.iter().cloned());
        for (i, p) in self.procs.iter().enumerate() {
            self.check_calls(i, &p.body, errors);
            if !p.params.is_empty() {
                let mut known = base_scalars.clone();
                let mut sup = base_suppressed.clone();
                for param in &p.params {
                    match &param.kind {
                        ParamKind::Scalar(_) => {
                            known.insert(param.name.text.clone());
                        }
                        ParamKind::Array { .. } | ParamKind::Slice(_) => {
                            sup.insert(param.name.text.clone());
                        }
                        ParamKind::Struct {
                            type_name,
                            valid_type,
                            ..
                        } => {
                            sup.insert(param.name.text.clone());
                            if *valid_type {
                                for rel in self.structs.leaf_scalars(type_name) {
                                    known.insert(format!("{}.{rel}", param.name.text));
                                }
                            }
                        }
                    }
                }
                check_template_body(&p.body, &known, &sup, errors);
            } else if self.uses_arrays {
                arrays::check_body_accesses(&p.body, &base_scalars, &base_suppressed, errors);
            }
        }
    }

    fn check_calls(&self, caller: usize, body: &[RawStmt], errors: &mut Vec<Diagnostic>) {
        for s in body {
            borrow::check_writes(s, &self.procs[caller].params, errors);
            match s {
                RawStmt::PendingWith(_) => unreachable!("with already resolved"),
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
            if arg.kind == VarKind::Free
                && !self.slots.contains(arg.name.text.as_str())
                && !self.structs.field_display.contains_key(&arg.name.text)
            {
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
        let why = (self.procs[caller].params.iter())
            .find_map(|q| crate::param_homes::unhomed(q, self.structs));
        if let Some(why) = why.filter(|_| self.graph.can_reach(callee_idx, caller)) {
            let msg = if callee_idx == caller {
                format!(
                    "parameterized procedure `{}` cannot call itself recursively: {why}",
                    self.procs[caller].name.text
                )
            } else {
                format!(
                    "parameterized procedure `{}` cannot recurse through `{}`: {why}",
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
        self.check_args(caller, callee_idx, args, errors);
    }

    fn check_args(
        &self,
        caller: usize,
        callee_idx: usize,
        args: &[Arg],
        errors: &mut Vec<Diagnostic>,
    ) {
        let callee = &self.procs[callee_idx];
        crate::indexed_borrows::check(
            args,
            callee,
            &self.procs[caller].params,
            self.graph.globals(callee_idx, borrow::Borrow::Bare),
            self.graph.globals(callee_idx, borrow::Borrow::Shared),
            self.structs,
            errors,
        );
        let mut seen = CallBorrows::default();
        for (k, arg) in args.iter().enumerate() {
            if !structs_args::check_arg_kind(&callee.params[k], arg, &callee.name.text, errors) {
                continue;
            }
            let param = &callee.params[k];
            borrow::check_mode(
                arg,
                param,
                &self.procs[caller].params,
                &callee.name.text,
                self.structs,
                errors,
            );
            secret::check_arg(
                &callee.params[k],
                arg,
                &callee.name.text,
                self.structs,
                errors,
            );
            if matches!(arg.kind, VarKind::Local { index: true, .. })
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
            if !crate::slice_check::repeated(args, k) {
                let globals = self.graph.globals(callee_idx, param.borrow);
                seen.arg(arg, param, &callee.name.text, globals, self.structs, errors);
            }
        }
        crate::slice_check::check_call(
            args,
            callee,
            &self.graph.writes_param[callee_idx],
            self.graph.globals(callee_idx, borrow::Borrow::Shared),
            self.structs,
            errors,
        );
        if self.homed[callee_idx] {
            crate::param_homes::check_moved(
                args,
                callee,
                self.graph.globals(callee_idx, borrow::Borrow::Bare),
                self.graph.globals(callee_idx, borrow::Borrow::Shared),
                self.structs,
                errors,
            );
        }
    }
}
