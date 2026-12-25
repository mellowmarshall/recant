use crate::arrays::ArrayAccessKind;
use crate::borrow::Borrow;
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::params::{Arg, RawStmt, VarKind};
use crate::read::{Reader, kids};
use crate::scoped::desugar;
use crate::types::ScalarType;
use recant_ast::ast::{Expr, ExprKind, MemOp, Name, Stmt, StmtKind};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;

type IndexedCallArgs = (Vec<Arg>, Vec<RawStmt>, Vec<Name>);

#[derive(Clone, Debug)]
pub(crate) struct IndexedBorrow {
    pub(crate) array: Arg,
    pub(crate) index: Expr,
    pub(crate) index_reads: Vec<String>,
    pub(crate) group: usize,
}

impl Reader<'_> {
    pub(crate) fn record_call(
        &self,
        s: &Cst,
        p: &Cst,
        span: Span,
    ) -> Result<Vec<RawStmt>, Diagnostic> {
        let mut args = Vec::new();
        let mut swaps = Vec::new();
        let mut slots = Vec::new();
        let mut group = 0usize;
        for list in kids(s, Rule::ArgumentList) {
            for arg in kids(list, Rule::Argument) {
                if let Some(el) = kids(arg, Rule::SliceArgument).first() {
                    args.push(self.slice_argument(arg, el)?);
                } else if let Some(el) = kids(arg, Rule::ArrayElement).first() {
                    let (actual, exchange, allocated) =
                        self.indexed_call_argument(arg, el, group)?;
                    args.extend(actual);
                    swaps.extend(exchange);
                    slots.extend(allocated);
                } else {
                    args.extend(self.arg_place(arg)?);
                }
                group += 1;
            }
        }
        let mut out: Vec<_> = slots.iter().map(|s| desugar::zero(s, span)).collect();
        out.extend(swaps.iter().cloned());
        out.push(RawStmt::Call {
            uncall: s.rule == Rule::UncallStatement,
            proc: self.name(p)?,
            args,
            frame: self.locals.borrow().frame_words(),
            span,
        });
        out.extend(swaps.into_iter().rev());
        out.extend(slots.iter().map(|s| desugar::zero(s, span)));
        Ok(out)
    }

    fn indexed_call_argument(
        &self,
        arg: &Cst,
        el: &Cst,
        group: usize,
    ) -> Result<IndexedCallArgs, Diagnostic> {
        let span = self.span(el);
        if kids(el, Rule::Place).is_empty() {
            if !kids(el, Rule::AssociatedTarget).is_empty() {
                return Err(Diagnostic::new(
                    Code::InvalidConst,
                    span,
                    "constant array elements cannot be passed as procedure arguments",
                ));
            }
            return Err(self.odd(el));
        }
        let source_display = self.indexed_source_display(el)?;
        let before = self.locals.borrow().errors.len();
        let path = self.array_path(el)?;
        let array = self.locals.borrow_mut().arg_place(path);
        match array.kind.clone() {
            VarKind::GlobalArray(_, elem_ty)
            | VarKind::ArrayParam(_, elem_ty)
            | VarKind::SliceParam(elem_ty) => {
                self.indexed_scalar_argument(arg, el, array, elem_ty, source_display, group)
            }
            VarKind::GlobalStruct(ty) | VarKind::StructParam(ty)
                if crate::record_arrays::parts(&ty).is_some() =>
            {
                let (actual, swaps, slots) = self.indexed_record_argument(
                    arg,
                    el,
                    array,
                    &ty,
                    source_display,
                    false,
                    group,
                )?;
                Ok((vec![actual], swaps, slots))
            }
            VarKind::Free => Err(Diagnostic::new(
                Code::Undeclared,
                span,
                format!("array `{source_display}` is not declared (R-BND)"),
            )),
            VarKind::Invalid => {
                let mut locals = self.locals.borrow_mut();
                if locals.errors.len() > before {
                    Err(locals.errors.remove(before))
                } else {
                    Err(Diagnostic::new(
                        Code::ArrayKind,
                        span,
                        format!("`{source_display}` is not an array"),
                    ))
                }
            }
            _ => Err(Diagnostic::new(
                Code::ArrayKind,
                span,
                format!("`{source_display}` is not an array"),
            )),
        }
    }

    fn indexed_source_display(&self, el: &Cst) -> Result<String, Diagnostic> {
        let mut raw = self.place(kids(el, Rule::Place)[0])?;
        for f in kids(el, Rule::Identifier) {
            raw.push(self.name(f)?);
        }
        Ok(crate::resolve_path::path_text(&raw))
    }

    fn indexed_scalar_argument(
        &self,
        arg: &Cst,
        el: &Cst,
        mut array: Arg,
        elem_ty: ScalarType,
        source_display: String,
        group: usize,
    ) -> Result<IndexedCallArgs, Diagnostic> {
        let span = self.span(el);
        let dims = if array.dims.is_empty() {
            vec![u32::MAX]
        } else {
            array.dims.clone()
        };
        let (index, index_setup) = self.capture_reads(|| self.axis_index(el, &dims))?;
        let mut index_reads = Vec::new();
        collect_expr_reads(&index, &mut index_reads);
        collect_stmt_reads(&index_setup, &mut index_reads);
        self.array_reads.borrow_mut().extend(index_setup);
        let borrow = Borrow::read(arg);
        let op = if borrow.shared() {
            MemOp::Xor
        } else {
            MemOp::Exch
        };
        let mut locals = self.locals.borrow_mut();
        let is_secret = locals.is_secret(&array.name.text);
        array.source = source_display.clone();
        let lane_count = elem_ty.words();
        let mut slots = Vec::with_capacity(lane_count as usize);
        let mut swaps = Vec::with_capacity(lane_count as usize);
        let mut actuals = Vec::with_capacity(lane_count as usize);
        for lane in 0..lane_count {
            let stem = match (elem_ty.is_wide(), lane) {
                (false, _) => "$indexed_scalar",
                (true, 0) => "$indexed_lo",
                (true, _) => "$indexed_hi",
            };
            let slot = locals.fresh_temp(stem, span);
            locals
                .structs
                .slot_display
                .insert(slot.text.clone(), source_display.clone());
            if is_secret {
                locals.secret.insert(slot.text.clone());
                locals.secret_params.insert(slot.text.clone());
            }
            swaps.push(RawStmt::ArrayAccess {
                kind: ArrayAccessKind::Mem {
                    op,
                    x: slot.clone(),
                    lane,
                },
                array: Name {
                    text: array.name.text.clone(),
                    span,
                },
                index: index.clone(),
                inverted: false,
                span,
            });
            actuals.push(Arg {
                name: slot.clone(),
                source: source_display.clone(),
                kind: VarKind::Local {
                    index: false,
                    ty: elem_ty,
                },
                borrow,
                secret: if is_secret {
                    vec![String::new()]
                } else {
                    Vec::new()
                },
                indexed: Some(Box::new(IndexedBorrow {
                    array: array.clone(),
                    index: index.clone(),
                    index_reads: index_reads.clone(),
                    group,
                })),
                range: None,
                dims: Vec::new(),
            });
            slots.push(slot);
        }
        Ok((actuals, swaps, slots))
    }

    pub(crate) fn indexed_argument(
        &self,
        arg: &Cst,
        el: &Cst,
        pattern: bool,
    ) -> Result<(Arg, Vec<RawStmt>, Vec<Name>), Diagnostic> {
        let span = self.span(el);
        let source_display = self.indexed_source_display(el)?;
        let path = self.array_path(el)?;
        let array = self.locals.borrow_mut().arg_place(path);
        let (VarKind::GlobalStruct(ty) | VarKind::StructParam(ty)) = &array.kind else {
            return Err(Diagnostic::new(
                Code::ArrayKind,
                span,
                "indexed arguments require an array of records",
            ));
        };
        let ty = ty.clone();
        self.indexed_record_argument(arg, el, array, &ty, source_display, pattern, 0)
    }

    #[allow(clippy::too_many_arguments)]
    fn indexed_record_argument(
        &self,
        arg: &Cst,
        el: &Cst,
        mut array: Arg,
        ty: &str,
        source_display: String,
        pattern: bool,
        group: usize,
    ) -> Result<(Arg, Vec<RawStmt>, Vec<Name>), Diagnostic> {
        let span = self.span(el);
        let Some((record, _)) = crate::record_arrays::parts(ty) else {
            return Err(Diagnostic::new(
                Code::ArrayKind,
                span,
                "indexed arguments require an array of records",
            ));
        };
        let record = record.to_owned();
        let (index, index_reads) = if pattern {
            let index = self.pattern_index(el)?;
            let mut reads = Vec::new();
            collect_expr_reads(&index, &mut reads);
            (index, reads)
        } else {
            let (index, index_setup) = self.capture_reads(|| self.array_index(el))?;
            let mut reads = Vec::new();
            collect_expr_reads(&index, &mut reads);
            collect_stmt_reads(&index_setup, &mut reads);
            self.array_reads.borrow_mut().extend(index_setup);
            (index, reads)
        };
        let borrow = Borrow::read(arg);
        let op = if !pattern && borrow.shared() {
            MemOp::Xor
        } else {
            MemOp::Exch
        };
        let base = if pattern {
            self.locals
                .borrow_mut()
                .arg_place(self.place(kids(el, Rule::Place)[0])?)
        } else {
            array.source = source_display.clone();
            array.clone()
        };
        let mut locals = self.locals.borrow_mut();
        let (root, slots) = locals.allocate_record("$indexed_record", &record, span, false)?;
        let mut swaps = Vec::new();
        for (rel, slot) in locals.structs.leaf_scalars(&record).iter().zip(&slots) {
            let (rel, lane) = if let Some(rel) = rel.strip_suffix(".$lo") {
                (rel, 0)
            } else if let Some(rel) = rel.strip_suffix(".$hi") {
                (rel, 1)
            } else {
                (rel.as_str(), 0)
            };
            let key = match &array.kind {
                VarKind::GlobalStruct(_) => locals.structs.instances[&array.name.text].arrays[rel]
                    .0
                    .clone(),
                _ => format!("{}.{rel}", array.name.text),
            };
            locals
                .structs
                .slot_display
                .insert(slot.text.clone(), format!("{source_display}.{rel}"));
            if locals.is_secret(&key) {
                locals.secret.insert(slot.text.clone());
                locals.secret_params.insert(slot.text.clone());
            }
            swaps.push(RawStmt::ArrayAccess {
                kind: ArrayAccessKind::Mem {
                    op,
                    x: slot.clone(),
                    lane,
                },
                array: Name { text: key, span },
                index: index.clone(),
                inverted: false,
                span,
            });
        }
        let mut actual = Arg {
            name: root,
            source: source_display,
            kind: VarKind::StructParam(record),
            borrow,
            secret: Vec::new(),
            indexed: None,
            range: None,
            dims: Vec::new(),
        };
        actual.secret = locals.arg_leaves(&actual);
        actual.indexed = Some(Box::new(IndexedBorrow {
            array: base,
            index,
            index_reads,
            group,
        }));
        Ok((actual, swaps, slots))
    }
}

fn collect_expr_reads(expr: &Expr, out: &mut Vec<String>) {
    match &expr.kind {
        ExprKind::Var(n) => {
            if !out.contains(&n.text) {
                out.push(n.text.clone());
            }
        }
        ExprKind::Bin(_, a, b) => {
            collect_expr_reads(a, out);
            collect_expr_reads(b, out);
        }
        ExprKind::Not(a) | ExprKind::Shift(_, a, _) => collect_expr_reads(a, out),
        ExprKind::Wide(_, args) => args.iter().for_each(|a| collect_expr_reads(a, out)),
        ExprKind::Lit(_) => {}
    }
}

fn collect_core_reads(stmt: &Stmt, out: &mut Vec<String>) {
    match &stmt.kind {
        StmtKind::Update { e, .. } | StmtKind::Mem { e, .. } => collect_expr_reads(e, out),
        StmtKind::If { c, t, f, d } => {
            collect_expr_reads(c, out);
            collect_expr_reads(d, out);
            for s in t.iter().chain(f) {
                collect_core_reads(s, out);
            }
        }
        StmtKind::Loop { a, b, r, c } => {
            collect_expr_reads(a, out);
            collect_expr_reads(c, out);
            for s in b.iter().chain(r) {
                collect_core_reads(s, out);
            }
        }
        _ => {}
    }
}

fn collect_stmt_reads(stmts: &[RawStmt], out: &mut Vec<String>) {
    for stmt in stmts {
        match stmt {
            RawStmt::PendingWith(w) => {
                collect_stmt_reads(&w.block.setup, out);
                collect_stmt_reads(&w.block.body, out);
            }
            RawStmt::Core(st) => collect_core_reads(st, out),
            RawStmt::If { c, t, f, d, .. } => {
                collect_expr_reads(c, out);
                if let Some(d) = d {
                    collect_expr_reads(d, out);
                }
                collect_stmt_reads(t, out);
                collect_stmt_reads(f, out);
            }
            RawStmt::Loop { a, b, r, c, .. } => {
                collect_expr_reads(a, out);
                collect_expr_reads(c, out);
                collect_stmt_reads(b, out);
                collect_stmt_reads(r, out);
            }
            RawStmt::ArrayAccess {
                kind, array, index, ..
            } => {
                if !out.contains(&array.text) {
                    out.push(array.text.clone());
                }
                collect_expr_reads(index, out);
                if let ArrayAccessKind::Update { rhs, .. } = kind {
                    collect_expr_reads(rhs, out);
                }
            }
            RawStmt::Call { .. } => {}
        }
    }
}
