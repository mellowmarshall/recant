//! The parser: runs the syntactic productions of the grammar over the
//! tokens, then reads the concrete tree into the AST.
//!
//! The reading knows the statement productions by name (each is one core
//! form) and the operators through [`Spelled`]; it does not restate the
//! expression levels: an expression production is a list of operands and
//! operators, folded to the left, so the grammar alone fixes precedence and
//! associativity.

use crate::ast::{BinOp, Expr, Loc, Name, Procedure, Program, ShiftOp, Spelled, Stmt, UpdateOp};
use crate::diag::{Code, Diagnostic, Pos};
use crate::engine::{self, Cst, Expected, MAX_DEPTH, Special, Stream};
use crate::grammar::Rule;
use crate::lexer::{Kind, Token, lex};

struct Tokens<'a> {
    toks: &'a [Token],
}

impl Stream for Tokens<'_> {
    fn size(&self) -> usize {
        self.toks.len()
    }

    fn terminal(&self, i: usize, t: &str) -> Option<usize> {
        let k = self.toks.get(i)?;
        (k.kind == Kind::Terminal && k.text == t).then_some(i + 1)
    }

    fn class(&self, i: usize, r: Rule) -> Option<bool> {
        let want = |k: &Kind| match r {
            Rule::Identifier => Some(*k == Kind::Identifier),
            Rule::Number => Some(matches!(k, Kind::Number(_))),
            _ => None,
        };
        match self.toks.get(i) {
            Some(t) => want(&t.kind),
            None => want(&Kind::Terminal).map(|_| false),
        }
    }

    fn special(&self, _: usize, _: Special) -> Option<usize> {
        None
    }

    fn is_keyword(&self, _: usize, _: usize) -> bool {
        false
    }
}

/// Parse a program (syntax only: names are not resolved). A lexical error
/// is reported only if the tokens before it parse as the start of a
/// program; otherwise the earlier syntax error is.
///
/// The parse runs on a thread of its own with a stack of [`PARSE_STACK`]
/// bytes, so the depth limit ([`MAX_DEPTH`]) does not depend on the
/// caller's stack.
pub fn parse(src: &str) -> Result<Program, Diagnostic> {
    std::thread::scope(|s| {
        match std::thread::Builder::new()
            .stack_size(PARSE_STACK)
            .spawn_scoped(s, || parse_here(src))
        {
            Ok(h) => h.join().unwrap_or_else(|e| std::panic::resume_unwind(e)),
            Err(_) => parse_here(src),
        }
    })
}

/// The stack of the parse thread: room for [`MAX_DEPTH`] nested
/// productions in a debug build, with a wide margin.
pub const PARSE_STACK: usize = 64 << 20;

fn parse_here(src: &str) -> Result<Program, Diagnostic> {
    let lexed = lex(src);
    let toks = &lexed.tokens;
    let input = Tokens { toks };
    let pos_of = |at: usize| toks.get(at).map_or(lexed.end, |t| t.pos);
    let result = engine::run_all(&input, Rule::Program);
    if let Some(e) = lexed.error {
        // the tokens stop at the error: a failure before that point is a
        // syntax error that comes first
        return Err(match result {
            Err(f) if f.too_deep.is_none() && f.at < toks.len() => syntax(f, toks, lexed.end),
            Err(f) if f.too_deep.is_some_and(|at| at < toks.len()) => {
                too_deep(pos_of(f.too_deep.unwrap_or_default()), Deep::Nesting)
            }
            _ => e,
        });
    }
    let cst = result.map_err(|f| match f.too_deep {
        Some(at) => too_deep(pos_of(at), Deep::Nesting),
        None => syntax(f, toks, lexed.end),
    })?;
    Reader { toks }.program(&cst)
}

/// The diagnostic of a failed parse: what could come at the furthest point
/// reached, and what is there.
fn syntax(f: engine::Failure, toks: &[Token], end: Pos) -> Diagnostic {
    let mut want: Vec<String> = f
        .expected
        .into_iter()
        .map(|e| match e {
            Expected::Term(t) => format!("\"{t}\""),
            Expected::Class(r) => r.name().to_string(),
            Expected::End => String::from("end of input"),
        })
        .collect();
    want.sort();
    let list = match want.len() {
        0 => String::from("nothing"),
        1 => want.remove(0),
        n => {
            let last = want.remove(n - 1);
            format!("{} or {last}", want.join(", "))
        }
    };
    let (pos, found) = match toks.get(f.at) {
        Some(t) => (t.pos, format!("`{}`", t.text)),
        None => (end, String::from("the end of input")),
    };
    Diagnostic::new(pos, Code::Syntax, format!("expected {list}, found {found}"))
}

/// What a `too-deep` diagnostic counts.
enum Deep {
    /// Nested grammar productions (the engine's limit).
    Nesting,
    /// Operators in one left-grouped chain (the reader's limit).
    Chain,
}

fn too_deep(pos: Pos, what: Deep) -> Diagnostic {
    let message = match what {
        Deep::Nesting => format!(
            "the program nests more than {MAX_DEPTH} grammar productions deep here; \
             a pair of parentheses takes 9 of them, an `if` or a `from` 3, a `!` 1"
        ),
        Deep::Chain => format!("an expression chains more than {MAX_DEPTH} operators"),
    };
    Diagnostic::new(pos, Code::TooDeep, message)
}

struct Reader<'a> {
    toks: &'a [Token],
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
    fn pos(&self, n: &Cst) -> Pos {
        self.toks
            .get(n.start)
            .map_or(Pos { line: 1, col: 1 }, |t| t.pos)
    }

    fn odd(&self, n: &Cst) -> Diagnostic {
        Diagnostic::new(
            self.pos(n),
            Code::Syntax,
            format!("the parser does not know this shape of {}", n.rule.name()),
        )
    }

    fn name(&self, n: &Cst) -> Result<Name, Diagnostic> {
        let n = leaf(n);
        match self.toks.get(n.start) {
            Some(t) if n.rule == Rule::Identifier => Ok(Name {
                text: t.text.clone(),
                at: Loc(t.pos),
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

    fn program(&self, n: &Cst) -> Result<Program, Diagnostic> {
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
                    }),
                    _ => Err(self.odd(p)),
                }
            })
            .collect::<Result<_, _>>()?;
        Ok(Program { vars, procs })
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
        Ok(match (s.rule, &exprs[..], &bodies[..], &names[..]) {
            (Rule::SkipStatement, [], [], []) => Stmt::Skip,
            (Rule::Update, [e], [], [x]) => {
                let op = kids(s, Rule::UpdateOperator)
                    .first()
                    .and_then(|o| UpdateOp::from_rule(leaf(o).rule))
                    .ok_or_else(|| self.odd(s))?;
                Stmt::Update {
                    op,
                    x: self.name(x)?,
                    e: self.expr(e)?,
                }
            }
            (Rule::Swap, [], [], [x, y]) => Stmt::Swap(self.name(x)?, self.name(y)?),
            (Rule::IfStatement, [c, d], [t, f], []) => Stmt::If {
                c: self.expr(c)?,
                t: self.stmts(t)?,
                f: self.stmts(f)?,
                d: self.expr(d)?,
            },
            (Rule::CallStatement, [], [], [p]) => Stmt::Call(self.name(p)?),
            (Rule::UncallStatement, [], [], [p]) => Stmt::Uncall(self.name(p)?),
            (Rule::LoopStatement, [a, c], [b, r], []) => Stmt::Loop {
                a: self.expr(a)?,
                b: self.stmts(b)?,
                r: self.stmts(r)?,
                c: self.expr(c)?,
            },
            _ => return Err(self.odd(s)),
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
        match n.rule {
            Rule::Number => return Ok((Expr::Lit(self.number(n)?), 1)),
            Rule::Identifier => return Ok((Expr::Var(self.name(n)?), 1)),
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
            return Ok((Expr::Not(Box::new(a)), d + 1));
        }
        let (mut acc, mut depth) = self.expr_depth(first)?;
        for pair in rest.chunks(2) {
            let [op, rhs] = pair else {
                return Err(self.odd(n));
            };
            acc = match operator(op) {
                Some(Operator::Bin(b)) => {
                    let (r, d) = self.expr_depth(rhs)?;
                    depth = depth.max(d);
                    Expr::Bin(b, Box::new(acc), Box::new(r))
                }
                Some(Operator::Shift(s)) => Expr::Shift(s, Box::new(acc), self.number(leaf(rhs))?),
                _ => return Err(self.odd(op)),
            };
            depth += 1;
            if depth > MAX_DEPTH {
                return Err(too_deep(self.pos(op), Deep::Chain));
            }
        }
        Ok((acc, depth))
    }
}
