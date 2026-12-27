//! Reading statements and scoped derived forms from the concrete syntax tree
//! ([`crate::read::Reader`]).

use crate::arrays::ArrayAccessKind;
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::params::{Arg, RawStmt};
use crate::read::{Reader, kids, leaf};
use crate::scoped::desugar;
use crate::typecheck_stmt;
use crate::types::{ExprType, ScalarType};
use recant_ast::ast::{Expr, MemOp, Name, Stmt, StmtKind, UpdateOp};
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

impl Reader<'_> {
    /// A place (`x`, `const`, or `s.f` / `s.a.b`) read in an expression.
    pub(crate) fn read_place(&self, n: &Cst) -> Result<(Expr, ExprType), Diagnostic> {
        let path = self.place(n)?;
        let (expr, ty) = self.locals.borrow_mut().read_place(path);
        if let recant_ast::ast::ExprKind::Var(name) = &expr.kind
            && let Some(value) = self.locals.borrow().constant_indices.get(&name.text)
        {
            return Ok((
                crate::wide64::lit(*value, expr.span),
                ExprType::Literal(*value),
            ));
        }
        Ok((expr, ty))
    }

    /// A place (`x` or `s.f` / `s.a.b`) written by a statement.
    pub(crate) fn write_place(&self, n: &Cst) -> Result<(Name, Option<ScalarType>), Diagnostic> {
        let path = self.place(n)?;
        Ok(self.locals.borrow_mut().write_place(path))
    }

    /// A place (`x`, `a`, `s`, or nested field) passed as a `call` or `uncall` argument.
    pub(crate) fn arg_place(&self, n: &Cst) -> Result<Vec<Arg>, Diagnostic> {
        let [place] = kids(n, Rule::Place)[..] else {
            return Err(self.odd(n));
        };
        let mut locals = self.locals.borrow_mut();
        let arg = locals.arg_place(self.place(place)?);
        use crate::params::VarKind::*;
        let ty = match arg.kind {
            Global(ty) | Param(ty) | GlobalField(ty) | ParamField(ty) | Local { ty, .. } => ty,
            _ => ScalarType::Word,
        };
        Ok(locals
            .callable_words(&arg.name, ty)
            .into_iter()
            .map(|name| {
                let mut arg = Arg {
                    name,
                    borrow: crate::borrow::Borrow::read(n),
                    ..arg.clone()
                };
                arg.secret = locals.arg_leaves(&arg);
                arg
            })
            .collect())
    }

    pub(crate) fn stmts(&self, n: &Cst) -> Result<Vec<RawStmt>, Diagnostic> {
        let mut out = Vec::new();
        let mut records = Vec::new();
        for s in kids(n, Rule::Statement) {
            if let Some(binding) = s.kids.first().filter(|b| {
                b.rule == Rule::LetStatement
                    && crate::composite_local_lower::initializers(b).is_empty()
            }) {
                let slots = self.record_binding(binding)?;
                out.extend(self.local_zeroes(&slots, self.span(binding)));
                records.push(slots);
            } else {
                out.extend(self.stmt(s)?);
            }
        }
        for slots in records.into_iter().rev() {
            out.extend(self.local_zeroes(&slots, self.span(n)));
            self.locals.borrow_mut().close();
        }
        if n.kids.first().is_some_and(|k| k.rule == Rule::LeftBrace)
            && n.kids.last().is_some_and(|k| k.rule == Rule::RightBrace)
            && kids(n, Rule::Statement).is_empty()
        {
            out.push(crate::wide_stmt::core(StmtKind::Skip, self.span(n)));
        }
        Ok(out)
    }

    /// A derived form ([`crate::scoped`]) as its core statements, or
    /// `None` for a core form.
    fn derived(&self, s: &Cst, span: Span) -> Result<Option<Vec<RawStmt>>, Diagnostic> {
        if s.rule == Rule::LocalStatement && crate::composite_local_lower::composite(s) {
            return self.initialized_local_record(s).map(Some);
        }
        let exprs = kids(s, Rule::Expression);
        let bodies = kids(s, Rule::Statements);
        let names = kids(s, Rule::Identifier);
        Ok(Some(match (s.rule, &exprs[..], &bodies[..], &names[..]) {
            (Rule::LocalStatement, [e_cst, d_cst], [b], [x, y]) => {
                let explicit = self.scalar_type(s)?;
                if let Some(ty) = explicit.filter(|ty| ty.is_wide()) {
                    return Ok(Some(self.wide_local(s, ty)?));
                }
                let init_first = self.locals.borrow().slot_count();
                let ((e, init_ty, e_taint), init_reads) =
                    self.capture_reads(|| self.expr_stored(e_cst))?;
                let (x, y) = (self.name(x)?, self.name(y)?);
                let ty = typecheck_stmt::check_local_init(
                    explicit,
                    init_ty,
                    self.span(e_cst),
                    &mut self.locals.borrow_mut().errors,
                );
                let slot = self.locals.borrow_mut().open(&x, false, ty);
                if self.secret(s) {
                    self.locals.borrow_mut().mark_secret(&slot);
                }
                let init_stmts = self.wrap_reads(
                    init_reads,
                    vec![desugar::update(UpdateOp::Xor, &slot, e, span)],
                    init_first,
                    self.span(e_cst),
                )?;
                let b = self.stmts(b)?;
                self.locals.borrow_mut().delocal(&x, &y);
                let delocal_first = self.locals.borrow().slot_count();
                let ((d, delocal_ty, d_taint), delocal_reads) =
                    self.capture_reads(|| self.expr_stored(d_cst))?;
                let mut locals = self.locals.borrow_mut();
                typecheck_stmt::check_assign(ty, delocal_ty, self.span(d_cst), &mut locals.errors);
                locals.secret_init(&slot, "this `local`", [&e_taint, &d_taint]);
                locals.close();
                drop(locals);
                let delocal_stmts = self.wrap_reads(
                    delocal_reads,
                    vec![desugar::update(UpdateOp::Xor, &slot, d, span)],
                    delocal_first,
                    self.span(d_cst),
                )?;
                let mut out = vec![desugar::zero(&slot, span)];
                out.extend(init_stmts);
                out.extend(b);
                out.extend(delocal_stmts);
                out.push(desugar::zero(&slot, span));
                out
            }
            (Rule::ForStatement, ..) => self.for_stmt(s, span)?,
            // with s do b end (crate::read_with)
            (Rule::WithStatement, [], [_, _], []) => self.with_stmt(s, span)?,
            (Rule::LetStatement, ..) => self.misplaced_let(span),
            _ => return Ok(None),
        }))
    }

    pub(crate) fn stmt_inner(&self, n: &Cst) -> Result<Vec<RawStmt>, Diagnostic> {
        let [s] = n.kids.as_slice() else {
            return Err(self.odd(n));
        };
        let span = self.span(n);
        if s.rule == Rule::ChannelStatement {
            return self.channel_stmt(s);
        }
        if s.rule == Rule::RetagStatement {
            return self.retag(s);
        }
        if let Some(out) = self.simd_stmt(s, span)? {
            return Ok(out);
        }
        if matches!(s.rule, Rule::MatchStatement | Rule::ModernIfLet) {
            return self.match_stmt(s);
        }
        if crate::edition::is_modern(self.toks)
            && matches!(s.rule, Rule::Swap | Rule::IndexedSwap | Rule::ArrayExchange)
        {
            return self.composite_swap(s);
        }
        if let Some(out) = self.derived(s, span)? {
            return Ok(out);
        }
        let exprs = kids(s, Rule::Expression);
        let bodies = kids(s, Rule::Statements);
        let names = kids(s, Rule::Identifier);
        let places = kids(s, Rule::Place);
        let raw = match (s.rule, &exprs[..], &bodies[..], &names[..], &places[..]) {
            (Rule::SkipStatement, [], [], [], []) => RawStmt::Core(Stmt {
                kind: StmtKind::Skip,
                span,
            }),
            (Rule::Update, [e_cst], [], [], [x]) => {
                let op = kids(s, Rule::UpdateOperator)
                    .first()
                    .and_then(|o| crate::read_ops::from_rule::<UpdateOp>(leaf(o).rule))
                    .ok_or_else(|| self.odd(s))?;
                if let Some(out) = self.const_record_update(x, e_cst, op, span)? {
                    return Ok(out);
                }
                if let Some(out) = self.const_array_update(x, e_cst, op, span)? {
                    return Ok(out);
                }
                if let Some(out) = self.byte_array_update(x, e_cst, op, span)? {
                    return Ok(out);
                }
                if let Some(out) = self.splat_update(x, e_cst, op, span)? {
                    return Ok(out);
                }
                if let Some(out) = self.bulk_update(x, e_cst, op, span)? {
                    return Ok(out);
                }
                let (x, tx) = self.write_place(x)?;
                self.check_unsigned_literal(e_cst, tx)?;
                if let Some(ty) = tx.filter(|ty| ty.is_wide()) {
                    return self.wide_update(op, &x, ty, e_cst, span);
                }
                let (e, te, taint) = if matches!(op, UpdateOp::Rotl | UpdateOp::Rotr) {
                    self.expr_typed(e_cst)?
                } else {
                    self.expr_stored(e_cst)?
                };
                let mut locals = self.locals.borrow_mut();
                if let Some(tx) = tx {
                    typecheck_stmt::check_update(op, tx, te, span, &mut locals.errors);
                }
                locals.secret_update(op, &x, &taint, false);
                drop(locals);
                RawStmt::Core(Stmt {
                    kind: StmtKind::Update { op, x, e },
                    span,
                })
            }
            (Rule::Swap, [], [], [], [x, y]) => return self.scalar_swap(x, y, span),
            (Rule::MemoryExchange | Rule::MemoryXor, [], [], [], [x]) => {
                let word = kids(s, Rule::MemoryWord);
                let [w] = word.as_slice() else {
                    return Err(self.odd(s));
                };
                if self.has_arrays.get() {
                    self.locals.borrow_mut().raw_memory_mix(self.span(w));
                }
                let [e_cst] = kids(w, Rule::Expression)[..] else {
                    return Err(self.odd(w));
                };
                let (x, tx) = self.write_place(x)?;
                let (e, idx_ty, taint) = self.expr_typed(e_cst)?;
                let op = match s.rule {
                    Rule::MemoryExchange => MemOp::Exch,
                    _ => MemOp::Xor,
                };
                {
                    let mut locals = self.locals.borrow_mut();
                    if let Some(tx) = tx {
                        typecheck_stmt::check_raw_mem_target(tx, x.span, &mut locals.errors);
                    }
                    typecheck_stmt::check_array_index(idx_ty, self.span(e_cst), &mut locals.errors);
                    locals.secret_address(&taint, "a data-memory word `m[e]`");
                    locals.secret_memory(op, &x, span);
                }
                RawStmt::Core(Stmt {
                    kind: StmtKind::Mem { op, x, e },
                    span,
                })
            }
            (Rule::ArrayExchange | Rule::ArrayXor, [], [], [], [x]) => {
                let [el] = kids(s, Rule::ArrayElement)[..] else {
                    return Err(self.odd(s));
                };
                let op = if s.rule == Rule::ArrayExchange {
                    MemOp::Exch
                } else {
                    MemOp::Xor
                };
                if s.rule == Rule::ArrayXor
                    && let Some(out) = self.const_record_update(x, el, UpdateOp::Xor, span)?
                {
                    return Ok(out);
                }
                if s.rule == Rule::ArrayXor
                    && let Some(out) = self.const_array_xor(x, el, span)?
                {
                    return Ok(out);
                }
                if let Some(out) = self.record_exchange(x, el, op, span)? {
                    return Ok(out);
                }
                if s.rule == Rule::ArrayXor
                    && let Some(out) = self.byte_index_xor(x, el, span)?
                {
                    return Ok(out);
                }
                let (x, tx) = self.write_place(x)?;
                let (array, elem_ty, index) = self.array_element(el)?;
                let (op, what) = match s.rule {
                    Rule::ArrayExchange => (MemOp::Exch, "exchange"),
                    _ => (MemOp::Xor, "xor"),
                };
                let mut locals = self.locals.borrow_mut();
                if let (Some(tx), Some(et)) = (tx, elem_ty) {
                    typecheck_stmt::check_same_type(what, tx, et, span, &mut locals.errors);
                }
                if tx.is_some_and(ScalarType::is_wide) && elem_ty.is_some_and(ScalarType::is_wide) {
                    let x = locals.wide_words(&x);
                    locals.secret_move(&x[0], &array, op == MemOp::Xor, span);
                    return crate::wide_stmt::mem_pair(op, x, array, index, span);
                }
                locals.secret_move(&x, &array, op == MemOp::Xor, span);
                drop(locals);
                RawStmt::ArrayAccess {
                    kind: ArrayAccessKind::Mem { op, x, lane: 0 },
                    array,
                    index,
                    inverted: false,
                    span,
                }
            }
            (Rule::ArrayUpdate, [rhs_cst], [], [], []) => {
                let [el] = kids(s, Rule::ArrayElement)[..] else {
                    return Err(self.odd(s));
                };
                let (array, elem_ty, index) = self.array_element(el)?;
                let op = kids(s, Rule::UpdateOperator)
                    .first()
                    .and_then(|o| crate::read_ops::from_rule::<UpdateOp>(leaf(o).rule))
                    .ok_or_else(|| self.odd(s))?;
                if let Some(ty) = elem_ty.filter(|ty| ty.is_wide()) {
                    return self.wide_array_update(op, array, index, ty, rhs_cst, span);
                }
                let (rhs, rhs_ty, taint) = if matches!(op, UpdateOp::Rotl | UpdateOp::Rotr) {
                    self.expr_typed(rhs_cst)?
                } else {
                    self.expr_stored(rhs_cst)?
                };
                let mut locals = self.locals.borrow_mut();
                if let Some(et) = elem_ty {
                    typecheck_stmt::check_update(op, et, rhs_ty, span, &mut locals.errors);
                }
                locals.secret_update(op, &array, &taint, true);
                let slot = locals.fresh_temp("_arr", span);
                drop(locals);
                RawStmt::ArrayAccess {
                    kind: ArrayAccessKind::Update { op, slot, rhs },
                    array,
                    index,
                    inverted: false,
                    span,
                }
            }
            (Rule::ParkStatement | Rule::WakeStatement, [], [], [], [x]) => {
                let z = [Rule::ParkOperator, Rule::WakeOperator]
                    .iter()
                    .flat_map(|r| kids(s, *r))
                    .any(|o| matches!(leaf(o).rule, Rule::ParkZero | Rule::WakeZero));
                let (x, ty) = self.write_place(x)?;
                let locals = self.locals.borrow();
                return Ok(locals
                    .callable_words(&x, ty.unwrap_or_default())
                    .into_iter()
                    .map(|x| {
                        let kind = if s.rule == Rule::ParkStatement {
                            StmtKind::Park { z, x }
                        } else {
                            StmtKind::Wake { z, x }
                        };
                        crate::wide_stmt::core(kind, span)
                    })
                    .collect());
            }
            (Rule::InExchStatement, [], [], [], [x]) => {
                let (x, ty) = self.write_place(x)?;
                let mut locals = self.locals.borrow_mut();
                crate::typecheck::check_input(&x, ty, &mut locals.errors);
                RawStmt::Core(Stmt {
                    kind: StmtKind::InExch(x),
                    span,
                })
            }
            (Rule::InEndStatement, [], [], [], [x]) => {
                let (x, ty) = self.write_place(x)?;
                if ty.is_some_and(ScalarType::is_wide) {
                    let mut locals = self.locals.borrow_mut();
                    let msg = "in_end requires a word of at most 32 bits".to_string();
                    crate::typecheck::err(x.span, msg, &mut locals.errors);
                }
                RawStmt::Core(Stmt {
                    kind: StmtKind::InEnd(x),
                    span,
                })
            }
            (Rule::OutCommitStatement, [], [], [], [x]) => {
                let path = self.place(x)?;
                let mut locals = self.locals.borrow_mut();
                let (x, ty) = locals.output_place(path);
                if ty.is_some_and(ScalarType::is_wide) {
                    return Err(crate::wide_expr::mismatch(
                        span,
                        "out_commit requires a 32-bit word",
                    ));
                }
                locals.secret_output(&x);
                RawStmt::Core(Stmt {
                    kind: StmtKind::OutCommit(x),
                    span,
                })
            }
            (Rule::BurnStatement, [], [], [], [x]) => {
                if let Some(out) = self.bulk_burn(x, span)? {
                    return Ok(out);
                }
                let (x, ty) = self.write_place(x)?;
                let mut locals = self.locals.borrow_mut();
                let words = locals.callable_words(&x, ty.unwrap_or_default());
                locals.secret_burn(&words[0]);
                return Ok(words
                    .into_iter()
                    .map(|x| crate::wide_stmt::core(StmtKind::Burn(x), span))
                    .collect());
            }
            // assert e: if 1 then skip else skip fi e (crate::scoped)
            (Rule::AssertStatement, [e_cst], [], [], []) => {
                let (e, e_ty, taint) = self.expr_typed(e_cst)?;
                let mut locals = self.locals.borrow_mut();
                typecheck_stmt::check_cond(e_ty, self.span(e_cst), &mut locals.errors);
                locals.secret_control(&taint, "this `assert`");
                drop(locals);
                desugar::assert(e, span)
            }
            (Rule::IfStatement, [c_cst, rest @ ..], [t, else_rest @ ..], [], [])
                if rest.len() <= 1 && else_rest.len() <= 1 =>
            {
                return self.if_reads(s, c_cst, rest, t, else_rest, span);
            }
            (Rule::CallStatement | Rule::UncallStatement, [], [], [p], []) => {
                let callee = self.name(p)?;
                if self
                    .locals
                    .borrow()
                    .structs
                    .const_fns
                    .contains_key(&callee.text)
                {
                    return Err(crate::const_fn::invalid(
                        callee.span,
                        "const fn cannot be called with cant or recant",
                    ));
                }
                return self.record_call(s, p, span);
            }
            // an omitted loop part is `loop skip`
            (Rule::LoopStatement, [a_cst, c_cst], [b, r @ ..], [], []) if r.len() <= 1 => {
                let (a, a_ty, taint) =
                    self.forbid_reads(self.span(a_cst), "`from` loop entry assertions", || {
                        self.expr_typed(a_cst)
                    })?;
                let mut locals = self.locals.borrow_mut();
                typecheck_stmt::check_cond(a_ty, self.span(a_cst), &mut locals.errors);
                locals.secret_control(&taint, "the `from` assertion of this loop");
                drop(locals);
                let mut spec = self.loop_spec(s)?;
                let from = self.locals.borrow().slot_count();
                let b = self.stmts(b)?;
                let r = match r {
                    [r] => self.stmts(r)?,
                    _ => vec![RawStmt::Core(Stmt {
                        kind: StmtKind::Skip,
                        span,
                    })],
                };
                let (c, c_ty, taint) =
                    self.forbid_reads(self.span(c_cst), "`until` loop exit conditions", || {
                        self.expr_typed(c_cst)
                    })?;
                let mut locals = self.locals.borrow_mut();
                typecheck_stmt::check_cond(c_ty, self.span(c_cst), &mut locals.errors);
                locals.secret_control(&taint, "the `until` condition of this loop");
                if let Some(spec) = spec.as_mut() {
                    spec.scoped = locals.slots_since(from).map(String::from).collect();
                    spec.guards = [a.span, c.span];
                }
                drop(locals);
                RawStmt::Loop {
                    a,
                    b,
                    r,
                    c,
                    spec,
                    counted: None,
                    span,
                }
            }
            _ => return Err(self.odd(s)),
        };
        Ok(vec![raw])
    }
}
