//! The lowering of a checked program to core.bend terms: the procedure table
//! (a `Procs` term) and `main` (a `Stmt` term), written in core.bend's own
//! syntax so the text can be pasted into a Bend file that imports core.bend.
//!
//! A body `s1; s2; ...; sn` is the right-nested `SSeq{s1, SSeq{s2, ...}}`
//! (one statement is itself), names become indices in declaration order,
//! and `x <=> y` is core.bend's derived form `swap(x, y)`.

use crate::ast::{BinOp, Expr, ExprKind, MemOp, Program, ShiftOp, Stmt, StmtKind, UpdateOp};
use crate::check::{MAIN, Scope, check};
use crate::diag::{Code, Diagnostic};

/// A program as core.bend terms.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoreTerms {
    /// The procedure table, `PCon{..., PNil{}}`, without `main`.
    pub procs: String,
    /// `main`'s body as a `Stmt`.
    pub prog: String,
    /// The number of variables of the store.
    pub vars: usize,
}

/// Check `p` and write it as core terms.
pub fn lower(p: &Program) -> Result<CoreTerms, Vec<Diagnostic>> {
    let scope = check(p)?;
    let scope = Terms(&scope);
    let mut procs = String::new();
    let mut close = String::new();
    let mut prog = String::new();
    for q in &p.procs {
        if q.name.text == MAIN {
            prog = scope.seq(&q.body).map_err(|d| vec![d])?;
        } else {
            procs += &format!("PCon{{{}, ", scope.seq(&q.body).map_err(|d| vec![d])?);
            close += "}";
        }
    }
    Ok(CoreTerms {
        procs: format!("{procs}PNil{{}}{close}"),
        prog,
        vars: p.vars.len(),
    })
}

/// A park mode as a core `Bool` term.
fn flag(z: bool) -> &'static str {
    match z {
        true => "True{}",
        false => "False{}",
    }
}

/// The scope, as the writer of core terms.
struct Terms<'s, 'a>(&'s Scope<'a>);

impl Terms<'_, '_> {
    fn var(&self, x: &str) -> String {
        format!("{}n", self.0.vars.get(x).copied().unwrap_or_default())
    }

    /// `SSeq{s1, SSeq{s2, ...}}`, built from the right with a loop, so a
    /// long body does not nest the recursion.
    fn seq(&self, body: &[Stmt]) -> Result<String, Diagnostic> {
        let Some((last, init)) = body.split_last() else {
            return Ok(String::from("SSkip{}"));
        };
        let mut head = String::new();
        for s in init {
            head += &format!("SSeq{{{}, ", self.stmt(s)?);
        }
        Ok(head + &self.stmt(last)? + &"}".repeat(init.len()))
    }

    fn stmt(&self, s: &Stmt) -> Result<String, Diagnostic> {
        Ok(match &s.kind {
            StmtKind::Skip => String::from("SSkip{}"),
            StmtKind::Update { op, x, e } => {
                let op = match op {
                    UpdateOp::Add => "OAdd",
                    UpdateOp::Sub => "OSub",
                    UpdateOp::Xor => "OXor",
                    UpdateOp::Rotl => "ORotl",
                    UpdateOp::Rotr => "ORotr",
                };
                format!("SUpd{{{op}{{}}, {}, {}}}", self.var(&x.text), self.expr(e)?)
            }
            StmtKind::Swap(x, y) => format!("swap({}, {})", self.var(&x.text), self.var(&y.text)),
            StmtKind::Mem { op, x, e } => {
                let c = match op {
                    MemOp::Exch => "SExch",
                    MemOp::Xor => "SMxor",
                };
                format!("{c}{{{}, {}}}", self.var(&x.text), self.expr(e)?)
            }
            StmtKind::Park { z, x } => format!("SPark{{{}, {}}}", flag(*z), self.var(&x.text)),
            StmtKind::Wake { z, x } => format!("SWake{{{}, {}}}", flag(*z), self.var(&x.text)),
            StmtKind::Burn(x) => format!("SBurn{{{}}}", self.var(&x.text)),
            StmtKind::InExch(_) | StmtKind::InEnd(_) | StmtKind::OutCommit(_) => {
                return Err(Diagnostic::new(
                    Code::Syntax,
                    s.span,
                    "the core.bend target does not support I/O horizons",
                ));
            }
            StmtKind::If { c, t, f, d } => format!(
                "SIf{{{}, {}, {}, {}}}",
                self.expr(c)?,
                self.seq(t)?,
                self.seq(f)?,
                self.expr(d)?
            ),
            StmtKind::Call(p) => format!("SCall{{{}}}", self.proc(&p.text)),
            StmtKind::Uncall(p) => format!("SUncall{{{}}}", self.proc(&p.text)),
            StmtKind::Loop { a, b, r, c } => format!(
                "SLoop{{{}, {}, {}, {}}}",
                self.expr(a)?,
                self.seq(b)?,
                self.seq(r)?,
                self.expr(c)?
            ),
        })
    }

    fn proc(&self, p: &str) -> String {
        format!("{}n", self.0.procs.get(p).copied().unwrap_or_default())
    }

    fn expr(&self, e: &Expr) -> Result<String, Diagnostic> {
        Ok(match &e.kind {
            ExprKind::Lit(v) => format!("ELit{{lit({v})}}"),
            ExprKind::Var(x) => format!("EVar{{{}}}", self.var(&x.text)),
            ExprKind::Bin(op, a, b) => {
                let c = match op {
                    BinOp::Add => "EAdd",
                    BinOp::Sub => "ESub",
                    BinOp::Xor => "EXor",
                    BinOp::And => "EAnd",
                    BinOp::Or => "EOr",
                    BinOp::Eq => "EEq",
                    BinOp::Lt => "ELt",
                    BinOp::Mul => "EMul",
                    BinOp::Shl => "EShlw",
                    BinOp::Shr => "EShrw",
                    BinOp::Sar => "ESarw",
                    _ => {
                        return Err(Diagnostic::new(
                            Code::Syntax,
                            e.span,
                            "the core.bend target does not support this word operator",
                        ));
                    }
                };
                format!("{c}{{{}, {}}}", self.expr(a)?, self.expr(b)?)
            }
            ExprKind::Not(a) => format!("ENot{{{}}}", self.expr(a)?),
            ExprKind::Shift(op, a, k) => {
                let c = match op {
                    ShiftOp::Left => "EShl",
                    ShiftOp::Right => "EShr",
                };
                format!("{c}{{{}, {k}n}}", self.expr(a)?)
            }
            ExprKind::Wide(..) => {
                return Err(Diagnostic::new(
                    Code::Syntax,
                    e.span,
                    "the core.bend target does not support 64-bit lane operations",
                ));
            }
        })
    }
}
