//! The reading of a concrete tree into the AST, with the span of every
//! node.
//!
//! The reading knows the statement productions by name (each is one core
//! form) and the operators through [`Spelled`]; it does not restate the
//! expression levels: an expression production is a list of operands and
//! operators, folded to the left, so the grammar alone fixes precedence and
//! associativity.

use crate::arrays::{self, ArrayAccessKind, ArrayLayout, Param, ParamKind, TopDecl};
use crate::ast::{
    BinOp, Expr, ExprKind, MemOp, Name, Program, ShiftOp, Spelled, Stmt, StmtKind, UpdateOp,
};
use crate::diag::{Code, Diagnostic};
use crate::engine::{Cst, MAX_DEPTH};
use crate::grammar::Rule;
use crate::lexer::{Kind, Token};
use crate::params::{self, Arg, RawProc, RawStmt};
use crate::scoped::{self, Locals};
use crate::span::Span;
use std::cell::{Cell, RefCell};

/// The diagnostic of an expression that chains more than [`MAX_DEPTH`]
/// operators, or of a program that nests deeper (`nesting`).
pub(crate) fn too_deep(span: Span, nesting: bool) -> Diagnostic {
    let message = match nesting {
        true => format!(
            "the program nests more than {MAX_DEPTH} grammar productions deep here; \
             a pair of parentheses takes 9 of them, an `if` or a `from` 3, a `!` 1"
        ),
        false => format!("an expression chains more than {MAX_DEPTH} operators"),
    };
    Diagnostic::new(Code::TooDeep, span, message)
}

/// The reader of one parse.
pub(crate) struct Reader<'a> {
    toks: &'a [Token],
    /// The scopes of the locals ([`crate::scoped`]).
    locals: RefCell<Locals>,
    /// Whether the program declares any `array` (top-level or parameter).
    has_arrays: Cell<bool>,
}

/// An operator node of an expression production.
enum Operator {
    Bin(BinOp),
    Shift(ShiftOp),
    Not,
    Complement,
}

/// The deepest production of a chain of one-child nodes.
fn leaf(n: &Cst) -> &Cst {
    match n.kids.as_slice() {
        [only] => leaf(only),
        _ => n,
    }
}

fn operator(n: &Cst) -> Option<Operator> {
    let r = leaf(n).rule;
    BinOp::from_rule(r)
        .map(Operator::Bin)
        .or(ShiftOp::from_rule(r).map(Operator::Shift))
        .or((r == Rule::Not).then_some(Operator::Not))
        .or((r == Rule::Complement).then_some(Operator::Complement))
}

fn kids(n: &Cst, r: Rule) -> Vec<&Cst> {
    n.kids.iter().filter(|k| k.rule == r).collect()
}

fn proc_has_array_param(p: &Cst) -> bool {
    kids(p, Rule::ParameterList).into_iter().any(|pl| {
        kids(pl, Rule::Parameter)
            .into_iter()
            .any(|param| param.kids.iter().any(|k| k.rule == Rule::ArrayDeclaration))
    })
}

impl<'a> Reader<'a> {
    /// The reader of `toks`.
    pub(crate) fn new(toks: &'a [Token]) -> Self {
        Reader {
            toks,
            locals: RefCell::default(),
            has_arrays: Cell::new(false),
        }
    }

    /// A variable the statement reads, as the tree names it.
    fn read(&self, n: &Cst) -> Result<Name, Diagnostic> {
        Ok(self.locals.borrow_mut().read(self.name(n)?))
    }

    /// A variable the statement writes, as the tree names it.
    fn write(&self, n: &Cst) -> Result<Name, Diagnostic> {
        Ok(self.locals.borrow_mut().write(self.name(n)?))
    }

    /// The span of the tokens of `n`.
    fn span(&self, n: &Cst) -> Span {
        let first = self.toks.get(n.start).map(|t| t.span);
        let last = self.toks.get(n.end.wrapping_sub(1)).map(|t| t.span);
        match (first, last) {
            (Some(a), Some(b)) if n.end > n.start => a.to(b),
            (Some(a), _) => Span::point(a.start),
            _ => Span::default(),
        }
    }

    fn odd(&self, n: &Cst) -> Diagnostic {
        Diagnostic::new(
            Code::Syntax,
            self.span(n),
            format!("the parser does not know this shape of {}", n.rule.name()),
        )
    }

    fn name(&self, n: &Cst) -> Result<Name, Diagnostic> {
        let n = leaf(n);
        match self.toks.get(n.start) {
            Some(t) if n.rule == Rule::Identifier && t.kind == Kind::Identifier => Ok(Name {
                text: t.text.clone(),
                span: t.span,
            }),
            _ => Err(self.odd(n)),
        }
    }

    fn number(&self, n: &Cst) -> Result<u32, Diagnostic> {
        match self.toks.get(n.start).map(|t| t.kind) {
            Some(Kind::Number(v)) if n.rule == Rule::Number => Ok(v),
            _ => Err(self.odd(n)),
        }
    }

    /// A variable passed as a `call` or `uncall` argument.
    fn arg(&self, n: &Cst) -> Result<Arg, Diagnostic> {
        Ok(self.locals.borrow_mut().arg(self.name(n)?))
    }

    /// The program of `n`, or every diagnostic of its reading.
    pub(crate) fn program(&self, n: &Cst) -> Result<Program, Vec<Diagnostic>> {
        let mut decl_errors = Vec::new();
        let (mut vars, layout, raw_procs, span) =
            self.unscoped(n, &mut decl_errors).map_err(|d| vec![d])?;
        let (slots, mut errors) = self.locals.take().finish();
        errors.extend(decl_errors);
        let expanded = params::expand(&vars, &slots, &layout, raw_procs, &mut errors);
        if !errors.is_empty() {
            errors.sort_by_key(|d| d.span.start);
            return Err(errors);
        }
        vars.extend(slots);
        Ok(Program {
            vars,
            procs: expanded.unwrap_or_default(),
            span,
        })
    }

    fn array_decl(&self, n: &Cst) -> Result<(Name, u32, Span), Diagnostic> {
        match (&kids(n, Rule::Identifier)[..], &kids(n, Rule::Number)[..]) {
            ([name], [num]) => Ok((self.name(name)?, self.number(num)?, self.span(num))),
            _ => Err(self.odd(n)),
        }
    }

    fn array_element(&self, n: &Cst) -> Result<(Name, Expr), Diagnostic> {
        match (
            &kids(n, Rule::Identifier)[..],
            &kids(n, Rule::Expression)[..],
        ) {
            ([a], [e]) => {
                let array = self.locals.borrow_mut().array(self.name(a)?);
                Ok((array, self.expr(e)?))
            }
            _ => Err(self.odd(n)),
        }
    }

    fn param(&self, n: &Cst) -> Result<Param, Diagnostic> {
        let [child] = n.kids.as_slice() else {
            return Err(self.odd(n));
        };
        match child.rule {
            Rule::ArrayDeclaration => {
                let (name, len, size_span) = self.array_decl(child)?;
                Ok(Param {
                    name,
                    kind: ParamKind::Array { len, size_span },
                })
            }
            Rule::Identifier => Ok(Param {
                name: self.name(child)?,
                kind: ParamKind::Scalar,
            }),
            _ => Err(self.odd(child)),
        }
    }

    fn unscoped(
        &self,
        n: &Cst,
        decl_errors: &mut Vec<Diagnostic>,
    ) -> Result<(Vec<Name>, ArrayLayout, Vec<RawProc>, Span), Diagnostic> {
        let mut decls = Vec::new();
        for d in kids(n, Rule::Declaration) {
            let [child] = d.kids.as_slice() else {
                return Err(self.odd(d));
            };
            match child.rule {
                Rule::VariableDeclaration => decls.push(TopDecl::Scalar(self.name(child)?)),
                Rule::ArrayDeclaration => {
                    let (name, len, size_span) = self.array_decl(child)?;
                    decls.push(TopDecl::Array {
                        name,
                        len,
                        size_span,
                    });
                }
                _ => return Err(self.odd(child)),
            }
        }
        let (vars, layout) = arrays::build_layout(&decls, decl_errors);
        let proc_csts = kids(n, Rule::Procedure);
        self.has_arrays
            .set(!layout.arrays.is_empty() || proc_csts.iter().any(|p| proc_has_array_param(p)));
        self.locals.replace(Locals::new(&vars, &layout.arrays));
        let procs = proc_csts
            .into_iter()
            .map(|p| {
                let param_lists = kids(p, Rule::ParameterList);
                let (params, params_span) = match &param_lists[..] {
                    [] => (Vec::new(), None),
                    [pl] => (
                        kids(pl, Rule::Parameter)
                            .into_iter()
                            .map(|param| self.param(param))
                            .collect::<Result<Vec<_>, _>>()?,
                        Some(self.span(pl)),
                    ),
                    _ => return Err(self.odd(p)),
                };
                match (
                    &kids(p, Rule::Identifier)[..],
                    &kids(p, Rule::Statements)[..],
                ) {
                    ([name], [body]) => {
                        let name = self.name(name)?;
                        self.locals.borrow_mut().open_params(&params);
                        let body = self.stmts(body)?;
                        self.locals.borrow_mut().close_params();
                        Ok(RawProc {
                            name,
                            params,
                            params_span,
                            body,
                            span: self.span(p),
                        })
                    }
                    _ => Err(self.odd(p)),
                }
            })
            .collect::<Result<_, _>>()?;
        Ok((vars, layout, procs, self.span(n)))
    }

    fn stmts(&self, n: &Cst) -> Result<Vec<RawStmt>, Diagnostic> {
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
        let numbers = kids(s, Rule::Number);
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
                let [lo, hi] = numbers[..] else {
                    return Err(self.odd(s));
                };
                let bounds = self.span(lo).to(self.span(hi));
                let (lo, hi) = (self.number(lo)?, self.number(hi)?);
                self.locals.borrow_mut().bounds(lo, hi, bounds);
                let slot = self.locals.borrow_mut().open(&self.name(i)?, true);
                let b = self.stmts(b)?;
                self.locals.borrow_mut().close();
                scoped::for_loop(&slot, lo, hi, b, bounds, span)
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
        let raw = match (s.rule, &exprs[..], &bodies[..], &names[..]) {
            (Rule::SkipStatement, [], [], []) => RawStmt::Core(Stmt {
                kind: StmtKind::Skip,
                span,
            }),
            (Rule::Update, [e], [], [x]) => {
                let op = kids(s, Rule::UpdateOperator)
                    .first()
                    .and_then(|o| UpdateOp::from_rule(leaf(o).rule))
                    .ok_or_else(|| self.odd(s))?;
                RawStmt::Core(Stmt {
                    kind: StmtKind::Update {
                        op,
                        x: self.write(x)?,
                        e: self.expr(e)?,
                    },
                    span,
                })
            }
            (Rule::Swap, [], [], [x, y]) => RawStmt::Core(Stmt {
                kind: StmtKind::Swap(self.write(x)?, self.write(y)?),
                span,
            }),
            (Rule::MemoryExchange | Rule::MemoryXor, [], [], [x]) => {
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
                        x: self.write(x)?,
                        e: self.expr(e)?,
                    },
                    span,
                })
            }
            (Rule::ArrayExchange | Rule::ArrayXor, [], [], [x]) => {
                let [el] = kids(s, Rule::ArrayElement)[..] else {
                    return Err(self.odd(s));
                };
                let x = self.write(x)?;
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
            (Rule::ArrayUpdate, [rhs], [], []) => {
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
            (Rule::ParkStatement | Rule::WakeStatement, [], [], [x]) => {
                let z = [Rule::ParkOperator, Rule::WakeOperator]
                    .iter()
                    .flat_map(|r| kids(s, *r))
                    .any(|o| matches!(leaf(o).rule, Rule::ParkZero | Rule::WakeZero));
                let x = self.write(x)?;
                let kind = match s.rule {
                    Rule::ParkStatement => StmtKind::Park { z, x },
                    _ => StmtKind::Wake { z, x },
                };
                RawStmt::Core(Stmt { kind, span })
            }
            (Rule::BurnStatement, [], [], [x]) => RawStmt::Core(Stmt {
                kind: StmtKind::Burn(self.write(x)?),
                span,
            }),
            (Rule::IfStatement, [c, d], [t, f], []) => RawStmt::If {
                c: self.expr(c)?,
                t: self.stmts(t)?,
                f: self.stmts(f)?,
                d: self.expr(d)?,
                span,
            },
            (Rule::CallStatement | Rule::UncallStatement, [], [], [p]) => {
                let arg_lists = kids(s, Rule::ArgumentList);
                let args = match &arg_lists[..] {
                    [] => Vec::new(),
                    [al] => kids(al, Rule::Identifier)
                        .into_iter()
                        .map(|id| self.arg(id))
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
            (Rule::LoopStatement, [a, c], [b, r], []) => RawStmt::Loop {
                a: self.expr(a)?,
                b: self.stmts(b)?,
                r: self.stmts(r)?,
                c: self.expr(c)?,
                span,
            },
            _ => return Err(self.odd(s)),
        };
        Ok(vec![raw])
    }

    /// An expression production: a number, an identifier, or operands and
    /// operators (punctuation, a production whose body is a terminal that
    /// is no operator, is skipped).
    fn expr(&self, n: &Cst) -> Result<Expr, Diagnostic> {
        self.expr_depth(n).map(|(e, _)| e)
    }

    /// The expression of `n` and the depth of its tree. A chain of
    /// left-grouped operators nests one level per operator, so a long flat
    /// chain is refused here at [`MAX_DEPTH`], as the engine refuses deep
    /// nesting: every pass walks expressions recursively.
    fn expr_depth(&self, n: &Cst) -> Result<(Expr, usize), Diagnostic> {
        let span = self.span(n);
        let at = |kind| Expr { kind, span };
        match n.rule {
            Rule::Number => return Ok((at(ExprKind::Lit(self.number(n)?)), 1)),
            Rule::Identifier => return Ok((at(ExprKind::Var(self.read(n)?)), 1)),
            _ => {}
        }
        let parts: Vec<&Cst> = n
            .kids
            .iter()
            .filter(|k| operator(k).is_some() || k.rule.terminal().is_none())
            .collect();
        let Some((first, rest)) = parts.split_first() else {
            return Err(self.odd(n));
        };
        match (operator(first), rest) {
            (Some(Operator::Not), [a]) => {
                let (a, d) = self.expr_depth(a)?;
                return Ok((at(ExprKind::Not(Box::new(a))), d + 1));
            }
            // ~a: a ^ 0xFFFFFFFF, the literal at the `~`
            (Some(Operator::Complement), [a]) => {
                let (a, d) = self.expr_depth(a)?;
                let ones = Expr {
                    kind: ExprKind::Lit(u32::MAX),
                    span: self.span(first),
                };
                let kind = ExprKind::Bin(BinOp::Xor, Box::new(a), Box::new(ones));
                return Ok((at(kind), d + 1));
            }
            _ => {}
        }
        let (mut acc, mut depth) = self.expr_depth(first)?;
        if rest.is_empty() {
            // one operand: the expression of `n` itself, with the
            // parentheses `n` writes around it
            acc.span = span;
            return Ok((acc, depth));
        }
        for pair in rest.chunks(2) {
            let [op, rhs] = pair else {
                return Err(self.odd(n));
            };
            let span = acc.span.to(self.span(rhs));
            let kind = match operator(op) {
                Some(Operator::Bin(b)) => {
                    let (r, d) = self.expr_depth(rhs)?;
                    depth = depth.max(d);
                    ExprKind::Bin(b, Box::new(acc), Box::new(r))
                }
                Some(Operator::Shift(s)) => {
                    ExprKind::Shift(s, Box::new(acc), self.number(leaf(rhs))?)
                }
                _ => return Err(self.odd(op)),
            };
            acc = Expr { kind, span };
            depth += 1;
            if depth > MAX_DEPTH {
                return Err(too_deep(self.span(op), false));
            }
        }
        Ok((acc, depth))
    }
}
