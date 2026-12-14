//! Named fixed-length reversible arrays as a derived core form
//! (spec/lang/README.md, Derived forms): `array a[N]` declarations laid out
//! contiguously in core data memory `m[base .. base + N]`, bounds-checked
//! indexed operations (`x <=> a[e]`, `x ^= a[e]`, `a[e] op= rhs`), and
//! typed array parameters (`array a[N]`) under L2 disjoint aliasing.

use recant_ast::ast::{BinOp, Expr, ExprKind, MemOp, Name, Stmt, StmtKind};

use crate::params::RawStmt;
use crate::types::ScalarType;
use crate::with_invert;
use recant_ast::ast::UpdateOp;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::{HashMap, HashSet};

/// Static memory slice assigned to a declared array `m[base .. base + len]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ArrayInfo {
    pub(crate) base: u32,
    pub(crate) len: u32,
    pub(crate) elem_ty: ScalarType,
}

/// The home words of a slice parameter ([`crate::slice_calls`]): its base
/// address and its length, both run-time words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SliceInfo {
    pub(crate) base: String,
    pub(crate) len: String,
}

/// Static layout of all declared top-level arrays in a program, and the
/// home words of each slice parameter by its home name.
#[derive(Clone, Debug, Default)]
pub(crate) struct ArrayLayout {
    pub(crate) arrays: HashMap<String, ArrayInfo>,
    pub(crate) slices: HashMap<String, SliceInfo>,
}

/// Where an array access goes: a fixed array or a slice's home words.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Region<'a> {
    Fixed(ArrayInfo),
    Slice(&'a SliceInfo),
}

impl ArrayLayout {
    /// The region of the array or slice home `name`.
    pub(crate) fn region(&self, name: &str) -> Option<Region<'_>> {
        (self.arrays.get(name).map(|&info| Region::Fixed(info)))
            .or_else(|| self.slices.get(name).map(Region::Slice))
    }
}

/// Parameter kind in a procedure header (`[T] x`, `array [T] a[N]`,
/// `array [T] a[]`, or `struct T s`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ParamKind {
    Scalar(ScalarType),
    Array {
        dims: Vec<u32>,
        len: u32,
        elem_ty: ScalarType,
        valid_size: bool,
        size_span: Span,
    },
    Struct {
        type_name: String,
        valid_type: bool,
        type_span: Span,
    },
    /// A slice of one-word elements ([`crate::slice_calls`]).
    Slice(ScalarType),
}

/// One formal parameter of a procedure.
#[derive(Clone, Debug)]
pub(crate) struct Param {
    pub(crate) name: Name,
    pub(crate) kind: ParamKind,
    pub(crate) borrow: crate::borrow::Borrow,
    /// Declared `secret` (Law L8, [`crate::secret`]).
    pub(crate) secret: bool,
}

/// The operation of a bounds-checked array access statement.
#[derive(Clone, Debug)]
pub(crate) enum ArrayAccessKind {
    /// `x <=> a[e]` or `x ^= a[e]`.
    Mem { op: MemOp, x: Name, lane: u32 },
    /// `a[e] op= rhs`, lowered through the fresh zero-checked temp `slot`.
    Update { op: UpdateOp, slot: Name, rhs: Expr },
    /// `x ^= a[i]`, where `i` is the counter of a loop over the indices of
    /// the fixed array `a` (its zero check), so the access needs no bounds
    /// pair.
    Counted { x: Name, lane: u32 },
}

/// Check every `ArrayAccess` statement in `body` once before lowering.
pub(crate) fn check_body_accesses(
    body: &[RawStmt],
    known_scalars: &HashSet<String>,
    suppressed: &HashSet<String>,
    errors: &mut Vec<Diagnostic>,
) {
    for s in body {
        match s {
            RawStmt::PendingWith(_) => unreachable!("with already resolved"),
            RawStmt::Core(_) | RawStmt::Call { .. } => {}
            RawStmt::If { t, f, .. } => {
                check_body_accesses(t, known_scalars, suppressed, errors);
                check_body_accesses(f, known_scalars, suppressed, errors);
            }
            RawStmt::Loop { b, r, .. } => {
                check_body_accesses(b, known_scalars, suppressed, errors);
                check_body_accesses(r, known_scalars, suppressed, errors);
            }
            RawStmt::ArrayAccess { kind, index, .. } => {
                check_access(kind, index, known_scalars, suppressed, errors);
            }
        }
    }
}

/// Check the scalar target and expressions of one array access statement once
/// (before lowering clones `index` into reversible bounds assertions).
pub(crate) fn check_access(
    kind: &ArrayAccessKind,
    index: &Expr,
    known_scalars: &HashSet<String>,
    suppressed: &HashSet<String>,
    errors: &mut Vec<Diagnostic>,
) {
    match kind {
        ArrayAccessKind::Mem { x, .. } | ArrayAccessKind::Counted { x, .. } => {
            check_scalar_var(x, known_scalars, suppressed, errors);
            check_scalar_expr(index, known_scalars, suppressed, errors);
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
            check_scalar_expr(index, known_scalars, suppressed, errors);
            check_scalar_expr(rhs, known_scalars, suppressed, errors);
        }
    }
}

/// Check that `x` is a known scalar variable (names in `suppressed` were
/// already diagnosed during reading as `ArrayKind`, `StructKind`,
/// `UnknownField`, `InvalidConst`, or `Undeclared`; a slice word `a#len`
/// is read from a slice parameter).
pub(crate) fn check_scalar_var(
    x: &Name,
    known_scalars: &HashSet<String>,
    suppressed: &HashSet<String>,
    errors: &mut Vec<Diagnostic>,
) {
    let slice_word = x.text.contains(crate::specialize_subst::SLICE_WORD);
    if !known_scalars.contains(&x.text) && !suppressed.contains(&x.text) && !slice_word {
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
    known_scalars: &HashSet<String>,
    suppressed: &HashSet<String>,
    errors: &mut Vec<Diagnostic>,
) {
    match &e.kind {
        ExprKind::Lit(_) => {}
        ExprKind::Var(x) => check_scalar_var(x, known_scalars, suppressed, errors),
        ExprKind::Bin(_, a, b) => {
            check_scalar_expr(a, known_scalars, suppressed, errors);
            check_scalar_expr(b, known_scalars, suppressed, errors);
        }
        ExprKind::Not(a) | ExprKind::Shift(_, a, _) => {
            check_scalar_expr(a, known_scalars, suppressed, errors)
        }
        ExprKind::Wide(_, args) => {
            for a in args.iter() {
                check_scalar_expr(a, known_scalars, suppressed, errors);
            }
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
        ExprKind::Wide(_, args) => args.iter().find_map(|a| expr_occurs(x, a)),
    }
}

fn expr(kind: ExprKind, span: Span) -> Expr {
    Expr { kind, span }
}

fn bounds_assert(index: Expr, lim: Expr, span: Span) -> Stmt {
    let skip = || {
        vec![Stmt {
            kind: StmtKind::Skip,
            span,
        }]
    };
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
    } else if let ExprKind::Lit(k) = index.kind {
        expr(ExprKind::Lit(base.wrapping_add(k)), span)
    } else {
        let base_lit = expr(ExprKind::Lit(base), span);
        expr(
            ExprKind::Bin(BinOp::Add, Box::new(base_lit), Box::new(index)),
            span,
        )
    }
}

/// Lower one bounds-checked array statement onto core memory `m[base + index]`,
/// or, when `inverted`, core.bend's `inv` of that lowering. A slice's base
/// and length are its home words: `m[_p_a__base + index]`, `index < _p_a__len`.
///
/// Wrapping dynamic or out-of-bounds accesses with `bounds_assert` on both
/// entry and exit guarantees an out-of-bounds index stops with `SAssert`
/// before touching data memory in both forward and backward directions.
/// Constant indices statically proven `< info.len` omit the tautological
/// entry/exit `bounds_assert` pairs.
pub(crate) fn lower_access(
    kind: ArrayAccessKind,
    region: Region<'_>,
    index: Expr,
    inverted: bool,
    span: Span,
) -> Vec<Stmt> {
    let forward = match region {
        Region::Fixed(info) => lower_forward(kind, info, index, span),
        Region::Slice(slice) => lower_slice(kind, slice, index, span),
    };
    match inverted {
        true => with_invert::invert_core_seq(&forward),
        false => forward,
    }
}

fn var(text: &str, span: Span) -> Expr {
    let name = Name {
        text: text.to_string(),
        span,
    };
    expr(ExprKind::Var(name), span)
}

fn lower_slice(kind: ArrayAccessKind, slice: &SliceInfo, index: Expr, span: Span) -> Vec<Stmt> {
    let base = Box::new(var(&slice.base, span));
    let addr = expr(
        ExprKind::Bin(BinOp::Add, base, Box::new(index.clone())),
        span,
    );
    let check = || bounds_assert(index.clone(), var(&slice.len, span), span);
    let mut out = vec![check()];
    out.extend(access(kind, addr, span));
    out.push(check());
    out
}

fn lower_forward(kind: ArrayAccessKind, info: ArrayInfo, index: Expr, span: Span) -> Vec<Stmt> {
    let statically_in_bounds = matches!(kind, ArrayAccessKind::Counted { .. })
        || matches!(index.kind, ExprKind::Lit(k) if k < info.len);
    let addr = offset_addr(info.base, index.clone(), span);
    let mut out = Vec::with_capacity(7);
    let check = || bounds_assert(index.clone(), expr(ExprKind::Lit(info.len), span), span);
    if !statically_in_bounds {
        out.push(check());
    }
    let addr = match kind {
        ArrayAccessKind::Mem { lane, .. } | ArrayAccessKind::Counted { lane, .. }
            if info.elem_ty.is_wide() =>
        {
            use crate::wide64::bin;
            let doubled = bin(BinOp::Add, index.clone(), index.clone(), span);
            offset_addr(info.base + lane, doubled, span)
        }
        _ => addr,
    };
    out.extend(access(kind, addr, span));
    if !statically_in_bounds {
        out.push(check());
    }
    out
}

/// The memory statements of one access at `addr`.
fn access(kind: ArrayAccessKind, addr: Expr, span: Span) -> Vec<Stmt> {
    let mut out = Vec::with_capacity(5);
    match kind {
        ArrayAccessKind::Mem { op, x, .. } => {
            out.push(Stmt {
                kind: StmtKind::Mem { op, x, e: addr },
                span,
            });
        }
        ArrayAccessKind::Counted { x, .. } => {
            out.push(Stmt {
                kind: StmtKind::Mem {
                    op: MemOp::Xor,
                    x,
                    e: addr,
                },
                span,
            });
        }
        ArrayAccessKind::Update { op, slot, rhs } => {
            out.push(zero_assert(&slot, span));
            out.push(Stmt {
                kind: StmtKind::Mem {
                    op: MemOp::Exch,
                    x: slot.clone(),
                    e: addr.clone(),
                },
                span,
            });
            out.push(Stmt {
                kind: StmtKind::Update {
                    op,
                    x: slot.clone(),
                    e: rhs,
                },
                span,
            });
            out.push(Stmt {
                kind: StmtKind::Mem {
                    op: MemOp::Exch,
                    x: slot.clone(),
                    e: addr,
                },
                span,
            });
            out.push(zero_assert(&slot, span));
        }
    }
    out
}
