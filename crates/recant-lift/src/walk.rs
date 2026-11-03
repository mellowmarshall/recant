//! The structuring walk: the compute half of the lifted program, as core
//! statements over the store. Outside loops each SSA value is computed into
//! its own fresh, zero ancilla (`t ^= e`, Bennett style) and never changed
//! again; a phi gets an ancilla too, and each edge into its block copies
//! the incoming value into it at the end of the arm that takes the edge.
//! A conditional branch becomes `if c then T else F fi c`: the condition
//! is a value no arm changes, so it is also the exit assertion. The arms
//! run to the branch's immediate post-dominator; a block that two arms
//! reach before that point is emitted in each (tail duplication, at most
//! [`DUPLICATION`] times as many block emissions as the function has
//! blocks, counted over the whole function).
//!
//! A block that jumps to itself is a loop (`crate::inplace`).

use crate::cfg::Cfg;
use crate::error::Error;
use crate::llvm::{Function, Inst, Op, Operand, Term};
use crate::ops::{self, Arg};
use crate::relation::{Path, Top};
use recant_syntax::ast::{Expr, ExprKind, Name, Stmt, StmtKind, UpdateOp};
use recant_syntax::span::Span;
use std::collections::{HashMap, HashSet};

/// The walk emits at most this many blocks per block of the function, in
/// total.
pub const DUPLICATION: usize = 16;

/// The largest expression one step may hold.
pub const MAX_EXPR: usize = 1 << 16;

/// What an ancilla holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// An SSA value (Bennett).
    Value,
    /// A phi of a block outside loops.
    Phi,
    /// A loop's state (a phi of a loop block), updated in place.
    Carried,
    /// A loop's iteration counter (its entry assertion is `k == 0`).
    Counter,
    /// A branch condition that is not already an unchanged variable.
    Cond,
}

/// How a value is read outside the block that defines it.
pub(crate) enum Bind {
    /// From its variable (an input, or an ancilla no later step changes).
    Var(String),
    /// From the final state of loop `i` (`crate::inplace::LoopCtx`).
    Loop(usize),
}

/// The walk's state.
pub struct Walk<'f> {
    pub(crate) f: &'f Function,
    pub(crate) cfg: Cfg,
    /// The ancillas in order of creation, with their roles.
    pub ancillas: Vec<(String, Role)>,
    /// The ancilla of each value (phi, instruction, loop counter).
    var_of: HashMap<String, String>,
    pub(crate) env: HashMap<String, Bind>,
    pub(crate) loops: Vec<crate::inplace::LoopCtx>,
    /// The variables a loop changes in place.
    pub(crate) mutable: HashSet<String>,
    emitted: usize,
    /// The returned value, read at the end of the compute half.
    pub ret: Option<Expr>,
    /// What the path being emitted holds (`crate::relation`).
    pub(crate) path: Path,
    /// The loop tops emitted, in order.
    pub(crate) tops: Vec<Top>,
}

/// `x op= e`.
pub fn update(op: UpdateOp, x: &str, e: Expr) -> Stmt {
    stmt(StmtKind::Update {
        op,
        x: Name {
            text: x.to_string(),
            span: Span::default(),
        },
        e,
    })
}

/// A statement with no span.
pub fn stmt(kind: StmtKind) -> Stmt {
    Stmt {
        kind,
        span: Span::default(),
    }
}

/// `name` with every character outside `[A-Za-z0-9_]` replaced by `_`.
pub fn ident(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

impl<'f> Walk<'f> {
    /// A walk of `f` whose inputs are read from `inputs` (one variable per
    /// parameter).
    pub fn new(f: &'f Function, cfg: Cfg, inputs: &[String]) -> Self {
        let env = f
            .params
            .iter()
            .zip(inputs)
            .map(|((p, _), v)| (p.clone(), Bind::Var(v.clone())))
            .collect();
        let mut path = Path::default();
        for ((p, _), v) in f.params.iter().zip(inputs) {
            path.wrote(v, p);
        }
        Walk {
            f,
            cfg,
            ancillas: Vec::new(),
            var_of: HashMap::new(),
            env,
            loops: Vec::new(),
            mutable: HashSet::new(),
            emitted: 0,
            ret: None,
            path,
            tops: Vec::new(),
        }
    }

    pub(crate) fn refuse(&self, msg: String) -> Error {
        Error::Unstructured {
            func: self.f.name.clone(),
            msg,
        }
    }

    /// The ancilla of `key`, created on first use.
    pub(crate) fn var_for(&mut self, key: &str, role: Role) -> String {
        if let Some(v) = self.var_of.get(key) {
            return v.clone();
        }
        let v = format!("t{}_{}", self.ancillas.len(), ident(key));
        self.ancillas.push((v.clone(), role));
        self.var_of.insert(key.to_string(), v.clone());
        v
    }

    /// The expression that reads operand `o`, in loop context `ctx`.
    pub(crate) fn read(
        &self,
        o: &Operand,
        ctx: Option<&crate::inplace::LoopCtx>,
    ) -> Result<Arg, Error> {
        let n = match o {
            Operand::Const(k) => {
                return Ok(Arg {
                    e: ops::lit(*k),
                    k: Some(*k),
                });
            }
            Operand::Undef => {
                return Ok(Arg {
                    e: ops::lit(0),
                    k: Some(0),
                });
            }
            Operand::Local(n) => n,
        };
        if let Some(c) = ctx.filter(|c| c.loc.contains_key(n)) {
            return self.read_loop(n, c);
        }
        match self.env.get(n) {
            Some(Bind::Var(v)) => Ok(Arg {
                e: ops::var(v),
                k: None,
            }),
            Some(Bind::Loop(i)) => self.read_loop(n, &self.loops[*i]),
            None => Err(Error::Internal(format!(
                "`%{n}` is read before it is defined"
            ))),
        }
    }

    /// The expression that computes `inst` from its operands.
    pub(crate) fn expr(
        &self,
        inst: &Inst,
        ctx: Option<&crate::inplace::LoopCtx>,
    ) -> Result<Expr, Error> {
        let rd = |o: &Operand| self.read(o, ctx);
        let (w, aw) = (inst.width, inst.arg_width);
        let e = match &inst.op {
            Op::Bin(op, a, b) => ops::binary(*op, w, &rd(a)?, &rd(b)?),
            Op::Icmp(p, a, b) => ops::icmp(*p, aw, &rd(a)?, &rd(b)?),
            Op::Select(c, a, b) => ops::select(rd(c)?.e, rd(a)?.e, rd(b)?.e),
            Op::Zext(a) | Op::Freeze(a) => rd(a)?.e,
            Op::Sext(a) => ops::sext(rd(a)?.e, aw, w),
            Op::Trunc(a) => ops::trunc(rd(a)?.e, w),
            Op::Intrinsic(f, args) => {
                let args = args.iter().map(rd).collect::<Result<Vec<_>, _>>()?;
                ops::intrinsic(*f, w, &args)
            }
        };
        if ops::size(&e) > MAX_EXPR {
            return Err(Error::Unsupported {
                func: self.f.name.clone(),
                line: inst.line,
                construct: format!("expression of more than {MAX_EXPR} nodes"),
            });
        }
        Ok(e)
    }

    /// The steps of the region from block `start` up to block `stop`
    /// (exclusive; `None`: up to the return).
    pub fn region(&mut self, start: usize, stop: Option<usize>) -> Result<Vec<Stmt>, Error> {
        let mut out = Vec::new();
        let mut cur = start;
        loop {
            if Some(cur) == stop {
                return Ok(out);
            }
            self.emitted += 1;
            if self.emitted > DUPLICATION * self.f.blocks.len() {
                return Err(self.refuse(format!(
                    "more than {DUPLICATION} block emissions per block in total (tail duplication)"
                )));
            }
            if self.cfg.self_loop[cur] {
                let (s, next) = self.lift_loop(cur)?;
                out.push(s);
                out.extend(self.copies(cur, next)?);
                cur = next;
                continue;
            }
            let blk = &self.f.blocks[cur];
            for inst in &blk.insts {
                let v = self.var_for(&inst.name, Role::Value);
                out.push(update(UpdateOp::Xor, &v, self.expr(inst, None)?));
                self.path.wrote(&v, &inst.name);
                self.env.insert(inst.name.clone(), Bind::Var(v));
            }
            match &blk.term {
                Term::Ret(v) => {
                    if stop.is_some() {
                        return Err(self
                            .refuse(format!("a return inside a branch (block `%{}`)", blk.label)));
                    }
                    self.ret = Some(self.read(v, None)?.e);
                    return Ok(out);
                }
                Term::Br(t) => {
                    let t = self.cfg.index[t];
                    out.extend(self.copies(cur, t)?);
                    cur = t;
                }
                Term::CondBr(c, t, f) => {
                    let label = blk.label.clone();
                    let join = self.cfg.ipdom[cur].ok_or_else(|| {
                        self.refuse(format!("the arms of the branch in `%{label}` never meet"))
                    })?;
                    let (t, f) = (self.cfg.index[t], self.cfg.index[f]);
                    let fact = match c {
                        Operand::Local(n) => Some(n.clone()),
                        _ => None,
                    };
                    let c = self.cond(c, &mut out)?;
                    let before = self.path.clone();
                    let (mut arms, mut ends) = (Vec::new(), Vec::new());
                    for (s, taken) in [(t, true), (f, false)] {
                        self.path = before.clone();
                        if let Some(n) = &fact {
                            self.path.took(n, taken);
                        }
                        let mut arm = self.copies(cur, s)?;
                        arm.extend(self.region(s, Some(join))?);
                        arms.push(arm);
                        ends.push(std::mem::take(&mut self.path));
                    }
                    self.path = before.join(&ends[0], &ends[1]);
                    let f_arm = arms.pop().unwrap_or_default();
                    let t_arm = arms.pop().unwrap_or_default();
                    out.push(stmt(StmtKind::If {
                        c: c.clone(),
                        t: t_arm,
                        f: f_arm,
                        d: c,
                    }));
                    cur = join;
                }
            }
        }
    }

    /// A branch condition no arm changes: a literal, an unchanged variable,
    /// or a fresh ancilla that holds it (its step goes to `out`).
    fn cond(&mut self, c: &Operand, out: &mut Vec<Stmt>) -> Result<Expr, Error> {
        let e = self.read(c, None)?.e;
        match &e.kind {
            ExprKind::Lit(_) => return Ok(e),
            ExprKind::Var(v) if !self.mutable.contains(&v.text) => return Ok(e),
            _ => {}
        }
        let key = format!("cond.{}", self.ancillas.len());
        let v = self.var_for(&key, Role::Cond);
        out.push(update(UpdateOp::Xor, &v, e));
        if let Operand::Local(n) = c {
            self.path.wrote(&v, n);
        }
        Ok(ops::var(&v))
    }

    /// The copies of the edge from block `from` into block `to`: each phi of
    /// `to` gets its incoming value from `from`.
    pub(crate) fn copies(&mut self, from: usize, to: usize) -> Result<Vec<Stmt>, Error> {
        let label = &self.f.blocks[from].label;
        let carried = self.cfg.self_loop[to];
        let mut out = Vec::new();
        for p in &self.f.blocks[to].phis {
            let Some((o, _)) = p.incoming.iter().find(|(_, l)| l == label) else {
                return Err(Error::Syntax {
                    func: self.f.name.clone(),
                    line: p.line,
                    msg: format!("the phi has no entry for `%{label}`"),
                });
            };
            let role = if carried { Role::Carried } else { Role::Phi };
            let v = self.var_for(&p.name, role);
            let e = self.read(o, None)?;
            if e.k != Some(0) {
                out.push(update(UpdateOp::Xor, &v, e.e));
            }
            self.path.wrote(&v, &p.name);
            self.env.insert(p.name.clone(), Bind::Var(v));
        }
        Ok(out)
    }
}
