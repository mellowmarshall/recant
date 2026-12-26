#![doc = "Zero-burn reversible lowering for SIMD broadcast (`splat`), lane swap, and lane rotation statements."]

use crate::arrays::ArrayAccessKind;
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::params::{Arg, RawStmt, VarKind};
use crate::read::{Reader, kids};
use crate::scoped::desugar;
use crate::typecheck_stmt;
use crate::types::{ExprType, ScalarType};
use crate::wide64::{bin, lit, var};
use recant_ast::ast::{BinOp, Expr, ExprKind, MemOp, Name, ShiftOp, StmtKind, UpdateOp};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;

fn bare_splat(node: &Cst) -> Option<&Cst> {
    if node.rule == Rule::SimdSplat {
        Some(node)
    } else if let [child] = node.kids.as_slice() {
        bare_splat(child)
    } else {
        None
    }
}

fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a
}

fn exch(x: &Name, array: &Name, index: Expr, span: Span) -> RawStmt {
    RawStmt::ArrayAccess {
        kind: ArrayAccessKind::Mem {
            op: MemOp::Exch,
            x: x.clone(),
            lane: 0,
        },
        array: array.clone(),
        index,
        inverted: false,
        span,
    }
}

fn cycle_rotate(array: &Name, len: u32, shift: u32, lane: &Name, span: Span) -> Vec<RawStmt> {
    let shift = shift % len;
    if shift == 0 {
        return vec![crate::wide_stmt::core(StmtKind::Skip, span)];
    }
    let cycles = gcd(len, shift);
    let cycle_len = len / cycles;
    let mut out = Vec::new();
    for c in 0..cycles {
        out.push(desugar::zero(lane, span));
        out.push(exch(lane, array, lit(c, span), span));
        for step in (1..cycle_len).rev() {
            let pos = (c + step * shift) % len;
            out.push(exch(lane, array, lit(pos, span), span));
        }
        out.push(exch(lane, array, lit(c, span), span));
        out.push(desugar::zero(lane, span));
    }
    out
}

fn barrel_rotate(
    array: &Name,
    len: u32,
    amount: Expr,
    right: bool,
    lane: &Name,
    span: Span,
) -> Vec<RawStmt> {
    let bits = len.trailing_zeros();
    let mut out = Vec::new();
    for bit in 0..bits {
        let step = 1u32 << bit;
        let rot = if right { (len - step) % len } else { step };
        let shifted = if bit == 0 {
            amount.clone()
        } else {
            Expr {
                kind: ExprKind::Shift(ShiftOp::Right, Box::new(amount.clone()), bit),
                span,
            }
        };
        let masked = bin(BinOp::And, shifted, lit(1, span), span);
        let cond = Expr {
            kind: ExprKind::Not(Box::new(bin(BinOp::Eq, masked, lit(0, span), span))),
            span,
        };
        let body = cycle_rotate(array, len, rot, lane, span);
        out.push(RawStmt::If {
            for_bounds: false,
            c: cond.clone(),
            t: body,
            f: vec![crate::wide_stmt::core(StmtKind::Skip, span)],
            d: Some(cond),
            fi_span: span,
            span,
        });
    }
    out
}

fn reads_array_in_reads(array: &str, reads: &[RawStmt]) -> bool {
    reads.iter().any(|s| match s {
        RawStmt::ArrayAccess { array: a, .. } => a.text == array,
        _ => false,
    })
}

impl Reader<'_> {
    fn resolve_simd_place(
        &self,
        place: &Cst,
        what: &str,
    ) -> Result<(Arg, u32, ScalarType), Diagnostic> {
        let span = self.span(place);
        let arg = self.locals.borrow_mut().arg_place(self.place(place)?);
        let is_simd = {
            let locals = self.locals.borrow();
            locals.simd.is_simd_arg(
                &arg,
                |base| locals.struct_params.get(base).map(String::as_str),
                &locals.structs,
            )
        };
        match arg.kind {
            VarKind::GlobalArray(len, elem_ty) | VarKind::ArrayParam(len, elem_ty) if is_simd => {
                Ok((arg, len, elem_ty))
            }
            _ => Err(Diagnostic::new(
                Code::TypeMismatch,
                span,
                format!("{what} requires a `simd<T, N>` vector"),
            )),
        }
    }

    pub(crate) fn splat_update(
        &self,
        left: &Cst,
        rhs: &Cst,
        op: UpdateOp,
        span: Span,
    ) -> Result<Option<Vec<RawStmt>>, Diagnostic> {
        let Some(splat) = bare_splat(rhs) else {
            return Ok(None);
        };
        let (arg, len, elem_ty) = self.resolve_simd_place(left, "`splat(...)` update target")?;
        if !matches!(op, UpdateOp::Add | UpdateOp::Sub | UpdateOp::Xor) {
            return Err(Diagnostic::new(
                Code::TypeMismatch,
                span,
                "SIMD broadcast update supports `+=`, `-=`, and `^=` only",
            ));
        }
        let exprs = kids(splat, Rule::Expression);
        if exprs.len() != 1 {
            return Err(Diagnostic::new(
                Code::WrongArity,
                self.span(splat),
                format!("`splat` expects 1 argument, found {}", exprs.len()),
            ));
        }
        let val_cst = exprs[0];
        let val_span = self.span(val_cst);
        self.check_unsigned_literal(val_cst, Some(elem_ty))?;
        let first_slot = self.locals.borrow().slot_count();
        let ((val_expr, val_ty, val_taint), reads) =
            self.capture_reads(|| self.expr_stored(val_cst))?;
        if reads_array_in_reads(&arg.name.text, &reads)
            || crate::arrays::expr_occurs(&arg.name.text, &val_expr).is_some()
        {
            return Err(Diagnostic::new(
                Code::SelfUpdate,
                val_span,
                format!(
                    "SIMD broadcast update `splat(...)` cannot read its destination vector `{}`",
                    arg.source
                ),
            ));
        }
        let (splat_slot, lane_slot) = {
            let mut locals = self.locals.borrow_mut();
            typecheck_stmt::check_update(op, elem_ty, val_ty, span, &mut locals.errors);
            locals.secret_update(op, &arg.name, &val_taint, true);
            let is_sec = locals.is_secret(&arg.name.text) || val_taint.is_some();
            let s = locals.fresh_temp("$simd_splat", span);
            let l = locals.fresh_temp("$simd_lane", span);
            if is_sec {
                locals.mark_secret(&s);
                locals.mark_secret(&l);
            }
            (s, l)
        };
        let mut core = Vec::with_capacity(len as usize * 3 + 6);
        core.push(desugar::zero(&splat_slot, span));
        core.push(desugar::update(
            UpdateOp::Xor,
            &splat_slot,
            val_expr.clone(),
            span,
        ));
        core.push(desugar::zero(&lane_slot, span));
        for k in 0..len {
            let swap = exch(&lane_slot, &arg.name, lit(k, span), span);
            core.push(swap.clone());
            core.push(desugar::update(op, &lane_slot, var(&splat_slot), span));
            core.push(swap);
        }
        core.push(desugar::zero(&lane_slot, span));
        core.push(desugar::update(UpdateOp::Xor, &splat_slot, val_expr, span));
        core.push(desugar::zero(&splat_slot, span));
        let wrapped = self.wrap_reads(reads, core, first_slot, val_span)?;
        Ok(Some(wrapped))
    }

    pub(crate) fn simd_stmt(
        &self,
        node: &Cst,
        span: Span,
    ) -> Result<Option<Vec<RawStmt>>, Diagnostic> {
        match node.rule {
            Rule::SwapStatement => self.composite_swap(node).map(Some),
            Rule::LaneRotateStatement => self.lane_rotate_stmt(node, span).map(Some),
            Rule::SwapLanesStatement => self.swap_lanes_stmt(node, span).map(Some),
            _ => Ok(None),
        }
    }

    pub(crate) fn swap_lanes_stmt(
        &self,
        node: &Cst,
        span: Span,
    ) -> Result<Vec<RawStmt>, Diagnostic> {
        let [place] = kids(node, Rule::Place)[..] else {
            return Err(self.odd(node));
        };
        let [i_cst, j_cst] = kids(node, Rule::Expression)[..] else {
            return Err(self.odd(node));
        };
        let (arg, len, _) = self.resolve_simd_place(place, "`swap_lanes` target")?;
        let first_slot = self.locals.borrow().slot_count();
        let ((i_expr, i_ty, i_taint), i_reads) = self.capture_reads(|| self.expr_typed(i_cst))?;
        let ((j_expr, j_ty, j_taint), j_reads) = self.capture_reads(|| self.expr_typed(j_cst))?;
        let mut reads = i_reads;
        reads.extend(j_reads);
        if reads_array_in_reads(&arg.name.text, &reads) {
            return Err(Diagnostic::new(
                Code::SelfUpdate,
                span,
                format!(
                    "`swap_lanes` index expression cannot read its target vector `{}`",
                    arg.source
                ),
            ));
        }
        {
            let mut locals = self.locals.borrow_mut();
            typecheck_stmt::check_array_index(i_ty, self.span(i_cst), &mut locals.errors);
            typecheck_stmt::check_array_index(j_ty, self.span(j_cst), &mut locals.errors);
            locals.secret_address(&i_taint, "SIMD lane index");
            locals.secret_address(&j_taint, "SIMD lane index");
        }
        let ci = crate::const_array_loops::constant(&i_expr);
        let cj = crate::const_array_loops::constant(&j_expr);
        for (c, sp) in [(ci, self.span(i_cst)), (cj, self.span(j_cst))] {
            if let Some(k) = c
                && k >= len
            {
                return Err(Diagnostic::new(
                    Code::ArraySize,
                    sp,
                    format!("SIMD lane index {k} is out of bounds for lane count {len}"),
                ));
            }
        }
        if let (Some(a), Some(b)) = (ci, cj)
            && a == b
        {
            return Err(Diagnostic::new(
                Code::SelfSwap,
                span,
                format!("cannot swap lane {a} with itself"),
            ));
        }
        let temp = {
            let mut locals = self.locals.borrow_mut();
            let t = locals.fresh_temp("$simd_swap", span);
            if locals.is_secret(&arg.name.text) {
                locals.mark_secret(&t);
            }
            t
        };
        let swap_body = vec![
            desugar::zero(&temp, span),
            exch(&temp, &arg.name, i_expr.clone(), span),
            exch(&temp, &arg.name, j_expr.clone(), span),
            exch(&temp, &arg.name, i_expr.clone(), span),
            desugar::zero(&temp, span),
        ];
        let mut out = Vec::new();
        for (idx, c) in [(&i_expr, ci), (&j_expr, cj)] {
            if c.is_none() {
                self.record_bounds_trap(span);
                out.push(desugar::assert(
                    bin(BinOp::Lt, idx.clone(), lit(len, span), span),
                    span,
                ));
            }
        }
        if ci.is_some() && cj.is_some() {
            out.extend(swap_body);
        } else {
            let ne = Expr {
                kind: ExprKind::Not(Box::new(bin(BinOp::Eq, i_expr, j_expr, span))),
                span,
            };
            out.push(RawStmt::If {
                for_bounds: false,
                c: ne.clone(),
                t: swap_body,
                f: vec![crate::wide_stmt::core(StmtKind::Skip, span)],
                d: Some(ne),
                fi_span: span,
                span,
            });
        }
        self.wrap_reads(reads, out, first_slot, span)
    }

    pub(crate) fn lane_rotate_stmt(
        &self,
        node: &Cst,
        span: Span,
    ) -> Result<Vec<RawStmt>, Diagnostic> {
        let right = !kids(node, Rule::LaneRotateRight).is_empty();
        let name = if right { "rotr_lanes" } else { "rotl_lanes" };
        let [place] = kids(node, Rule::Place)[..] else {
            return Err(self.odd(node));
        };
        let [amt_cst] = kids(node, Rule::Expression)[..] else {
            return Err(self.odd(node));
        };
        let (arg, len, _) = self.resolve_simd_place(place, &format!("`{name}` target"))?;
        let first_slot = self.locals.borrow().slot_count();
        let ((amt_expr, amt_ty, amt_taint), reads) =
            self.capture_reads(|| self.expr_typed(amt_cst))?;
        if reads_array_in_reads(&arg.name.text, &reads) {
            return Err(Diagnostic::new(
                Code::SelfUpdate,
                self.span(amt_cst),
                format!(
                    "`{name}` shift amount cannot read its target vector `{}`",
                    arg.source
                ),
            ));
        }
        {
            let mut locals = self.locals.borrow_mut();
            if let Some(k) = amt_taint {
                locals.refuse(
                    Code::SecretOperation,
                    k.span,
                    format!(
                        "the lane rotation amount reads secret `{}`: rotating lanes by a secret leaks it through memory addresses (L8)",
                        k.text
                    ),
                );
            }
            if !matches!(
                amt_ty,
                ExprType::Error
                    | ExprType::Literal(_)
                    | ExprType::UntypedInt(None | Some(false))
                    | ExprType::Known(
                        ScalarType::Word | ScalarType::U8 | ScalarType::U16 | ScalarType::U32
                    )
            ) {
                locals.refuse(
                    Code::TypeMismatch,
                    self.span(amt_cst),
                    format!("`{name}` requires an unsigned integer rotation amount"),
                );
            }
        }
        let lane = {
            let mut locals = self.locals.borrow_mut();
            let t = locals.fresh_temp("$simd_rot", span);
            if locals.is_secret(&arg.name.text) {
                locals.mark_secret(&t);
            }
            t
        };
        let body = if let Some(k) = crate::const_array_loops::constant(&amt_expr) {
            let shift = if right {
                (len - (k % len)) % len
            } else {
                k % len
            };
            cycle_rotate(&arg.name, len, shift, &lane, span)
        } else {
            barrel_rotate(&arg.name, len, amt_expr, right, &lane, span)
        };
        self.wrap_reads(reads, body, first_slot, span)
    }
}
