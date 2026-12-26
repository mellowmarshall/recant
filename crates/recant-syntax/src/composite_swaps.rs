use crate::arrays::ArrayAccessKind;
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::params::{Arg, RawStmt, VarKind};
use crate::read::Reader;
use crate::scoped::desugar;
use crate::structs::FieldKind;
use crate::types::ScalarType;
use recant_ast::ast::{BinOp, Expr, ExprKind, MemOp, Name, StmtKind};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;

struct Slot {
    name: Name,
    ty: ScalarType,
    len: Option<u32>,
    index: Option<Expr>,
    lane: u32,
}

impl Reader<'_> {
    pub(crate) fn scalar_swap(
        &self,
        x: &Cst,
        y: &Cst,
        span: Span,
    ) -> Result<Vec<RawStmt>, Diagnostic> {
        let (x, tx) = self.write_place(x)?;
        let (y, ty) = self.write_place(y)?;
        let mut locals = self.locals.borrow_mut();
        if let (Some(tx), Some(ty)) = (tx, ty) {
            crate::typecheck_stmt::check_same_type("swap", tx, ty, span, &mut locals.errors);
        }
        if tx.is_some_and(ScalarType::is_wide) && ty.is_some_and(ScalarType::is_wide) {
            let x = locals.wide_words(&x);
            let y = locals.wide_words(&y);
            locals.secret_move(&x[0], &y[0], false, span);
            return Ok(x
                .into_iter()
                .zip(y)
                .map(|(x, y)| crate::wide_stmt::core(StmtKind::Swap(x, y), span))
                .collect());
        }
        locals.secret_move(&x, &y, false, span);
        drop(locals);
        Ok(vec![crate::wide_stmt::core(StmtKind::Swap(x, y), span)])
    }

    pub(crate) fn composite_swap(&self, node: &Cst) -> Result<Vec<RawStmt>, Diagnostic> {
        let operands: Vec<_> = node
            .kids
            .iter()
            .filter(|n| matches!(n.rule, Rule::Place | Rule::ArrayElement))
            .collect();
        let [left, right] = operands[..] else {
            return Err(self.odd(node));
        };
        let span = self.span(node);
        if let Some(out) = self.bulk_swap(left, right, span)? {
            return Ok(out);
        }
        let (a_ty, a) = self.swap_operand(left)?;
        let (b_ty, b) = self.swap_operand(right)?;
        if a_ty != b_ty || a.len() != b.len() {
            return Err(Diagnostic::new(
                Code::TypeMismatch,
                span,
                "swap requires matching types",
            ));
        }
        let check_const_self_index = node.rule == Rule::SwapStatement;
        for x in &a {
            for y in &b {
                if x.index.is_none() && y.index.is_none() && x.name.text == y.name.text {
                    return Err(Diagnostic::new(
                        if crate::tuples::contains_index(left, self.toks) {
                            Code::SelfUpdate
                        } else {
                            Code::SelfSwap
                        },
                        span,
                        "swap operands overlap",
                    ));
                }
                if check_const_self_index
                    && x.name.text == y.name.text
                    && x.lane == y.lane
                    && let (Some(ia), Some(ib)) = (&x.index, &y.index)
                    && let (Some(ka), Some(kb)) = (
                        crate::const_array_loops::constant(ia),
                        crate::const_array_loops::constant(ib),
                    )
                    && ka == kb
                {
                    return Err(Diagnostic::new(
                        Code::SelfSwap,
                        span,
                        format!("cannot swap lane {ka} with itself"),
                    ));
                }
            }
        }
        for index in a.iter().chain(&b).filter_map(|s| s.index.as_ref()) {
            for written in a.iter().chain(&b).filter(|s| s.index.is_none()) {
                if let Some(at) = crate::arrays::expr_occurs(&written.name.text, index) {
                    return Err(Diagnostic::new(
                        Code::SelfUpdate,
                        at,
                        "swap index reads an exchanged variable",
                    ));
                }
            }
        }
        let multi_dim = crate::read::kids(left, Rule::Expression).len() > 1
            || crate::read::kids(right, Rule::Expression).len() > 1;
        let mut out = Vec::new();
        for (a, b) in a.into_iter().zip(b) {
            if multi_dim
                && a.name.text == b.name.text
                && a.lane == b.lane
                && let (Some(i), Some(j)) = (&a.index, &b.index)
            {
                if !matches!((&i.kind, &j.kind), (ExprKind::Lit(x), ExprKind::Lit(y)) if x != y) {
                    self.record_assert_trap(span);
                }
                out.push(desugar::assert(
                    Expr {
                        kind: ExprKind::Not(Box::new(binary(
                            BinOp::Eq,
                            i.clone(),
                            j.clone(),
                            span,
                        ))),
                        span,
                    },
                    span,
                ));
            }
            self.locals
                .borrow_mut()
                .secret_move(&a.name, &b.name, false, span);
            out.extend(self.swap_slots(a, b, span)?);
        }
        Ok(out)
    }

    fn swap_operand(&self, node: &Cst) -> Result<(String, Vec<Slot>), Diagnostic> {
        let indexed = node.rule == Rule::ArrayElement;
        let path = if indexed {
            self.array_path(node)?
        } else {
            self.place(node)?
        };
        let arg = self.locals.borrow_mut().arg_place(path);
        let index = if indexed {
            Some(self.array_index(node)?)
        } else {
            None
        };
        match &arg.kind {
            VarKind::GlobalStruct(ty) | VarKind::StructParam(ty) => {
                let record = if indexed {
                    crate::record_arrays::parts(ty)
                        .map(|(r, _)| r)
                        .ok_or_else(|| {
                            Diagnostic::new(
                                Code::ArrayKind,
                                self.span(node),
                                "indexed swap requires an array",
                            )
                        })?
                } else {
                    ty
                };
                let mut out = Vec::new();
                self.swap_fields(&arg, ty, "", &index, &mut out)?;
                Ok((record.to_owned(), out))
            }
            VarKind::GlobalArray(len, ty) | VarKind::ArrayParam(len, ty) if indexed => {
                let out = (0..ty.words())
                    .map(|lane| Slot {
                        name: arg.name.clone(),
                        ty: *ty,
                        len: Some(*len),
                        index: index.clone(),
                        lane,
                    })
                    .collect();
                Ok((format!("{ty:?}"), out))
            }
            VarKind::Global(ty)
            | VarKind::Param(ty)
            | VarKind::GlobalField(ty)
            | VarKind::ParamField(ty)
            | VarKind::Local { ty, .. }
                if !indexed =>
            {
                let (name, _) = self.write_place(node)?;
                let words = self.locals.borrow().callable_words(&name, *ty);
                Ok((
                    format!("{ty:?}"),
                    words
                        .into_iter()
                        .map(|name| Slot {
                            name,
                            ty: *ty,
                            len: None,
                            index: None,
                            lane: 0,
                        })
                        .collect(),
                ))
            }
            _ => Err(Diagnostic::new(
                Code::TypeMismatch,
                self.span(node),
                "swap requires a variable, record, or array element",
            )),
        }
    }

    fn swap_fields(
        &self,
        arg: &Arg,
        ty: &str,
        prefix: &str,
        index: &Option<Expr>,
        out: &mut Vec<Slot>,
    ) -> Result<(), Diagnostic> {
        let fields = self
            .locals
            .borrow()
            .structs
            .types
            .get(ty)
            .map(|d| d.fields.clone())
            .unwrap_or_default();
        for field in fields {
            let rel = if prefix.is_empty() {
                field.name
            } else {
                format!("{prefix}.{}", field.name)
            };
            match field.kind {
                FieldKind::Struct { type_name } => {
                    self.swap_fields(arg, &type_name, &rel, index, out)?
                }
                FieldKind::Scalar(ty) => {
                    for lane in 0..ty.words() {
                        let rel = if ty.is_wide() {
                            format!("{rel}{}", crate::wide_places::PARAM_LANES[lane as usize])
                        } else {
                            rel.clone()
                        };
                        let text = if matches!(arg.kind, VarKind::GlobalStruct(_)) {
                            self.locals.borrow().structs.instances[&arg.name.text].scalars[&rel]
                                .clone()
                        } else {
                            format!("{}.{rel}", arg.name.text)
                        };
                        out.push(Slot {
                            name: Name {
                                text,
                                span: arg.name.span,
                            },
                            ty,
                            len: None,
                            index: None,
                            lane: 0,
                        });
                    }
                }
                FieldKind::Array {
                    len, elem_ty: ty, ..
                } => {
                    let text = if matches!(arg.kind, VarKind::GlobalStruct(_)) {
                        self.locals.borrow().structs.instances[&arg.name.text].arrays[&rel]
                            .0
                            .clone()
                    } else {
                        format!("{}.{rel}", arg.name.text)
                    };
                    for lane in 0..ty.words() {
                        out.push(Slot {
                            name: Name {
                                text: text.clone(),
                                span: arg.name.span,
                            },
                            ty,
                            len: Some(len),
                            index: index.clone(),
                            lane,
                        });
                    }
                }
                FieldKind::Invalid => {}
            }
        }
        Ok(())
    }

    fn swap_slots(&self, mut a: Slot, mut b: Slot, span: Span) -> Result<Vec<RawStmt>, Diagnostic> {
        if a.ty != b.ty || (a.index.is_none() && b.index.is_none() && a.len != b.len) {
            return Err(Diagnostic::new(
                Code::TypeMismatch,
                span,
                "swap requires matching leaf types",
            ));
        }
        if let Some(len) = a.len
            && a.index.is_none()
            && b.len == a.len
            && b.index.is_none()
        {
            let slot = self.locals.borrow_mut().fresh_temp("$swap_index", span);
            a.index = Some(crate::wide64::var(&slot));
            b.index = a.index.clone();
            let body = self.swap_slots(a, b, span)?;
            return Ok(desugar::for_loop(
                &slot,
                0,
                len.saturating_sub(1),
                body,
                span,
                span,
            ));
        }
        let mut out = Vec::new();
        for slot in [&a, &b] {
            if let (Some(index), Some(len)) = (&slot.index, slot.len) {
                if !matches!(index.kind, ExprKind::Lit(k) if k < len) {
                    self.record_bounds_trap(span);
                }
                out.push(desugar::assert(
                    binary(
                        BinOp::Lt,
                        index.clone(),
                        crate::wide64::lit(len, span),
                        span,
                    ),
                    span,
                ));
            }
        }
        match (&a.index, &b.index) {
            (None, None) => out.push(crate::wide_stmt::core(StmtKind::Swap(a.name, b.name), span)),
            (Some(_), None) => out.push(exchange(&a, b.name, span)),
            (None, Some(_)) => out.push(exchange(&b, a.name, span)),
            (Some(i), Some(j)) => {
                let mut locals = self.locals.borrow_mut();
                let temp = locals.fresh_temp("$swap", span);
                if locals.is_secret(&a.name.text) {
                    locals.mark_secret(&temp);
                }
                drop(locals);
                let body = vec![
                    desugar::zero(&temp, span),
                    exchange(&a, temp.clone(), span),
                    exchange(&b, temp.clone(), span),
                    exchange(&a, temp.clone(), span),
                    desugar::zero(&temp, span),
                ];
                if a.name.text == b.name.text && a.lane == b.lane {
                    let equal = binary(BinOp::Eq, i.clone(), j.clone(), span);
                    let cond = Expr {
                        kind: ExprKind::Not(Box::new(equal)),
                        span,
                    };
                    out.push(RawStmt::If {
                        for_bounds: false,
                        c: cond.clone(),
                        t: body,
                        f: vec![crate::wide_stmt::core(StmtKind::Skip, span)],
                        d: Some(cond),
                        fi_span: span,
                        span,
                    });
                } else {
                    out.extend(body);
                }
            }
        }
        Ok(out)
    }
}

fn exchange(slot: &Slot, x: Name, span: Span) -> RawStmt {
    RawStmt::ArrayAccess {
        kind: ArrayAccessKind::Mem {
            op: MemOp::Exch,
            x,
            lane: slot.lane,
        },
        array: slot.name.clone(),
        index: slot.index.clone().unwrap(),
        inverted: false,
        span,
    }
}

fn binary(op: BinOp, a: Expr, b: Expr, span: Span) -> Expr {
    Expr {
        kind: ExprKind::Bin(op, Box::new(a), Box::new(b)),
        span,
    }
}
