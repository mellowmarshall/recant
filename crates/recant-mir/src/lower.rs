//! The lowering of a checked program (recant-syntax's AST) to R-MIR. Each
//! procedure gets one value per store variable at its `begin`; the lowering
//! keeps the current value of each variable and replaces it at each
//! definition. Every link passes the current values of all variables in
//! store order.
//!
//! - `x op= e`: `x' := x op e`. `x <=> y`: `(x', y') := swap(x, y)`.
//! - `x <=> m[e]`, `x ^= m[e]`: `x' := x <=> mem e`, `x' := x ^= mem e`.
//!   `park x` (and `parkz`, `wake`, `wakez`, `burn`): `x' := park x`.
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
//!
//! **Where each piece of R-MIR comes from** ([`SourceMap`], from
//! [`lower_mapped`]; issue #265): an update, a swap, a call or an uncall
//! comes from its statement. An `if`'s first block end and its arms'
//! entries come from its condition `c`; the arms' ends and the join's
//! head from its exit assertion `d`. A loop's entry jump, its top and the
//! return part's jump back come from its entry assertion `a`; its exit
//! test, the return part's entry and the way out from its condition `c`.
//! A procedure's first head and last tail come from its name.

use crate::interp::Site;
use crate::ir::{
    Block, Dir, Expr, FlagOp, Fork, Instr, Label, Link, Module, Proc, Region, Value, Values,
};
use recant_ast::ast;
use recant_ast::ast::{Program, Stmt, StmtKind};
use recant_ast::check::{MAIN, Scope, check};
use recant_ast::contracts::Contracted;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::HashMap;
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

/// The source form a piece of R-MIR comes from (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Form {
    /// An update or a swap.
    Stmt,
    /// A `call` or an `uncall`.
    Call,
    /// An `if`.
    If,
    /// A loop.
    Loop,
    /// A procedure (its start and end).
    Proc,
}

/// Where one piece comes from: the source span and its form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Src {
    /// The span (of the statement, the condition or the name).
    pub span: Span,
    /// The form.
    pub form: Form,
}

/// Where each piece of one block comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockSrc {
    /// The head.
    pub head: Src,
    /// Each instruction of the body.
    pub body: Vec<Src>,
    /// The tail.
    pub tail: Src,
}

/// Where each piece of a lowered module comes from (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceMap {
    /// `main`'s blocks.
    pub main: Vec<BlockSrc>,
    /// Each procedure's blocks, in the module's table order.
    pub procs: Vec<Vec<BlockSrc>>,
}

impl SourceMap {
    /// Where `site` of procedure `proc` (`None`: `main`) comes from.
    pub fn at(&self, proc: Option<usize>, site: Site) -> Option<Src> {
        let blocks = match proc {
            None => &self.main,
            Some(i) => self.procs.get(i)?,
        };
        match site {
            Site::Instr(b, k) => blocks.get(b)?.body.get(k).copied(),
            Site::Head(b) => blocks.get(b).map(|x| x.head),
            Site::Tail(b) => blocks.get(b).map(|x| x.tail),
        }
    }
}

/// Check `p` (core.bend `wf`, as recant-syntax's check) and lower it.
pub fn lower(p: &Program) -> Result<Module, Vec<Diagnostic>> {
    lower_mapped(p).map(|(m, _)| m)
}

/// [`lower`], with where each piece comes from (module doc).
pub fn lower_mapped(p: &Program) -> Result<(Module, SourceMap), Vec<Diagnostic>> {
    lower_with_borrows(p, &HashMap::new())
}

#[doc = "Lower checked source, keeping its specialized procedures' shared borrows."]
pub fn lower_contracted(p: &Contracted) -> Result<(Module, SourceMap), Vec<Diagnostic>> {
    lower_with_borrows(&p.program, p.borrows())
}

fn lower_with_borrows(
    p: &Program,
    borrows: &HashMap<String, Vec<String>>,
) -> Result<(Module, SourceMap), Vec<Diagnostic>> {
    let scope = check(p)?;
    let n = p.vars.len();
    let mut procs = vec![None; scope.procs.len()];
    let mut main = None;
    for q in &p.procs {
        let mut lowered = Builder::lower(&scope, n, &q.name, &q.body);
        if let Some(names) = borrows.get(&q.name.text) {
            for name in names {
                let Some(&slot) = scope.vars.get(name.as_str()) else {
                    return Err(vec![Diagnostic {
                        code: Code::Undeclared,
                        span: q.name.span,
                        message: format!("shared borrow refers to missing store slot {name}"),
                        expected: Vec::new(),
                    }]);
                };
                lowered.0.borrowed.push(slot);
            }
            lowered.0.borrowed.sort_unstable();
        }
        match scope.procs.get(q.name.text.as_str()) {
            Some(&i) if q.name.text != MAIN => procs[i] = Some(lowered),
            _ => main = Some(lowered),
        }
    }
    // check() numbered every procedure but main, and found main
    let (procs, maps): (Vec<Proc>, Vec<Vec<BlockSrc>>) = procs.into_iter().flatten().unzip();
    let (main, main_map) = main.unwrap_or_else(|| {
        let p = Proc {
            borrowed: Vec::new(),
            name: MAIN.to_string(),
            blocks: Vec::new(),
        };
        (p, Vec::new())
    });
    let m = Module {
        vars: p.vars.iter().map(|v| v.text.clone()).collect(),
        procs,
        main,
    };
    Ok((
        m,
        SourceMap {
            main: main_map,
            procs: maps,
        },
    ))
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
    /// Where each closed block's pieces come from, and the open block's
    /// head and body.
    src: Vec<BlockSrc>,
    head_src: Src,
    body_src: Vec<Src>,
}

impl<'s, 'a> Builder<'s, 'a> {
    fn lower(
        scope: &'s Scope<'a>,
        n: usize,
        name: &ast::Name,
        body: &[Stmt],
    ) -> (Proc, Vec<BlockSrc>) {
        let named = Src {
            span: name.span,
            form: Form::Proc,
        };
        let mut b = Builder {
            scope,
            values: 0,
            forms: 0,
            blocks: Vec::new(),
            head: Link::Ends(Values::new()),
            body: Vec::new(),
            env: Vec::new(),
            src: Vec::new(),
            head_src: named,
            body_src: Vec::new(),
        };
        b.env = b.fresh_all(n);
        b.head = Link::Ends(b.passed());
        b.stmts(body);
        let tail = Link::Ends(b.passed());
        b.close(tail, named);
        let p = Proc {
            borrowed: Vec::new(),
            name: name.text.clone(),
            blocks: b.blocks,
        };
        (p, b.src)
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

    /// End the open block with `tail`, which comes from `at`.
    fn close(&mut self, tail: Link, at: Src) {
        let head = std::mem::replace(&mut self.head, Link::Ends(Values::new()));
        let body = std::mem::take(&mut self.body);
        self.blocks.push(Arc::new(Block { head, body, tail }));
        self.src.push(BlockSrc {
            head: self.head_src,
            body: std::mem::take(&mut self.body_src),
            tail: at,
        });
    }

    /// Open a block whose head, from `at`, defines new values for every
    /// variable.
    fn open(&mut self, head: impl FnOnce(Values) -> Link, at: Src) {
        self.env = self.fresh_all(self.env.len());
        self.head = head(self.passed());
        self.head_src = at;
    }

    /// The values of every variable, as a link passes them.
    fn passed(&self) -> Values {
        self.env.as_slice().into()
    }

    /// Push instruction `i`, from `at`.
    fn push(&mut self, i: Instr, at: Src) {
        self.body.push(i);
        self.body_src.push(at);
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
            ast::ExprKind::Wide(lane, args) => {
                Expr::Wide(*lane, Box::new(args.each_ref().map(|a| self.expr(a))))
            }
        }
    }

    fn fork(&self, region: Region, cond: &ast::Expr, labels: [Label; 2]) -> Link {
        Link::Fork(Fork {
            region,
            cond: self.expr(cond),
            labels,
            values: self.passed(),
        })
    }

    fn stmts(&mut self, body: &[Stmt]) {
        for s in body {
            self.stmt(s);
        }
    }

    fn call(&mut self, dir: Dir, p: &ast::Name, at: Src) {
        let proc = self
            .scope
            .procs
            .get(p.text.as_str())
            .copied()
            .unwrap_or_default();
        let args = self.passed();
        self.env = self.fresh_all(args.len());
        let call = Instr::Call {
            dir,
            proc,
            args,
            results: self.passed(),
        };
        self.push(call, at);
    }

    /// `x' := op x`, from `at`.
    fn flag(&mut self, op: FlagOp, x: &ast::Name, at: Src) {
        let i = self.var(x);
        let (src, dst) = (self.env[i], self.fresh());
        self.env[i] = dst;
        self.push(Instr::Flag { op, dst, src }, at);
    }

    fn stmt(&mut self, s: &Stmt) {
        let of = |span: Span, form| Src { span, form };
        let here = of(s.span, Form::Stmt);
        match &s.kind {
            StmtKind::Skip => {}
            StmtKind::Update { op, x, e } => {
                let (i, e) = (self.var(x), self.expr(e));
                let (src, dst) = (self.env[i], self.fresh());
                self.env[i] = dst;
                let u = Instr::Update {
                    op: *op,
                    dst,
                    src,
                    e,
                };
                self.push(u, here);
            }
            StmtKind::Swap(x, y) => {
                let (i, j) = (self.var(x), self.var(y));
                let src = (self.env[i], self.env[j]);
                let dst = (self.fresh(), self.fresh());
                (self.env[i], self.env[j]) = dst;
                self.push(Instr::Swap { dst, src }, here);
            }
            StmtKind::Mem { op, x, e } => {
                let (i, addr) = (self.var(x), self.expr(e));
                let (src, dst) = (self.env[i], self.fresh());
                self.env[i] = dst;
                let m = Instr::Mem {
                    op: *op,
                    dst,
                    src,
                    addr,
                };
                self.push(m, here);
            }
            StmtKind::Park { z, x } => self.flag(FlagOp::Park { z: *z }, x, here),
            StmtKind::Wake { z, x } => self.flag(FlagOp::Wake { z: *z }, x, here),
            StmtKind::Burn(x) => self.flag(FlagOp::Burn, x, here),
            StmtKind::InExch(x) => self.flag(FlagOp::InExch, x, here),
            StmtKind::InEnd(x) => self.flag(FlagOp::InEnd, x, here),
            StmtKind::OutCommit(x) => self.flag(FlagOp::OutCommit, x, here),
            StmtKind::Call(p) => self.call(Dir::Forward, p, of(s.span, Form::Call)),
            StmtKind::Uncall(p) => self.call(Dir::Backward, p, of(s.span, Form::Call)),
            StmtKind::If { c, t, f, d } => {
                let IfLabels {
                    then_in: t_in,
                    else_in: f_in,
                    then_out: t_out,
                    else_out: f_out,
                } = if_labels(self.form());
                let (at_c, at_d) = (of(c.span, Form::If), of(d.span, Form::If));
                let tail = self.fork(Region::If, c, [t_in, f_in]);
                self.close(tail, at_c);
                for (entry, arm, exit) in [(t_in, t, t_out), (f_in, f, f_out)] {
                    self.open(|v| Link::Jump(entry, v), at_c);
                    self.stmts(arm);
                    let tail = Link::Jump(exit, self.passed());
                    self.close(tail, at_d);
                }
                self.open(|_| Link::Ends(Values::new()), at_d);
                self.head = self.fork(Region::If, d, [t_out, f_out]);
            }
            StmtKind::Loop { a, b, r, c } => {
                let LoopLabels {
                    entry: l_in,
                    back,
                    out,
                    ret: l_r,
                } = loop_labels(self.form());
                let (at_a, at_c) = (of(a.span, Form::Loop), of(c.span, Form::Loop));
                let tail = Link::Jump(l_in, self.passed());
                self.close(tail, at_a);
                self.open(|_| Link::Ends(Values::new()), at_a);
                self.head = self.fork(Region::Loop, a, [l_in, back]);
                self.stmts(b);
                let tail = self.fork(Region::Loop, c, [out, l_r]);
                self.close(tail, at_c);
                self.open(|v| Link::Jump(l_r, v), at_c);
                self.stmts(r);
                let tail = Link::Jump(back, self.passed());
                self.close(tail, at_a);
                self.open(|v| Link::Jump(out, v), at_c);
            }
        }
    }
}
