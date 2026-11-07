//! The reading of a concrete tree into the AST, with the span of every
//! node.
//!
//! The reading knows the statement productions by name (each is one core
//! form) and the operators through [`Spelled`]; it does not restate the
//! expression levels: an expression production is a list of operands and
//! operators, folded to the left, so the grammar alone fixes precedence and
//! associativity.

use crate::ast::{
    BinOp, Expr, ExprKind, MemOp, Name, Procedure, Program, ShiftOp, Spelled, Stmt, StmtKind,
    UpdateOp,
};
use crate::diag::{Code, Diagnostic};
use crate::engine::{Cst, MAX_DEPTH};
use crate::grammar::Rule;
use crate::lexer::{Kind, Token};
use crate::span::Span;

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
    pub(crate) toks: &'a [Token],
}

/// An operator node of an expression production.
enum Operator {
    Bin(BinOp),
    Shift(ShiftOp),
    Not,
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
}

fn kids(n: &Cst, r: Rule) -> Vec<&Cst> {
    n.kids.iter().filter(|k| k.rule == r).collect()
}

impl Reader<'_> {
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

    pub(crate) fn program(&self, n: &Cst) -> Result<Program, Diagnostic> {
        let vars = kids(n, Rule::VariableDeclaration)
            .into_iter()
            .map(|v| self.name(v))
            .collect::<Result<_, _>>()?;
        let procs = kids(n, Rule::Procedure)
            .into_iter()
            .map(|p| {
                match (
                    &kids(p, Rule::Identifier)[..],
                    &kids(p, Rule::Statements)[..],
                ) {
                    ([name], [body]) => Ok(Procedure {
                        name: self.name(name)?,
                        body: self.stmts(body)?,
                        span: self.span(p),
                    }),
                    _ => Err(self.odd(p)),
                }
            })
            .collect::<Result<_, _>>()?;
        Ok(Program {
            vars,
            procs,
            span: self.span(n),
        })
    }

    fn stmts(&self, n: &Cst) -> Result<Vec<Stmt>, Diagnostic> {
        kids(n, Rule::Statement)
            .into_iter()
            .map(|s| self.stmt(s))
            .collect()
    }

    fn stmt(&self, n: &Cst) -> Result<Stmt, Diagnostic> {
        let [s] = n.kids.as_slice() else {
            return Err(self.odd(n));
        };
        let exprs = kids(s, Rule::Expression);
        let bodies = kids(s, Rule::Statements);
        let names = kids(s, Rule::Identifier);
        let kind = match (s.rule, &exprs[..], &bodies[..], &names[..]) {
            (Rule::SkipStatement, [], [], []) => StmtKind::Skip,
            (Rule::Update, [e], [], [x]) => {
                let op = kids(s, Rule::UpdateOperator)
                    .first()
                    .and_then(|o| UpdateOp::from_rule(leaf(o).rule))
                    .ok_or_else(|| self.odd(s))?;
                StmtKind::Update {
                    op,
                    x: self.name(x)?,
                    e: self.expr(e)?,
                }
            }
            (Rule::Swap, [], [], [x, y]) => StmtKind::Swap(self.name(x)?, self.name(y)?),
            (Rule::MemoryExchange | Rule::MemoryXor, [], [], [x]) => {
                let word = kids(s, Rule::MemoryWord);
                let [w] = word.as_slice() else {
                    return Err(self.odd(s));
                };
                let [e] = kids(w, Rule::Expression)[..] else {
                    return Err(self.odd(w));
                };
                StmtKind::Mem {
                    op: match s.rule {
                        Rule::MemoryExchange => MemOp::Exch,
                        _ => MemOp::Xor,
                    },
                    x: self.name(x)?,
                    e: self.expr(e)?,
                }
            }
            (Rule::ParkStatement | Rule::WakeStatement, [], [], [x]) => {
                let z = [Rule::ParkOperator, Rule::WakeOperator]
                    .iter()
                    .flat_map(|r| kids(s, *r))
                    .any(|o| matches!(leaf(o).rule, Rule::ParkZero | Rule::WakeZero));
                let x = self.name(x)?;
                match s.rule {
                    Rule::ParkStatement => StmtKind::Park { z, x },
                    _ => StmtKind::Wake { z, x },
                }
            }
            (Rule::BurnStatement, [], [], [x]) => StmtKind::Burn(self.name(x)?),
            (Rule::IfStatement, [c, d], [t, f], []) => StmtKind::If {
                c: self.expr(c)?,
                t: self.stmts(t)?,
                f: self.stmts(f)?,
                d: self.expr(d)?,
            },
            (Rule::CallStatement, [], [], [p]) => StmtKind::Call(self.name(p)?),
            (Rule::UncallStatement, [], [], [p]) => StmtKind::Uncall(self.name(p)?),
            (Rule::LoopStatement, [a, c], [b, r], []) => StmtKind::Loop {
                a: self.expr(a)?,
                b: self.stmts(b)?,
                r: self.stmts(r)?,
                c: self.expr(c)?,
            },
            _ => return Err(self.odd(s)),
        };
        Ok(Stmt {
            kind,
            span: self.span(n),
        })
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
            Rule::Identifier => return Ok((at(ExprKind::Var(self.name(n)?)), 1)),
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
        if let (Some(Operator::Not), [a]) = (operator(first), rest) {
            let (a, d) = self.expr_depth(a)?;
            return Ok((at(ExprKind::Not(Box::new(a))), d + 1));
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
