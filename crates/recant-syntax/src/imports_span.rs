//! Span anchoring for multi-file `import`s (#1023): anchors imported-module
//! diagnostics onto the root file's `import` directive while preserving the
//! imported file's path and `line:column`, and re-anchors imported AST nodes
//! onto the root `import` directive once imported-module checks finish.

use crate::arrays::{ArrayAccessKind, ParamKind};
use crate::params::{Arg, RawProc, RawStmt};
use recant_ast::ast::{Expr, ExprKind, Stmt, StmtKind};
use recant_ast::diag::Diagnostic;
use recant_ast::span::{Lines, Span};

/// Anchor diagnostic `d` (originating in imported `src` at `display`) onto
/// `root_span` in the root file, preserving the imported `line:column` in its
/// message.
pub(crate) fn anchor(mut d: Diagnostic, display: &str, src: &str, root_span: Span) -> Diagnostic {
    let pos = Lines::new(src).pos(d.span.start);
    d.message = format!(
        "in imported file `{display}` ({pos}): {}",
        strip_private_scope(&d.message)
    );
    d.span = root_span;
    d
}

pub(crate) fn strip_private_scope(msg: &str) -> String {
    let mut out = String::with_capacity(msg.len());
    let mut rest = msg;
    while let Some(pos) = rest.find('$') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 1..];
        let digits = after.bytes().take_while(|b| b.is_ascii_digit()).count();
        if digits > 0 && after[digits..].starts_with("::") {
            rest = &after[digits + 2..];
        } else {
            out.push('$');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// Re-anchor every span inside an imported procedure onto `span` in the root
/// file once all imported-module front-end checks have finished.
pub(crate) fn reanchor_proc(p: &mut RawProc, span: Span) {
    p.name.span = span;
    p.span = span;
    if p.params_span.is_some() {
        p.params_span = Some(span);
    }
    for param in &mut p.params {
        param.name.span = span;
        match &mut param.kind {
            ParamKind::Scalar(_) | ParamKind::Slice(_) => {}
            ParamKind::Array { size_span, .. } => *size_span = span,
            ParamKind::Struct { type_span, .. } => *type_span = span,
        }
    }
    reanchor_stmts(&mut p.body, span);
}

fn reanchor_stmts(body: &mut [RawStmt], span: Span) {
    for s in body {
        match s {
            RawStmt::PendingWith(_) => unreachable!("with already resolved"),
            RawStmt::Core(st) => reanchor_core(st, span),
            RawStmt::If {
                c,
                t,
                f,
                d,
                fi_span,
                span: sp,
                ..
            } => {
                *sp = span;
                *fi_span = span;
                reanchor_expr(c, span);
                reanchor_stmts(t, span);
                reanchor_stmts(f, span);
                if let Some(d) = d {
                    reanchor_expr(d, span);
                }
            }
            RawStmt::Loop {
                a,
                b,
                r,
                c,
                spec,
                span: sp,
                ..
            } => {
                // an imported procedure's loop specs are dropped, as its
                // contract is (crate::loop_spec)
                *spec = None;
                *sp = span;
                reanchor_expr(a, span);
                reanchor_stmts(b, span);
                reanchor_stmts(r, span);
                reanchor_expr(c, span);
            }
            RawStmt::Call {
                proc,
                args,
                span: sp,
                ..
            } => {
                *sp = span;
                proc.span = span;
                for Arg {
                    name,
                    indexed,
                    range,
                    ..
                } in args
                {
                    name.span = span;
                    if let Some(indexed) = indexed {
                        indexed.array.name.span = span;
                        reanchor_expr(&mut indexed.index, span);
                    }
                    for bound in range.iter_mut().flat_map(|r| r.iter_mut()) {
                        reanchor_expr(bound, span);
                    }
                }
            }
            RawStmt::ArrayAccess {
                kind,
                array,
                index,
                span: sp,
                ..
            } => {
                *sp = span;
                array.span = span;
                reanchor_expr(index, span);
                match kind {
                    ArrayAccessKind::Mem { x, .. } | ArrayAccessKind::Counted { x, .. } => {
                        x.span = span
                    }
                    ArrayAccessKind::Update { slot, rhs, .. } => {
                        slot.span = span;
                        reanchor_expr(rhs, span);
                    }
                }
            }
        }
    }
}

fn reanchor_core(st: &mut Stmt, span: Span) {
    st.span = span;
    match &mut st.kind {
        StmtKind::Skip => {}
        StmtKind::Update { x, e, .. } | StmtKind::Mem { x, e, .. } => {
            x.span = span;
            reanchor_expr(e, span);
        }
        StmtKind::Swap(x, y) => {
            x.span = span;
            y.span = span;
        }
        StmtKind::Park { x, .. }
        | StmtKind::Wake { x, .. }
        | StmtKind::Burn(x)
        | StmtKind::InExch(x)
        | StmtKind::InEnd(x)
        | StmtKind::OutCommit(x) => x.span = span,
        StmtKind::Call(p) | StmtKind::Uncall(p) => p.span = span,
        StmtKind::If { c, t, f, d } => {
            reanchor_expr(c, span);
            for s in t {
                reanchor_core(s, span);
            }
            for s in f {
                reanchor_core(s, span);
            }
            reanchor_expr(d, span);
        }
        StmtKind::Loop { a, b, r, c } => {
            reanchor_expr(a, span);
            for s in b {
                reanchor_core(s, span);
            }
            for s in r {
                reanchor_core(s, span);
            }
            reanchor_expr(c, span);
        }
    }
}

fn reanchor_expr(e: &mut Expr, span: Span) {
    e.span = span;
    match &mut e.kind {
        ExprKind::Lit(_) => {}
        ExprKind::Var(x) => x.span = span,
        ExprKind::Bin(_, a, b) => {
            reanchor_expr(a, span);
            reanchor_expr(b, span);
        }
        ExprKind::Not(a) | ExprKind::Shift(_, a, _) => reanchor_expr(a, span),
        ExprKind::Wide(_, args) => args.iter_mut().for_each(|a| reanchor_expr(a, span)),
    }
}
