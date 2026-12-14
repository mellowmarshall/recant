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

use crate::ast::{Expr, ExprKind, Name, Program, Stmt, StmtKind};
use crate::diag::{Code, Diagnostic, bound};
use crate::span::Span;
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

/// Check `p`; on success, its scope, otherwise every violation, in the
/// order found (at most [`crate::diag::MAX_DIAGNOSTICS`]).
pub fn check(p: &Program) -> Result<Scope<'_>, Vec<Diagnostic>> {
    let mut out = Vec::new();
    let mut vars = HashMap::new();
    for v in &p.vars {
        if vars.insert(v.text.as_str(), vars.len()).is_some() {
            out.push(Diagnostic::new(
                Code::Duplicate,
                v.span,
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
                Code::Duplicate,
                q.name.span,
                format!("procedure `{}` is declared twice", q.name.text),
            ));
        }
    }
    if main.is_none() {
        out.push(Diagnostic::new(
            Code::NoMain,
            Span::point(0),
            format!("no procedure `{MAIN}`: the program is the procedure named `{MAIN}`"),
        ));
    }
    let scope = Scope { vars, procs };
    for q in &p.procs {
        scope.stmts(&q.body, &mut out);
    }
    if out.is_empty() {
        Ok(scope)
    } else {
        Err(bound(crate::diag::unique(out), false))
    }
}

impl Scope<'_> {
    fn var(&self, x: &Name, out: &mut Vec<Diagnostic>) {
        if !self.vars.contains_key(x.text.as_str()) {
            out.push(Diagnostic::new(
                Code::Undeclared,
                x.span,
                format!("variable `{}` is not declared (R-BND)", x.text),
            ));
        }
    }

    fn expr(&self, e: &Expr, out: &mut Vec<Diagnostic>) {
        match &e.kind {
            ExprKind::Lit(_) => {}
            ExprKind::Var(x) => self.var(x, out),
            ExprKind::Bin(_, a, b) => {
                self.expr(a, out);
                self.expr(b, out);
            }
            ExprKind::Not(a) | ExprKind::Shift(_, a, _) => self.expr(a, out),
            ExprKind::Wide(_, args) => args.iter().for_each(|a| self.expr(a, out)),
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
            Code::UnknownProcedure,
            p.span,
            format!("{why} (R-WF)"),
        ));
    }

    fn stmts(&self, body: &[Stmt], out: &mut Vec<Diagnostic>) {
        for s in body {
            self.stmt(s, out);
        }
    }

    /// An update `x op= e`, or a memory access `x <=> m[e]` or `x ^= m[e]`
    /// (core R-CHK: `x` must not occur in `e`, which `what` names).
    fn update(&self, x: &Name, e: &Expr, what: &str, out: &mut Vec<Diagnostic>) {
        self.var(x, out);
        self.expr(e, out);
        if let Some(at) = occurrence(&x.text, e) {
            out.push(Diagnostic::new(
                Code::SelfUpdate,
                at,
                format!(
                    "`{}` occurs in the {what}, so it could not be undone (R-CHK)",
                    x.text
                ),
            ));
        }
    }

    fn stmt(&self, s: &Stmt, out: &mut Vec<Diagnostic>) {
        match &s.kind {
            StmtKind::Skip => {}
            StmtKind::Update { x, e, .. } => self.update(x, e, "expression of its own update", out),
            StmtKind::Mem { x, e, .. } => {
                self.update(x, e, "address of its own memory access", out)
            }
            StmtKind::Park { x, .. }
            | StmtKind::Wake { x, .. }
            | StmtKind::Burn(x)
            | StmtKind::InExch(x)
            | StmtKind::InEnd(x)
            | StmtKind::OutCommit(x) => self.var(x, out),
            StmtKind::Swap(x, y) => {
                self.var(x, out);
                self.var(y, out);
                if x.text == y.text {
                    out.push(Diagnostic::new(
                        Code::SelfSwap,
                        y.span,
                        format!(
                            "`{}` is swapped with itself; `x ^= x` fails R-CHK (R-SWAP)",
                            x.text
                        ),
                    ));
                }
            }
            StmtKind::If { c, t, f, d } => {
                self.expr(c, out);
                self.stmts(t, out);
                self.stmts(f, out);
                if d != c {
                    self.expr(d, out);
                }
            }
            StmtKind::Call(p) | StmtKind::Uncall(p) => self.proc(p, out),
            StmtKind::Loop { a, b, r, c } => {
                self.expr(a, out);
                self.stmts(b, out);
                self.stmts(r, out);
                self.expr(c, out);
            }
        }
    }
}

/// Where variable `x` first occurs in `e` (core `occurs`).
fn occurrence(x: &str, e: &Expr) -> Option<Span> {
    match &e.kind {
        ExprKind::Lit(_) => None,
        ExprKind::Var(y) => (y.text == x).then_some(y.span),
        ExprKind::Bin(_, a, b) => occurrence(x, a).or_else(|| occurrence(x, b)),
        ExprKind::Not(a) | ExprKind::Shift(_, a, _) => occurrence(x, a),
        ExprKind::Wide(_, args) => args.iter().find_map(|a| occurrence(x, a)),
    }
}
