//! The static check of a program: names resolve, and every procedure body
//! and `main` pass core.bend's `wf(n, np, c)` (rule R-WF) for the store of
//! the declared variables and the table of the other procedures. Each wf
//! condition is one diagnostic code:
//!
//! - `x op= e`: `x` is declared (`lt(x, n)`), every variable `e` reads is
//!   declared (`vars_in(n, e)`), and `x` does not occur in `e`
//!   (`occurs(x, e)` is false);
//! - `x <=> y`: the same for its three updates, so `x` and `y` differ;
//! - `if` and `from`: their two expressions read declared variables and
//!   their two bodies are wf;
//! - `call p`, `uncall p`: `p` is in the table (`lt(p, np)`).

use crate::ast::{Expr, Name, Program, Stmt};
use crate::diag::{Code, Diagnostic, Pos};
use std::collections::HashMap;

/// The name of the procedure that is the program.
pub const MAIN: &str = "main";

/// The resolved names of a program: variable and procedure indices.
pub struct Scope<'a> {
    /// Variable name to store index.
    pub vars: HashMap<&'a str, usize>,
    /// Procedure name to table index (`main` is not in the table).
    pub procs: HashMap<&'a str, usize>,
}

/// Check `p`; on success, its scope.
pub fn check(p: &Program) -> Result<Scope<'_>, Vec<Diagnostic>> {
    let mut out = Vec::new();
    let mut vars = HashMap::new();
    for v in &p.vars {
        if vars.insert(v.text.as_str(), vars.len()).is_some() {
            out.push(Diagnostic::new(
                v.at.0,
                Code::Duplicate,
                format!("variable `{}` is declared twice", v.text),
            ));
        }
    }
    let mut procs = HashMap::new();
    let mut main = None;
    for q in &p.procs {
        let taken = q.name.text == MAIN && main.replace(&q.name).is_some()
            || q.name.text != MAIN && procs.insert(q.name.text.as_str(), procs.len()).is_some();
        if taken {
            out.push(Diagnostic::new(
                q.name.at.0,
                Code::Duplicate,
                format!("procedure `{}` is declared twice", q.name.text),
            ));
        }
    }
    if main.is_none() {
        out.push(Diagnostic::new(
            Pos { line: 1, col: 1 },
            Code::NoMain,
            format!("no procedure `{MAIN}`: the program is the procedure named `{MAIN}`"),
        ));
    }
    let scope = Scope { vars, procs };
    for q in &p.procs {
        scope.stmts(&q.body, &mut out);
    }
    if out.is_empty() { Ok(scope) } else { Err(out) }
}

impl Scope<'_> {
    fn var(&self, x: &Name, out: &mut Vec<Diagnostic>) {
        if !self.vars.contains_key(x.text.as_str()) {
            out.push(Diagnostic::new(
                x.at.0,
                Code::Undeclared,
                format!("variable `{}` is not declared (R-BND)", x.text),
            ));
        }
    }

    fn expr(&self, e: &Expr, out: &mut Vec<Diagnostic>) {
        match e {
            Expr::Lit(_) => {}
            Expr::Var(x) => self.var(x, out),
            Expr::Bin(_, a, b) => {
                self.expr(a, out);
                self.expr(b, out);
            }
            Expr::Not(a) | Expr::Shift(_, a, _) => self.expr(a, out),
        }
    }

    fn proc(&self, p: &Name, out: &mut Vec<Diagnostic>) {
        if self.procs.contains_key(p.text.as_str()) {
            return;
        }
        let why = if p.text == MAIN {
            format!("`{MAIN}` is the program, not a procedure of the table")
        } else {
            format!("no procedure `{}`", p.text)
        };
        out.push(Diagnostic::new(
            p.at.0,
            Code::UnknownProcedure,
            format!("{why} (R-WF)"),
        ));
    }

    fn stmts(&self, body: &[Stmt], out: &mut Vec<Diagnostic>) {
        for s in body {
            self.stmt(s, out);
        }
    }

    fn stmt(&self, s: &Stmt, out: &mut Vec<Diagnostic>) {
        match s {
            Stmt::Skip => {}
            Stmt::Update { x, e, .. } => {
                self.var(x, out);
                self.expr(e, out);
                if let Some(at) = occurrence(&x.text, e) {
                    out.push(Diagnostic::new(
                        at,
                        Code::SelfUpdate,
                        format!(
                            "`{}` occurs in the expression of its own update, so the update could not be undone (R-CHK)",
                            x.text
                        ),
                    ));
                }
            }
            Stmt::Swap(x, y) => {
                self.var(x, out);
                self.var(y, out);
                if x.text == y.text {
                    out.push(Diagnostic::new(
                        y.at.0,
                        Code::SelfSwap,
                        format!(
                            "`{}` is swapped with itself; `x ^= x` fails R-CHK (R-SWAP)",
                            x.text
                        ),
                    ));
                }
            }
            Stmt::If { c, t, f, d } => {
                self.expr(c, out);
                self.stmts(t, out);
                self.stmts(f, out);
                self.expr(d, out);
            }
            Stmt::Call(p) | Stmt::Uncall(p) => self.proc(p, out),
            Stmt::Loop { a, b, r, c } => {
                self.expr(a, out);
                self.stmts(b, out);
                self.stmts(r, out);
                self.expr(c, out);
            }
        }
    }
}

/// Where variable `x` first occurs in `e` (core `occurs`).
fn occurrence(x: &str, e: &Expr) -> Option<Pos> {
    match e {
        Expr::Lit(_) => None,
        Expr::Var(y) => (y.text == x).then_some(y.at.0),
        Expr::Bin(_, a, b) => occurrence(x, a).or_else(|| occurrence(x, b)),
        Expr::Not(a) | Expr::Shift(_, a, _) => occurrence(x, a),
    }
}
