//! The lowering of a checked program (recant-syntax's AST) to R-MIR. Each
//! procedure gets one value per store variable at its `begin`; the lowering
//! keeps the current value of each variable and replaces it at each
//! definition. Every link passes the current values of all variables in
//! store order.
//!
//! - `x op= e`: `x' := x op e`. `x <=> y`: `(x', y') := swap(x, y)`.
//! - `call p`, `uncall p`: new values for every variable.
//! - `if c then t else f fi d`: the block ends `if c -> Lt Lf`; the arms
//!   start at `Lt`, `Lf` and end `-> Lt'`, `-> Lf'`; the join block starts
//!   `Lt' Lf' <- if d`.
//! - `from a do b loop r until c`: the block ends `-> Lin`; the loop block
//!   starts `Lin Lback <- loop a`, runs `b` and ends `loop c -> Lout Lr`;
//!   `r` starts at `Lr` and ends `-> Lback`; the code after the loop starts
//!   at `Lout`.
//!
//! **The labels are the lowering's statement of its cut points.** The `k`-th
//! `if` or loop of a procedure (both kinds counted together, in the order
//! the source writes them: a form before the forms inside it) takes the
//! labels [`if_labels`]`(k)` or [`loop_labels`]`(k)`. recant-smt's `lower`
//! certificates read them from here, never from the blocks.

use crate::ir::{Block, Dir, Expr, Fork, Instr, Label, Link, Module, Proc, Region, Value};
use recant_syntax::ast::{self, Program, Stmt, StmtKind};
use recant_syntax::check::{MAIN, Scope, check};
use recant_syntax::diag::Diagnostic;
use std::sync::Arc;

/// The labels of an `if`: its arms' entries (`Lt`, `Lf`) and exits (`Lt'`,
/// `Lf'`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IfLabels {
    /// The then-arm's entry, `Lt`.
    pub then_in: Label,
    /// The else-arm's entry, `Lf`.
    pub else_in: Label,
    /// The then-arm's exit, `Lt'`.
    pub then_out: Label,
    /// The else-arm's exit, `Lf'`.
    pub else_out: Label,
}

/// The labels of a loop: its top's entry and back edge (`Lin`, `Lback`),
/// its exit (`Lout`) and its return part's start (`Lr`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoopLabels {
    /// The entry to the top, `Lin`.
    pub entry: Label,
    /// The return to the top, `Lback`.
    pub back: Label,
    /// The way out, `Lout`.
    pub out: Label,
    /// The return part's start, `Lr`.
    pub ret: Label,
}

/// How many labels an `if` or a loop takes.
const FORM_LABELS: u32 = 4;

/// The labels of the `k`-th `if` or loop of a procedure, when it is an `if`.
pub fn if_labels(k: u32) -> IfLabels {
    let l = |i| Label(FORM_LABELS * k + i);
    IfLabels {
        then_in: l(0),
        else_in: l(1),
        then_out: l(2),
        else_out: l(3),
    }
}

/// The labels of the `k`-th `if` or loop of a procedure, when it is a loop.
pub fn loop_labels(k: u32) -> LoopLabels {
    let l = |i| Label(FORM_LABELS * k + i);
    LoopLabels {
        entry: l(0),
        back: l(1),
        out: l(2),
        ret: l(3),
    }
}

/// Check `p` (core.bend `wf`, as recant-syntax's check) and lower it.
pub fn lower(p: &Program) -> Result<Module, Vec<Diagnostic>> {
    let scope = check(p)?;
    let n = p.vars.len();
    let mut procs = vec![None; scope.procs.len()];
    let mut main = None;
    for q in &p.procs {
        let lowered = Builder::lower(&scope, n, &q.name.text, &q.body);
        match scope.procs.get(q.name.text.as_str()) {
            Some(&i) if q.name.text != MAIN => procs[i] = Some(lowered),
            _ => main = Some(lowered),
        }
    }
    Ok(Module {
        vars: p.vars.iter().map(|v| v.text.clone()).collect(),
        // check() numbered every procedure but main, and found main
        procs: procs.into_iter().flatten().collect(),
        main: main.unwrap_or_else(|| Proc {
            name: MAIN.to_string(),
            blocks: Vec::new(),
        }),
    })
}

/// The state of lowering one procedure.
struct Builder<'s, 'a> {
    scope: &'s Scope<'a>,
    values: u32,
    /// The `if`s and loops met so far.
    forms: u32,
    blocks: Vec<Arc<Block>>,
    /// The open block's head and instructions.
    head: Link,
    body: Vec<Instr>,
    /// The current value of each store variable.
    env: Vec<Value>,
}

impl<'s, 'a> Builder<'s, 'a> {
    fn lower(scope: &'s Scope<'a>, n: usize, name: &str, body: &[Stmt]) -> Proc {
        let mut b = Builder {
            scope,
            values: 0,
            forms: 0,
            blocks: Vec::new(),
            head: Link::Ends(Vec::new()),
            body: Vec::new(),
            env: Vec::new(),
        };
        b.env = b.fresh_all(n);
        b.head = Link::Ends(b.env.clone());
        b.stmts(body);
        let tail = Link::Ends(b.env.clone());
        b.close(tail);
        Proc {
            name: name.to_string(),
            blocks: b.blocks,
        }
    }

    fn fresh(&mut self) -> Value {
        self.values += 1;
        Value(self.values - 1)
    }

    fn fresh_all(&mut self, n: usize) -> Vec<Value> {
        (0..n).map(|_| self.fresh()).collect()
    }

    /// The number of the next `if` or loop.
    fn form(&mut self) -> u32 {
        self.forms += 1;
        self.forms - 1
    }

    /// End the open block with `tail`.
    fn close(&mut self, tail: Link) {
        let head = std::mem::replace(&mut self.head, Link::Ends(Vec::new()));
        let body = std::mem::take(&mut self.body);
        self.blocks.push(Arc::new(Block { head, body, tail }));
    }

    /// Open a block whose head defines new values for every variable.
    fn open(&mut self, head: impl FnOnce(Vec<Value>) -> Link) {
        self.env = self.fresh_all(self.env.len());
        self.head = head(self.env.clone());
    }

    fn var(&self, x: &ast::Name) -> usize {
        // the program passed check(), so every name resolves
        self.scope
            .vars
            .get(x.text.as_str())
            .copied()
            .unwrap_or_default()
    }

    fn expr(&self, e: &ast::Expr) -> Expr {
        match &e.kind {
            ast::ExprKind::Lit(v) => Expr::Lit(*v),
            ast::ExprKind::Var(x) => Expr::Val(self.env[self.var(x)]),
            ast::ExprKind::Bin(op, a, b) => {
                Expr::Bin(*op, Box::new(self.expr(a)), Box::new(self.expr(b)))
            }
            ast::ExprKind::Not(a) => Expr::Not(Box::new(self.expr(a))),
            ast::ExprKind::Shift(op, a, k) => Expr::Shift(*op, Box::new(self.expr(a)), *k),
        }
    }

    fn fork(&self, region: Region, cond: &ast::Expr, labels: [Label; 2]) -> Link {
        Link::Fork(Fork {
            region,
            cond: self.expr(cond),
            labels,
            values: self.env.clone(),
        })
    }

    fn stmts(&mut self, body: &[Stmt]) {
        for s in body {
            self.stmt(s);
        }
    }

    fn call(&mut self, dir: Dir, p: &ast::Name) {
        let proc = self
            .scope
            .procs
            .get(p.text.as_str())
            .copied()
            .unwrap_or_default();
        let args = std::mem::take(&mut self.env);
        let results = self.fresh_all(args.len());
        self.env.clone_from(&results);
        self.body.push(Instr::Call {
            dir,
            proc,
            args,
            results,
        });
    }

    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            StmtKind::Skip => {}
            StmtKind::Update { op, x, e } => {
                let (i, e) = (self.var(x), self.expr(e));
                let (src, dst) = (self.env[i], self.fresh());
                self.env[i] = dst;
                self.body.push(Instr::Update {
                    op: *op,
                    dst,
                    src,
                    e,
                });
            }
            StmtKind::Swap(x, y) => {
                let (i, j) = (self.var(x), self.var(y));
                let src = (self.env[i], self.env[j]);
                let dst = (self.fresh(), self.fresh());
                (self.env[i], self.env[j]) = dst;
                self.body.push(Instr::Swap { dst, src });
            }
            StmtKind::Call(p) => self.call(Dir::Forward, p),
            StmtKind::Uncall(p) => self.call(Dir::Backward, p),
            StmtKind::If { c, t, f, d } => {
                let IfLabels {
                    then_in: t_in,
                    else_in: f_in,
                    then_out: t_out,
                    else_out: f_out,
                } = if_labels(self.form());
                let tail = self.fork(Region::If, c, [t_in, f_in]);
                self.close(tail);
                for (entry, arm, exit) in [(t_in, t, t_out), (f_in, f, f_out)] {
                    self.open(|v| Link::Jump(entry, v));
                    self.stmts(arm);
                    let tail = Link::Jump(exit, self.env.clone());
                    self.close(tail);
                }
                self.open(|_| Link::Ends(Vec::new()));
                self.head = self.fork(Region::If, d, [t_out, f_out]);
            }
            StmtKind::Loop { a, b, r, c } => {
                let LoopLabels {
                    entry: l_in,
                    back,
                    out,
                    ret: l_r,
                } = loop_labels(self.form());
                let tail = Link::Jump(l_in, self.env.clone());
                self.close(tail);
                self.open(|_| Link::Ends(Vec::new()));
                self.head = self.fork(Region::Loop, a, [l_in, back]);
                self.stmts(b);
                let tail = self.fork(Region::Loop, c, [out, l_r]);
                self.close(tail);
                self.open(|v| Link::Jump(l_r, v));
                self.stmts(r);
                let tail = Link::Jump(back, self.env.clone());
                self.close(tail);
                self.open(|v| Link::Jump(out, v));
            }
        }
    }
}
