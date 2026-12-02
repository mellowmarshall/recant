//! Reading statements and scoped derived forms from the concrete syntax tree
//! ([`crate::read::Reader`]).

use crate::arrays::ArrayAccessKind;
use crate::ast::{Expr, MemOp, Name, Spelled, Stmt, StmtKind, UpdateOp};
use crate::diag::Diagnostic;
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::params::{Arg, RawStmt};
use crate::read::{Reader, kids, leaf};
use crate::scoped;
use crate::span::Span;

impl Reader<'_> {
    /// A place (`x`, `const`, or `s.f` / `s.a.b`) read in an expression.
    pub(crate) fn read_place(&self, n: &Cst) -> Result<Expr, Diagnostic> {
        let path = self.place(n)?;
        Ok(self.locals.borrow_mut().read_place(path))
    }

    /// A place (`x` or `s.f` / `s.a.b`) written by a statement.
    fn write_place(&self, n: &Cst) -> Result<Name, Diagnostic> {
        let path = self.place(n)?;
        Ok(self.locals.borrow_mut().write_place(path))
    }

    /// A place (`x`, `a`, `s`, or nested field) passed as a `call` or `uncall` argument.
    fn arg_place(&self, n: &Cst) -> Result<Arg, Diagnostic> {
        let path = self.place(n)?;
        Ok(self.locals.borrow_mut().arg_place(path))
    }

    fn array_element(&self, n: &Cst) -> Result<(Name, Expr), Diagnostic> {
        match (&kids(n, Rule::Place)[..], &kids(n, Rule::Expression)[..]) {
            ([p], [e]) => {
                let array = self.locals.borrow_mut().array_place(self.place(p)?);
                Ok((array, self.expr(e)?))
            }
            _ => Err(self.odd(n)),
        }
    }

    pub(crate) fn stmts(&self, n: &Cst) -> Result<Vec<RawStmt>, Diagnostic> {
        let mut out = Vec::new();
        for s in kids(n, Rule::Statement) {
            out.extend(self.stmt(s)?);
        }
        Ok(out)
    }

    /// A derived form ([`crate::scoped`]) as its core statements, or
    /// `None` for a core form.
    fn derived(&self, s: &Cst, span: Span) -> Result<Option<Vec<RawStmt>>, Diagnostic> {
        let exprs = kids(s, Rule::Expression);
        let bodies = kids(s, Rule::Statements);
        let names = kids(s, Rule::Identifier);
        let consts = kids(s, Rule::ConstWord);
        Ok(Some(match (s.rule, &exprs[..], &bodies[..], &names[..]) {
            (Rule::LocalStatement, [e, d], [b], [x, y]) => {
                let e = self.expr(e)?;
                let (x, y) = (self.name(x)?, self.name(y)?);
                let slot = self.locals.borrow_mut().open(&x, false);
                let b = self.stmts(b)?;
                self.locals.borrow_mut().delocal(&x, &y);
                let d = self.expr(d)?;
                self.locals.borrow_mut().close();
                scoped::local(&slot, e, b, d, span)
            }
            (Rule::ForStatement, [], [b], [i]) => {
                let [lo_cst, hi_cst] = consts[..] else {
                    return Err(self.odd(s));
                };
                let bounds = self.span(lo_cst).to(self.span(hi_cst));
                let (lo_cw, hi_cw) = (self.const_word(lo_cst)?, self.const_word(hi_cst)?);
                let lo = self.locals.borrow_mut().const_word(&lo_cw);
                let hi = self.locals.borrow_mut().const_word(&hi_cw);
                if let (Some(lo), Some(hi)) = (lo, hi) {
                    self.locals.borrow_mut().bounds(lo, hi, bounds);
                }
                let slot = self.locals.borrow_mut().open(&self.name(i)?, true);
                let b = self.stmts(b)?;
                self.locals.borrow_mut().close();
                scoped::for_loop(&slot, lo.unwrap_or(0), hi.unwrap_or(0), b, bounds, span)
            }
            _ => return Ok(None),
        }))
    }

    fn stmt(&self, n: &Cst) -> Result<Vec<RawStmt>, Diagnostic> {
        let [s] = n.kids.as_slice() else {
            return Err(self.odd(n));
        };
        let span = self.span(n);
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
            (Rule::Update, [e], [], [], [x]) => {
                let op = kids(s, Rule::UpdateOperator)
                    .first()
                    .and_then(|o| UpdateOp::from_rule(leaf(o).rule))
                    .ok_or_else(|| self.odd(s))?;
                RawStmt::Core(Stmt {
                    kind: StmtKind::Update {
                        op,
                        x: self.write_place(x)?,
                        e: self.expr(e)?,
                    },
                    span,
                })
            }
            (Rule::Swap, [], [], [], [x, y]) => RawStmt::Core(Stmt {
                kind: StmtKind::Swap(self.write_place(x)?, self.write_place(y)?),
                span,
            }),
            (Rule::MemoryExchange | Rule::MemoryXor, [], [], [], [x]) => {
                let word = kids(s, Rule::MemoryWord);
                let [w] = word.as_slice() else {
                    return Err(self.odd(s));
                };
                if self.has_arrays.get() {
                    self.locals.borrow_mut().raw_memory_mix(self.span(w));
                }
                let [e] = kids(w, Rule::Expression)[..] else {
                    return Err(self.odd(w));
                };
                RawStmt::Core(Stmt {
                    kind: StmtKind::Mem {
                        op: match s.rule {
                            Rule::MemoryExchange => MemOp::Exch,
                            _ => MemOp::Xor,
                        },
                        x: self.write_place(x)?,
                        e: self.expr(e)?,
                    },
                    span,
                })
            }
            (Rule::ArrayExchange | Rule::ArrayXor, [], [], [], [x]) => {
                let [el] = kids(s, Rule::ArrayElement)[..] else {
                    return Err(self.odd(s));
                };
                let x = self.write_place(x)?;
                let (array, index) = self.array_element(el)?;
                let op = match s.rule {
                    Rule::ArrayExchange => MemOp::Exch,
                    _ => MemOp::Xor,
                };
                RawStmt::ArrayAccess {
                    kind: ArrayAccessKind::Mem { op, x },
                    array,
                    index,
                    span,
                }
            }
            (Rule::ArrayUpdate, [rhs], [], [], []) => {
                let [el] = kids(s, Rule::ArrayElement)[..] else {
                    return Err(self.odd(s));
                };
                let (array, index) = self.array_element(el)?;
                let op = kids(s, Rule::UpdateOperator)
                    .first()
                    .and_then(|o| UpdateOp::from_rule(leaf(o).rule))
                    .ok_or_else(|| self.odd(s))?;
                let rhs = self.expr(rhs)?;
                let slot = self.locals.borrow_mut().fresh_temp("_arr", span);
                RawStmt::ArrayAccess {
                    kind: ArrayAccessKind::Update { op, slot, rhs },
                    array,
                    index,
                    span,
                }
            }
            (Rule::ParkStatement | Rule::WakeStatement, [], [], [], [x]) => {
                let z = [Rule::ParkOperator, Rule::WakeOperator]
                    .iter()
                    .flat_map(|r| kids(s, *r))
                    .any(|o| matches!(leaf(o).rule, Rule::ParkZero | Rule::WakeZero));
                let x = self.write_place(x)?;
                let kind = match s.rule {
                    Rule::ParkStatement => StmtKind::Park { z, x },
                    _ => StmtKind::Wake { z, x },
                };
                RawStmt::Core(Stmt { kind, span })
            }
            (Rule::BurnStatement, [], [], [], [x]) => RawStmt::Core(Stmt {
                kind: StmtKind::Burn(self.write_place(x)?),
                span,
            }),
            // assert e: if 1 then skip else skip fi e (crate::scoped)
            (Rule::AssertStatement, [e], [], [], []) => scoped::assert(self.expr(e)?, span),
            (Rule::IfStatement, [c, rest @ ..], [t, else_rest @ ..], [], [])
                if rest.len() <= 1 && else_rest.len() <= 1 =>
            {
                let c = self.expr(c)?;
                let t = self.stmts(t)?;
                let f = match else_rest {
                    [f] => self.stmts(f)?,
                    _ => vec![RawStmt::Core(Stmt {
                        kind: StmtKind::Skip,
                        span,
                    })],
                };
                let (d, fi_span) = match rest {
                    [d] => (Some(self.expr(d)?), span),
                    _ => {
                        let fi_span = self
                            .toks
                            .get(s.end.wrapping_sub(1))
                            .map_or(span, |tok| tok.span);
                        (None, fi_span)
                    }
                };
                RawStmt::If {
                    c,
                    t,
                    f,
                    d,
                    fi_span,
                    span,
                }
            }
            (Rule::CallStatement | Rule::UncallStatement, [], [], [p], []) => {
                let arg_lists = kids(s, Rule::ArgumentList);
                let args = match &arg_lists[..] {
                    [] => Vec::new(),
                    [al] => kids(al, Rule::Place)
                        .into_iter()
                        .map(|place| self.arg_place(place))
                        .collect::<Result<Vec<_>, _>>()?,
                    _ => return Err(self.odd(s)),
                };
                RawStmt::Call {
                    uncall: s.rule == Rule::UncallStatement,
                    proc: self.name(p)?,
                    args,
                    span,
                }
            }
            // an omitted loop part is `loop skip`
            (Rule::LoopStatement, [a, c], [b, r @ ..], [], []) if r.len() <= 1 => RawStmt::Loop {
                a: self.expr(a)?,
                b: self.stmts(b)?,
                r: match r {
                    [r] => self.stmts(r)?,
                    _ => vec![RawStmt::Core(Stmt {
                        kind: StmtKind::Skip,
                        span,
                    })],
                },
                c: self.expr(c)?,
                span,
            },
            _ => return Err(self.odd(s)),
        };
        Ok(vec![raw])
    }
}
