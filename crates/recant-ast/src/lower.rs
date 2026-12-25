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
use std::fmt::Write;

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
    let mut close = 0usize;
    let mut prog = String::new();
    for q in &p.procs {
        if q.name.text == MAIN {
            prog.clear();
            scope.seq(&q.body, &mut prog).map_err(|d| vec![d])?;
        } else {
            procs.push_str("PCon{");
            scope.seq(&q.body, &mut procs).map_err(|d| vec![d])?;
            procs.push_str(", ");
            close += 1;
        }
    }
    procs.reserve(6 + close);
    procs.push_str("PNil{}");
    for _ in 0..close {
        procs.push('}');
    }
    Ok(CoreTerms {
        procs,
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
    fn var(&self, x: &str, out: &mut String) {
        let i = self.0.vars.get(x).copied().unwrap_or_default();
        let _ = write!(out, "{i}n");
    }

    /// `SSeq{s1, SSeq{s2, ...}}`, built from the right with a loop, so a
    /// long body does not nest the recursion.
    fn seq(&self, body: &[Stmt], out: &mut String) -> Result<(), Diagnostic> {
        let Some((last, init)) = body.split_last() else {
            out.push_str("SSkip{}");
            return Ok(());
        };
        for s in init {
            out.push_str("SSeq{");
            self.stmt(s, out)?;
            out.push_str(", ");
        }
        self.stmt(last, out)?;
        out.reserve(init.len());
        for _ in 0..init.len() {
            out.push('}');
        }
        Ok(())
    }

    fn stmt(&self, s: &Stmt, out: &mut String) -> Result<(), Diagnostic> {
        match &s.kind {
            StmtKind::Skip => out.push_str("SSkip{}"),
            StmtKind::Update { op, x, e } => {
                let op = match op {
                    UpdateOp::Add => "OAdd",
                    UpdateOp::Sub => "OSub",
                    UpdateOp::Xor => "OXor",
                    UpdateOp::Rotl => "ORotl",
                    UpdateOp::Rotr => "ORotr",
                };
                out.push_str("SUpd{");
                out.push_str(op);
                out.push_str("{}, ");
                self.var(&x.text, out);
                out.push_str(", ");
                self.expr(e, out)?;
                out.push('}');
            }
            StmtKind::Swap(x, y) => {
                out.push_str("swap(");
                self.var(&x.text, out);
                out.push_str(", ");
                self.var(&y.text, out);
                out.push(')');
            }
            StmtKind::Mem { op, x, e } => {
                let c = match op {
                    MemOp::Exch => "SExch",
                    MemOp::Xor => "SMxor",
                };
                out.push_str(c);
                out.push('{');
                self.var(&x.text, out);
                out.push_str(", ");
                self.expr(e, out)?;
                out.push('}');
            }
            StmtKind::Park { z, x } => {
                out.push_str("SPark{");
                out.push_str(flag(*z));
                out.push_str(", ");
                self.var(&x.text, out);
                out.push('}');
            }
            StmtKind::Wake { z, x } => {
                out.push_str("SWake{");
                out.push_str(flag(*z));
                out.push_str(", ");
                self.var(&x.text, out);
                out.push('}');
            }
            StmtKind::Burn(x) => {
                out.push_str("SBurn{");
                self.var(&x.text, out);
                out.push('}');
            }
            StmtKind::InExch(_) | StmtKind::InEnd(_) | StmtKind::OutCommit(_) => {
                return Err(Diagnostic::new(
                    Code::Syntax,
                    s.span,
                    "the core.bend target does not support I/O horizons",
                ));
            }
            StmtKind::If { c, t, f, d } => {
                out.push_str("SIf{");
                self.expr(c, out)?;
                out.push_str(", ");
                self.seq(t, out)?;
                out.push_str(", ");
                self.seq(f, out)?;
                out.push_str(", ");
                self.expr(d, out)?;
                out.push('}');
            }
            StmtKind::Call(p) => {
                out.push_str("SCall{");
                self.proc(&p.text, out);
                out.push('}');
            }
            StmtKind::Uncall(p) => {
                out.push_str("SUncall{");
                self.proc(&p.text, out);
                out.push('}');
            }
            StmtKind::Loop { a, b, r, c } => {
                out.push_str("SLoop{");
                self.expr(a, out)?;
                out.push_str(", ");
                self.seq(b, out)?;
                out.push_str(", ");
                self.seq(r, out)?;
                out.push_str(", ");
                self.expr(c, out)?;
                out.push('}');
            }
        }
        Ok(())
    }

    fn proc(&self, p: &str, out: &mut String) {
        let i = self.0.procs.get(p).copied().unwrap_or_default();
        let _ = write!(out, "{i}n");
    }

    fn expr(&self, e: &Expr, out: &mut String) -> Result<(), Diagnostic> {
        match &e.kind {
            ExprKind::Lit(v) => {
                let _ = write!(out, "ELit{{lit({v})}}");
            }
            ExprKind::Var(x) => {
                out.push_str("EVar{");
                self.var(&x.text, out);
                out.push('}');
            }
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
                out.push_str(c);
                out.push('{');
                self.expr(a, out)?;
                out.push_str(", ");
                self.expr(b, out)?;
                out.push('}');
            }
            ExprKind::Not(a) => {
                out.push_str("ENot{");
                self.expr(a, out)?;
                out.push('}');
            }
            ExprKind::Shift(op, a, k) => {
                let c = match op {
                    ShiftOp::Left => "EShl",
                    ShiftOp::Right => "EShr",
                };
                out.push_str(c);
                out.push('{');
                self.expr(a, out)?;
                let _ = write!(out, ", {k}n}}");
            }
            ExprKind::Wide(..) => {
                return Err(Diagnostic::new(
                    Code::Syntax,
                    e.span,
                    "the core.bend target does not support 64-bit lane operations",
                ));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::{Lane, Name, Procedure, WideOp};
    use crate::span::Span;

    fn name(text: &str) -> Name {
        Name {
            text: text.to_string(),
            span: Span::default(),
        }
    }

    fn var(text: &str) -> Expr {
        Expr {
            kind: ExprKind::Var(name(text)),
            span: Span::default(),
        }
    }

    fn lit(v: u32) -> Expr {
        Expr {
            kind: ExprKind::Lit(v),
            span: Span::default(),
        }
    }

    fn bin(op: BinOp, a: Expr, b: Expr) -> Expr {
        Expr {
            kind: ExprKind::Bin(op, Box::new(a), Box::new(b)),
            span: Span::default(),
        }
    }

    fn stmt(kind: StmtKind) -> Stmt {
        Stmt {
            kind,
            span: Span::default(),
        }
    }

    fn proc(p: &str, body: Vec<Stmt>) -> Procedure {
        Procedure {
            name: name(p),
            body,
            span: Span::default(),
        }
    }

    fn main_prog(vars: &[&str], body: Vec<Stmt>) -> Program {
        Program {
            vars: vars.iter().map(|v| name(v)).collect(),
            procs: vec![proc(MAIN, body)],
            span: Span::default(),
        }
    }

    #[test]
    fn streaming_lower_matches_exact_corebend_terms() {
        let mem_xor = stmt(StmtKind::Mem {
            op: MemOp::Xor,
            x: name("c"),
            e: var("a"),
        });
        let p = Program {
            vars: vec![name("a"), name("b"), name("c")],
            procs: vec![
                proc("p0", Vec::new()),
                proc(
                    "p1",
                    vec![
                        stmt(StmtKind::Skip),
                        stmt(StmtKind::Burn(name("a"))),
                        stmt(StmtKind::Swap(name("a"), name("b"))),
                    ],
                ),
                proc(
                    MAIN,
                    vec![
                        stmt(StmtKind::Update {
                            op: UpdateOp::Add,
                            x: name("a"),
                            e: bin(BinOp::Add, var("b"), lit(3)),
                        }),
                        stmt(StmtKind::Mem {
                            op: MemOp::Exch,
                            x: name("a"),
                            e: Expr {
                                kind: ExprKind::Not(Box::new(var("b"))),
                                span: Span::default(),
                            },
                        }),
                        stmt(StmtKind::Park {
                            z: true,
                            x: name("a"),
                        }),
                        stmt(StmtKind::Wake {
                            z: false,
                            x: name("a"),
                        }),
                        stmt(StmtKind::If {
                            c: Expr {
                                kind: ExprKind::Shift(ShiftOp::Left, Box::new(var("a")), 2),
                                span: Span::default(),
                            },
                            t: vec![stmt(StmtKind::Call(name("p0")))],
                            f: vec![stmt(StmtKind::Uncall(name("p1")))],
                            d: Expr {
                                kind: ExprKind::Shift(ShiftOp::Right, Box::new(var("a")), 1),
                                span: Span::default(),
                            },
                        }),
                        stmt(StmtKind::Loop {
                            a: bin(BinOp::Eq, var("b"), lit(0)),
                            b: vec![mem_xor],
                            r: Vec::new(),
                            c: bin(BinOp::Lt, var("b"), lit(5)),
                        }),
                    ],
                ),
            ],
            span: Span::default(),
        };
        let got = lower(&p).expect("program lowers");
        assert_eq!(got.vars, 3);
        assert_eq!(
            got.procs,
            "PCon{SSkip{}, PCon{SSeq{SSkip{}, SSeq{SBurn{0n}, swap(0n, 1n)}}, PNil{}}}"
        );
        let want = concat!(
            "SSeq{SUpd{OAdd{}, 0n, EAdd{EVar{1n}, ELit{lit(3)}}}, ",
            "SSeq{SExch{0n, ENot{EVar{1n}}}, ",
            "SSeq{SPark{True{}, 0n}, ",
            "SSeq{SWake{False{}, 0n}, ",
            "SSeq{SIf{EShl{EVar{0n}, 2n}, SCall{0n}, SUncall{1n}, EShr{EVar{0n}, 1n}}, ",
            "SLoop{EEq{EVar{1n}, ELit{lit(0)}}, SMxor{2n, EVar{0n}}, ",
            "SSkip{}, ELt{EVar{1n}, ELit{lit(5)}}}}}}}}"
        );
        assert_eq!(got.prog, want);
    }

    #[test]
    fn streaming_lower_covers_ops_empty_body_and_refusals() {
        let got = lower(&main_prog(&[], Vec::new())).expect("empty main lowers");
        assert_eq!(got.procs, "PNil{}");
        assert_eq!(got.prog, "SSkip{}");

        for (op, tag) in [
            (UpdateOp::Add, "OAdd"),
            (UpdateOp::Sub, "OSub"),
            (UpdateOp::Xor, "OXor"),
            (UpdateOp::Rotl, "ORotl"),
            (UpdateOp::Rotr, "ORotr"),
        ] {
            let s = stmt(StmtKind::Update {
                op,
                x: name("x"),
                e: var("y"),
            });
            let got = lower(&main_prog(&["x", "y"], vec![s])).expect("update lowers");
            assert_eq!(got.prog, format!("SUpd{{{tag}{{}}, 0n, EVar{{1n}}}}"));
        }

        for (op, tag) in [
            (BinOp::Add, "EAdd"),
            (BinOp::Sub, "ESub"),
            (BinOp::Xor, "EXor"),
            (BinOp::And, "EAnd"),
            (BinOp::Or, "EOr"),
            (BinOp::Eq, "EEq"),
            (BinOp::Lt, "ELt"),
            (BinOp::Mul, "EMul"),
            (BinOp::Shl, "EShlw"),
            (BinOp::Shr, "EShrw"),
            (BinOp::Sar, "ESarw"),
        ] {
            let s = stmt(StmtKind::Update {
                op: UpdateOp::Xor,
                x: name("z"),
                e: bin(op, var("x"), var("y")),
            });
            let got = lower(&main_prog(&["x", "y", "z"], vec![s])).expect("binop lowers");
            assert_eq!(
                got.prog,
                format!("SUpd{{OXor{{}}, 2n, {tag}{{EVar{{0n}}, EVar{{1n}}}}}}")
            );
        }

        let wide_expr = Expr {
            kind: ExprKind::Wide(
                Lane {
                    op: WideOp::Div,
                    hi: false,
                },
                Box::new([var("b"), lit(0), lit(1), lit(0)]),
            ),
            span: Span::default(),
        };
        let s = stmt(StmtKind::Update {
            op: UpdateOp::Xor,
            x: name("a"),
            e: wide_expr,
        });
        let err = lower(&main_prog(&["a", "b"], vec![s])).unwrap_err();
        assert_eq!(err[0].code, Code::Syntax);
        assert_eq!(
            err[0].message,
            "the core.bend target does not support 64-bit lane operations"
        );
    }
}
