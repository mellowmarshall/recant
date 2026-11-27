//! Named fixed-length reversible arrays as a derived core form
//! (spec/lang/README.md, Derived forms): `array a[N]` declarations laid out
//! contiguously in core data memory `m[base .. base + N]`, bounds-checked
//! indexed operations (`x <=> a[e]`, `x ^= a[e]`, `a[e] op= rhs`), and
//! typed array parameters (`array a[N]`) under L2 disjoint aliasing.

use crate::ast::{BinOp, Expr, ExprKind, MemOp, Name, Stmt, StmtKind, UpdateOp};
use crate::diag::{Code, Diagnostic};
use crate::params::{Arg, RawStmt, VarKind};
use crate::span::Span;
use std::collections::{HashMap, HashSet};

/// A top-level declaration in source order.
pub(crate) enum TopDecl {
    Scalar(Name),
    Array {
        name: Name,
        len: u32,
        size_span: Span,
    },
}

/// Static memory slice assigned to a declared array `m[base .. base + len]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ArrayInfo {
    pub(crate) base: u32,
    pub(crate) len: u32,
}

/// Static layout of all declared top-level arrays in a program.
#[derive(Clone, Debug, Default)]
pub(crate) struct ArrayLayout {
    pub(crate) arrays: HashMap<String, ArrayInfo>,
}

/// Parameter kind in a procedure header (`x` vs `array a[N]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ParamKind {
    Scalar,
    Array { len: u32, size_span: Span },
}

/// One formal parameter of a procedure.
#[derive(Clone, Debug)]
pub(crate) struct Param {
    pub(crate) name: Name,
    pub(crate) kind: ParamKind,
}

/// The operation of a bounds-checked array access statement.
#[derive(Clone, Debug)]
pub(crate) enum ArrayAccessKind {
    /// `x <=> a[e]` or `x ^= a[e]`.
    Mem { op: MemOp, x: Name },
    /// `a[e] op= rhs`, lowered through the fresh zero-checked temp `slot`.
    Update { op: UpdateOp, slot: Name, rhs: Expr },
}

/// Assign contiguous `m[base .. base + len]` slices to declared arrays in
/// declaration order, returning non-colliding scalar declarations and the
/// array layout. Scalar-only duplicates remain in `vars` for [`crate::check`]
/// so core duplicate-variable diagnostics stay unchanged.
pub(crate) fn build_layout(
    decls: &[TopDecl],
    errors: &mut Vec<Diagnostic>,
) -> (Vec<Name>, ArrayLayout) {
    let mut vars = Vec::new();
    let mut seen_scalars = HashSet::new();
    let mut arrays = HashMap::new();
    let mut total = 0u32;
    for decl in decls {
        match decl {
            TopDecl::Scalar(v) => {
                if arrays.contains_key(&v.text) {
                    errors.push(Diagnostic::new(
                        Code::Duplicate,
                        v.span,
                        format!("variable `{}` has the name of a declared array", v.text),
                    ));
                } else {
                    seen_scalars.insert(v.text.clone());
                    vars.push(v.clone());
                }
            }
            TopDecl::Array {
                name,
                len,
                size_span,
            } => {
                let mut valid_size = true;
                if *len == 0 {
                    errors.push(Diagnostic::new(
                        Code::ArraySize,
                        *size_span,
                        format!("array `{}` must have length at least 1", name.text),
                    ));
                    valid_size = false;
                }
                if seen_scalars.contains(&name.text) {
                    errors.push(Diagnostic::new(
                        Code::Duplicate,
                        name.span,
                        format!("array `{}` has the name of a declared variable", name.text),
                    ));
                    continue;
                }
                if arrays.contains_key(&name.text) {
                    errors.push(Diagnostic::new(
                        Code::Duplicate,
                        name.span,
                        format!("array `{}` is declared twice", name.text),
                    ));
                    continue;
                }
                let base = total;
                if valid_size {
                    match total.checked_add(*len) {
                        Some(next) => total = next,
                        None => errors.push(Diagnostic::new(
                            Code::ArraySize,
                            *size_span,
                            format!(
                                "array `{}` pushes total declared array memory past 2^32 - 1 words",
                                name.text
                            ),
                        )),
                    }
                }
                arrays.insert(name.text.clone(), ArrayInfo { base, len: *len });
            }
        }
    }
    (vars, ArrayLayout { arrays })
}

/// Check that `arg` matches `param`'s scalar/array kind and array length.
/// Returns `true` when the argument may proceed to `IndexWrite` and aliasing
/// checks.
pub(crate) fn check_arg_kind(
    param: &Param,
    arg: &Arg,
    callee: &str,
    errors: &mut Vec<Diagnostic>,
) -> bool {
    match (param.kind, arg.kind) {
        (_, VarKind::Free) => false,
        (ParamKind::Scalar, VarKind::Global | VarKind::Param | VarKind::Local { .. }) => true,
        (ParamKind::Scalar, VarKind::GlobalArray(_) | VarKind::ArrayParam(_)) => {
            errors.push(Diagnostic::new(
                Code::ArrayKind,
                arg.name.span,
                format!(
                    "argument `{}` is an array, expected a scalar variable for parameter `{}` of `{callee}`",
                    arg.source, param.name.text
                ),
            ));
            false
        }
        (
            ParamKind::Array { len: want, .. },
            VarKind::GlobalArray(got) | VarKind::ArrayParam(got),
        ) => {
            if want == got {
                true
            } else if want == 0 || got == 0 {
                false
            } else {
                errors.push(Diagnostic::new(
                    Code::ArraySize,
                    arg.name.span,
                    format!(
                        "argument `{}` has length {got}, expected `array[{want}]` for parameter `{}` of `{callee}`",
                        arg.source, param.name.text
                    ),
                ));
                false
            }
        }
        (
            ParamKind::Array { len: want, .. },
            VarKind::Global | VarKind::Param | VarKind::Local { .. },
        ) => {
            errors.push(Diagnostic::new(
                Code::ArrayKind,
                arg.name.span,
                format!(
                    "argument `{}` is a scalar variable, expected `array[{want}]` for parameter `{}` of `{callee}`",
                    arg.source, param.name.text
                ),
            ));
            false
        }
    }
}

/// Check every `ArrayAccess` statement in `body` once before lowering.
pub(crate) fn check_body_accesses(
    body: &[RawStmt],
    known_scalars: &HashSet<&str>,
    known_arrays: &HashSet<&str>,
    errors: &mut Vec<Diagnostic>,
) {
    for s in body {
        match s {
            RawStmt::Core(_) | RawStmt::Call { .. } => {}
            RawStmt::If { t, f, .. } => {
                check_body_accesses(t, known_scalars, known_arrays, errors);
                check_body_accesses(f, known_scalars, known_arrays, errors);
            }
            RawStmt::Loop { b, r, .. } => {
                check_body_accesses(b, known_scalars, known_arrays, errors);
                check_body_accesses(r, known_scalars, known_arrays, errors);
            }
            RawStmt::ArrayAccess { kind, index, .. } => {
                check_access(kind, index, known_scalars, known_arrays, errors);
            }
        }
    }
}

/// Check the scalar target and expressions of one array access statement once
/// (before lowering clones `index` into reversible bounds assertions).
pub(crate) fn check_access(
    kind: &ArrayAccessKind,
    index: &Expr,
    known_scalars: &HashSet<&str>,
    known_arrays: &HashSet<&str>,
    errors: &mut Vec<Diagnostic>,
) {
    match kind {
        ArrayAccessKind::Mem { x, .. } => {
            check_scalar_var(x, known_scalars, known_arrays, errors);
            check_scalar_expr(index, known_scalars, known_arrays, errors);
            if let Some(at) = expr_occurs(&x.text, index) {
                errors.push(Diagnostic::new(
                    Code::SelfUpdate,
                    at,
                    format!(
                        "`{}` occurs in the address of its own array access, so it could not be undone (R-CHK)",
                        x.text
                    ),
                ));
            }
        }
        ArrayAccessKind::Update { rhs, .. } => {
            check_scalar_expr(index, known_scalars, known_arrays, errors);
            check_scalar_expr(rhs, known_scalars, known_arrays, errors);
        }
    }
}

/// Check that `x` is a known scalar variable (names in `known_arrays` were
/// already refused with [`Code::ArrayKind`] during reading).
pub(crate) fn check_scalar_var(
    x: &Name,
    known_scalars: &HashSet<&str>,
    known_arrays: &HashSet<&str>,
    errors: &mut Vec<Diagnostic>,
) {
    if !known_scalars.contains(x.text.as_str()) && !known_arrays.contains(x.text.as_str()) {
        errors.push(Diagnostic::new(
            Code::Undeclared,
            x.span,
            format!("variable `{}` is not declared (R-BND)", x.text),
        ));
    }
}

/// Check every variable in scalar expression `e`.
pub(crate) fn check_scalar_expr(
    e: &Expr,
    known_scalars: &HashSet<&str>,
    known_arrays: &HashSet<&str>,
    errors: &mut Vec<Diagnostic>,
) {
    match &e.kind {
        ExprKind::Lit(_) => {}
        ExprKind::Var(x) => check_scalar_var(x, known_scalars, known_arrays, errors),
        ExprKind::Bin(_, a, b) => {
            check_scalar_expr(a, known_scalars, known_arrays, errors);
            check_scalar_expr(b, known_scalars, known_arrays, errors);
        }
        ExprKind::Not(a) | ExprKind::Shift(_, a, _) => {
            check_scalar_expr(a, known_scalars, known_arrays, errors)
        }
    }
}

/// First occurrence of variable `x` in `e`.
pub(crate) fn expr_occurs(x: &str, e: &Expr) -> Option<Span> {
    match &e.kind {
        ExprKind::Lit(_) => None,
        ExprKind::Var(y) => (y.text == x).then_some(y.span),
        ExprKind::Bin(_, a, b) => expr_occurs(x, a).or_else(|| expr_occurs(x, b)),
        ExprKind::Not(a) | ExprKind::Shift(_, a, _) => expr_occurs(x, a),
    }
}

fn expr(kind: ExprKind, span: Span) -> Expr {
    Expr { kind, span }
}

fn bounds_assert(index: Expr, len: u32, span: Span) -> Stmt {
    let skip = || {
        vec![Stmt {
            kind: StmtKind::Skip,
            span,
        }]
    };
    let lim = expr(ExprKind::Lit(len), span);
    let cond = expr(
        ExprKind::Bin(BinOp::Lt, Box::new(index), Box::new(lim)),
        span,
    );
    Stmt {
        kind: StmtKind::If {
            c: expr(ExprKind::Lit(1), span),
            t: skip(),
            f: skip(),
            d: cond,
        },
        span,
    }
}

fn zero_assert(slot: &Name, span: Span) -> Stmt {
    let skip = || {
        vec![Stmt {
            kind: StmtKind::Skip,
            span,
        }]
    };
    let lhs = expr(ExprKind::Var(slot.clone()), slot.span);
    let rhs = expr(ExprKind::Lit(0), span);
    let cond = expr(ExprKind::Bin(BinOp::Eq, Box::new(lhs), Box::new(rhs)), span);
    Stmt {
        kind: StmtKind::If {
            c: expr(ExprKind::Lit(1), span),
            t: skip(),
            f: skip(),
            d: cond,
        },
        span,
    }
}

fn offset_addr(base: u32, index: Expr, span: Span) -> Expr {
    if base == 0 {
        index
    } else {
        let base_lit = expr(ExprKind::Lit(base), span);
        expr(
            ExprKind::Bin(BinOp::Add, Box::new(base_lit), Box::new(index)),
            span,
        )
    }
}

/// Lower one bounds-checked array statement onto core memory `m[base + index]`.
///
/// Wrapping the access with `bounds_assert` on both entry and exit guarantees
/// an out-of-bounds index stops with `SAssert` before touching data memory in
/// both forward and backward directions.
pub(crate) fn lower_access(
    kind: ArrayAccessKind,
    info: ArrayInfo,
    index: Expr,
    span: Span,
) -> Vec<Stmt> {
    let addr = offset_addr(info.base, index.clone(), span);
    match kind {
        ArrayAccessKind::Mem { op, x } => vec![
            bounds_assert(index.clone(), info.len, span),
            Stmt {
                kind: StmtKind::Mem { op, x, e: addr },
                span,
            },
            bounds_assert(index, info.len, span),
        ],
        ArrayAccessKind::Update { op, slot, rhs } => vec![
            bounds_assert(index.clone(), info.len, span),
            zero_assert(&slot, span),
            Stmt {
                kind: StmtKind::Mem {
                    op: MemOp::Exch,
                    x: slot.clone(),
                    e: addr.clone(),
                },
                span,
            },
            Stmt {
                kind: StmtKind::Update {
                    op,
                    x: slot.clone(),
                    e: rhs,
                },
                span,
            },
            Stmt {
                kind: StmtKind::Mem {
                    op: MemOp::Exch,
                    x: slot.clone(),
                    e: addr,
                },
                span,
            },
            zero_assert(&slot, span),
            bounds_assert(index, info.len, span),
        ],
    }
}
