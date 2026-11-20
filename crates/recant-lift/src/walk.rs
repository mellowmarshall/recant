//! The structuring walk: the compute half of the lifted program, as core
//! statements over the store. Outside loops an SSA value that overwrites a
//! dead predecessor through a reversible operation is an update of the
//! predecessor's variable (`crate::straight`); every other value is
//! computed into its own fresh, zero ancilla (`t ^= e`, Bennett style) and
//! never changed again before its last use; a phi gets an ancilla too, and each edge into its block copies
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
use crate::llvm::{Bin, Function, Inst, Intrinsic, Op, Operand, Term};
use crate::ops::{self, Arg};
use crate::position::Positions;
use crate::relation::{Path, Top};
use recant_syntax::ast::{Expr, ExprKind, Name, Stmt, StmtKind, UpdateOp};
use recant_syntax::span::Span;
use std::collections::{HashMap, HashSet};

/// The walk emits at most this many blocks per block of the function, in
/// total.
pub const DUPLICATION: usize = 16;

/// The largest expression one step may hold.
pub const MAX_EXPR: usize = 1 << 16;

/// The largest folded straight-line single-use pure expression (AST nodes and
/// depth) kept without an ancilla (#648): large enough to fold narrow masks,
/// compares, shifts, and `two64` intermediates into their single consumer
/// while keeping backend selection within temporary registers (zero temp-slot
/// spilling) and Z3 queries small.
const MAX_PURE_NODES: usize = 8;
const MAX_PURE_DEPTH: usize = 4;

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
    /// The power of two `2^n` of a shift by a value `n`
    /// (`crate::rules::shift_steps`): set by its two steps, then never
    /// changed again before the uncompute half (Bennett).
    Power,
    /// A step of a division (`crate::divide`): 0 again once the division's
    /// result is copied out, so every division shares them.
    Scratch,
    /// The word an unrolled loop's stop block changes before it stops the
    /// run (`crate::unroll`): 0 on every run that ends.
    Stop,
    /// The word a store at a run-time index overwrote (`crate::store`),
    /// kept until the uncompute half gives it back.
    History,
    /// The carrier of a read-modify-write (`crate::rmw`): 0 before it and
    /// after it.
    Carrier,
    /// An intermediate binary-search stage word of `llvm.ctlz.i32`
    /// (`crate::rules::ctlz_steps`): set by its stage, then never changed
    /// again before the uncompute half (Bennett).
    Ctlz,
}

/// How a value is read outside the block that defines it.
pub(crate) enum Bind {
    /// From its variable (an input, or an ancilla no later step changes).
    Var(String),
    /// From the final state of loop `i` (`crate::inplace::LoopCtx`).
    Loop(usize),
    /// Folded block-local single-use pure expression (no ancilla allocated,
    /// `k: None` to match `recant-smt`'s `Loc::Pure` template substitution).
    Pure(Expr),
}

/// The walk's state.
pub struct Walk<'f> {
    pub(crate) f: &'f Function,
    pub(crate) cfg: Cfg,
    /// The ancillas in order of creation, with their roles.
    pub ancillas: Vec<(String, Role)>,
    /// The ancilla of each LLVM value (phi, instruction, store history, carrier).
    pub(crate) var_of: HashMap<String, String>,
    /// Internal non-LLVM ancillas (shift/funnel powers, division scratch,
    /// loop counters, branch conditions, unroll stop), kept disjoint from
    /// `var_of` so an LLVM value like `%shift.r` cannot collide with them.
    pub(crate) aux_of: HashMap<String, String>,
    /// The rule each instruction outside loops is emitted by
    /// (`crate::rules`), by value.
    pub(crate) rules: std::collections::BTreeMap<String, &'static str>,
    pub(crate) env: HashMap<String, Bind>,
    pub(crate) loops: Vec<crate::inplace::LoopCtx>,
    /// The variables a loop changes in place.
    pub(crate) mutable: HashSet<String>,
    /// Variables currently read by a pending block-local `Bind::Pure`
    /// expression, mapped to the latest consumer instruction index in the
    /// current block so `straight` never updates them in place first (#648).
    pub(crate) pure_pin: HashMap<String, usize>,
    emitted: usize,
    /// The returned words, read at the end of the compute half.
    pub ret: Option<Vec<Expr>>,
    /// What the path being emitted holds (`crate::relation`).
    pub(crate) path: Path,
    /// The loop tops emitted, in order.
    pub(crate) tops: Vec<Top>,
    /// The loop block whose in-place lift failed, if one did: the lifter
    /// unrolls it instead, when it can state a bound (`crate::embed`).
    pub(crate) retry: std::cell::Cell<Option<usize>>,
    /// The unrolled loops' header copies: each block's LLVM header and
    /// iteration (`crate::unroll`).
    pub(crate) iterations: HashMap<String, (String, usize)>,
    /// The span of each line of the IR (`crate::position`).
    pub(crate) at: &'f Positions,
    /// The line of the `ret` the walk reached.
    pub(crate) ret_line: usize,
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

/// Nesting depth of `e` (leaves have depth 0).
fn expr_depth(e: &Expr) -> usize {
    match &e.kind {
        ExprKind::Lit(_) | ExprKind::Var(_) => 0,
        ExprKind::Bin(_, a, b) => 1 + expr_depth(a).max(expr_depth(b)),
        ExprKind::Not(a) | ExprKind::Shift(_, a, _) => 1 + expr_depth(a),
    }
}

/// Collect every variable name read by `e`.
fn collect_vars(e: &Expr, out: &mut Vec<String>) {
    match &e.kind {
        ExprKind::Lit(_) => {}
        ExprKind::Var(n) => {
            if !out.contains(&n.text) {
                out.push(n.text.clone());
            }
        }
        ExprKind::Bin(_, a, b) => {
            collect_vars(a, out);
            collect_vars(b, out);
        }
        ExprKind::Not(a) | ExprKind::Shift(_, a, _) => collect_vars(a, out),
    }
}

/// Whether folding a pure expression of AST size `sz` for `%name` into
/// `consumer` avoids duplicating non-trivial subexpressions: single-node
/// identities (`zext`/`freeze`/literals) always fold; larger expressions fold
/// only when `%name` appears once in `consumer` and in a single-read template
/// slot.
fn consumer_accepts_pure(consumer: &Op, name: &str, sz: usize) -> bool {
    let is_name = |o: &Operand| matches!(o, Operand::Local(n) if n == name);
    let count = consumer
        .operands()
        .into_iter()
        .filter(|o| is_name(o))
        .count();
    if count != 1 {
        return sz <= 1;
    }
    if sz <= 1 {
        return true;
    }
    match consumer {
        Op::Bin(Bin::Add | Bin::Sub | Bin::Mul | Bin::Xor | Bin::And | Bin::Or, _, _) => true,
        Op::Bin(Bin::Shl | Bin::Lshr, a, Operand::Const(_)) => is_name(a),
        Op::Icmp(
            crate::llvm::Pred::Eq
            | crate::llvm::Pred::Ne
            | crate::llvm::Pred::Ult
            | crate::llvm::Pred::Ugt
            | crate::llvm::Pred::Ule
            | crate::llvm::Pred::Uge,
            _,
            _,
        ) => true,
        Op::Select(c, a, _) => is_name(c) || is_name(a),
        Op::Zext(_) | Op::Sext(_) | Op::Trunc(_) | Op::Freeze(_) => true,
        Op::Store(_, _, _, v) => is_name(v),
        _ => false,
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
            aux_of: HashMap::new(),
            rules: std::collections::BTreeMap::new(),
            env,
            loops: Vec::new(),
            mutable: HashSet::new(),
            pure_pin: HashMap::new(),
            emitted: 0,
            ret: None,
            path,
            tops: Vec::new(),
            retry: std::cell::Cell::new(None),
            iterations: HashMap::new(),
            at: &crate::position::NONE,
            ret_line: 0,
        }
    }

    pub(crate) fn refuse(&self, msg: String) -> Error {
        Error::Unstructured {
            func: self.f.name.clone(),
            msg,
        }
    }

    /// The ancilla of LLVM value `key`, created on first use.
    pub(crate) fn var_for(&mut self, key: &str, role: Role) -> String {
        if let Some(v) = self.var_of.get(key) {
            return v.clone();
        }
        let v = format!("t{}_{}", self.ancillas.len(), ident(key));
        self.ancillas.push((v.clone(), role));
        self.var_of.insert(key.to_string(), v.clone());
        v
    }

    /// An internal (non-LLVM-value) ancilla keyed by `key`, created on first
    /// use in its own namespace so it cannot collide with LLVM value names.
    pub(crate) fn aux_for(&mut self, key: &str, role: Role) -> String {
        if let Some(v) = self.aux_of.get(key) {
            return v.clone();
        }
        let v = format!("t{}_{}", self.ancillas.len(), ident(key));
        self.ancillas.push((v.clone(), role));
        self.aux_of.insert(key.to_string(), v.clone());
        v
    }

    /// The statements of a store at a run-time index of value `v` into
    /// word `k + x` of array `a`'s shadow (`crate::store`): a fresh history
    /// word.
    fn store(
        &mut self,
        (a, k): (usize, u32),
        (x, v): (&Operand, &Operand),
        name: &str,
    ) -> Result<Vec<Stmt>, Error> {
        let m = self
            .f
            .memory
            .as_ref()
            .ok_or_else(|| Error::Internal(format!("the store `{name}` of no array")))?;
        let len = m.arrays[a].len() - k;
        let at = crate::store::bounded_address(m.reached(a) + k, len, self.read(x, None)?.e);
        let h = self.var_for(name, Role::History);
        // `h` then holds the overwritten word, no LLVM value
        self.path.lost(&h);
        Ok(crate::store::exchanges(&h, at, self.read(v, None)?.e))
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
            Some(Bind::Pure(e)) => Ok(Arg {
                e: e.clone(),
                k: None,
            }),
            None => Err(Error::Internal(format!(
                "`%{n}` is read before it is defined"
            ))),
        }
    }

    /// Fold straight-line single-use pure instruction `i` of block `b` into
    /// its sole consumer in the same block (#648), avoiding an ancilla and
    /// its compute/uncompute pair when the expression stays small and the
    /// consumer reads that operand slot at most once (or the expression is a
    /// single-node identity such as `zext`/`freeze`).
    fn fold_pure(&self, b: usize, i: usize) -> Result<Option<(Expr, usize)>, Error> {
        let blk = &self.f.blocks[b];
        let inst = &blk.insts[i];
        match &inst.op {
            Op::Div(..) | Op::Load(..) | Op::Store(..) => return Ok(None),
            Op::Bin(Bin::Shl | Bin::Lshr | Bin::Ashr, _, Operand::Local(_)) => return Ok(None),
            Op::Intrinsic(Intrinsic::Fshl | Intrinsic::Fshr, args)
                if matches!(args.get(2), Some(Operand::Local(_))) =>
            {
                return Ok(None);
            }
            Op::Intrinsic(Intrinsic::Ctlz, args)
                if matches!(args.first(), Some(Operand::Local(_))) =>
            {
                return Ok(None);
            }
            _ => {}
        }
        let Some([crate::cfg::Use::Inst(ub, ui)]) =
            self.cfg.uses.get(&inst.name).map(Vec::as_slice)
        else {
            return Ok(None);
        };
        if *ub != b || *ui <= i {
            return Ok(None);
        }
        let consumer = &blk.insts[*ui];
        let e = self.expr(inst, None)?;
        let sz = ops::size(&e);
        if sz > MAX_PURE_NODES
            || expr_depth(&e) > MAX_PURE_DEPTH
            || !consumer_accepts_pure(&consumer.op, &inst.name, sz)
        {
            return Ok(None);
        }
        Ok(Some((e, *ui)))
    }

    /// The expression that computes `inst` from its operands. A division
    /// has none: outside loops [`Walk::region`] steps it
    /// (`crate::divide`); in a loop it is no in-place step. A shift by a
    /// value has one (the sum over every amount), which a loop lifted in
    /// place takes; outside loops [`Walk::region`] steps it instead
    /// (`crate::rules::shift_steps`).
    pub(crate) fn expr(
        &self,
        inst: &Inst,
        ctx: Option<&crate::inplace::LoopCtx>,
    ) -> Result<Expr, Error> {
        let args = inst
            .op
            .operands()
            .into_iter()
            .map(|o| self.read(o, ctx))
            .collect::<Result<Vec<_>, _>>()?;
        let e = match (ops::of(inst, &args), ctx) {
            (Some(e), _) => e,
            (None, Some(c)) => {
                return Err(self.not_in_place(
                    c.block,
                    inst.line,
                    format!("the division or load `%{}` is no in-place step", inst.name),
                ));
            }
            (None, None) => {
                return Err(Error::Internal(format!(
                    "the division `%{}` read as an expression",
                    inst.name
                )));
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
            if let Some((head, j)) = self.iterations.get(&blk.label).cloned() {
                let first = blk.phis.first().map(|p| p.line);
                let first = first.or(blk.insts.first().map(|i| i.line));
                let s = self.mark(head, j);
                out.push(self.at.place(s, first.unwrap_or(blk.term_line)));
            }
            let mut taken = 0;
            for (i, inst) in blk.insts.iter().enumerate() {
                if taken > 0 {
                    // the add and the store of a read-modify-write
                    taken -= 1;
                    continue;
                }
                self.rules
                    .insert(inst.name.clone(), crate::rules::name(&inst.op));
                if let Some(cc) = crate::rmw::ctpop_cmp(self.f, cur, i) {
                    for m in [cc.pop, &cc.cmp.name] {
                        self.rules.insert(m.to_string(), cc.rule);
                    }
                    let v = self.var_for(&cc.cmp.name, Role::Value);
                    let e = ops::ctpop_cmp(cc.eq1, &self.read(cc.x, None)?);
                    out.push(self.at.place(update(UpdateOp::Xor, &v, e), cc.cmp.line));
                    self.path.wrote(&v, &cc.cmp.name);
                    self.env.insert(cc.cmp.name.clone(), Bind::Var(v));
                    taken = 1;
                    continue;
                }
                if let Some(r) = crate::rmw::triple(self.f, cur, i) {
                    if self.iterations.contains_key(&blk.label) {
                        return Err(crate::store::in_loop(&self.f.name, inst.line));
                    }
                    let n = out.len();
                    out.extend(self.rmw(&r)?);
                    self.at.place_all(&mut out[n..], inst.line);
                    taken = 2;
                    continue;
                }
                if let Op::Store(a, k, x, v) = &inst.op {
                    if self.iterations.contains_key(&blk.label) {
                        // an unrolled loop's copy: no certificate covers
                        // it yet (`crate::store`, #51)
                        return Err(crate::store::in_loop(&self.f.name, inst.line));
                    }
                    let n = out.len();
                    out.extend(self.store((*a, *k), (x, v), &inst.name)?);
                    self.at.place_all(&mut out[n..], inst.line);
                    continue;
                }
                if let Some((x, op, e)) = self.straight(cur, i)? {
                    out.push(self.at.place(update(op, &x, e), inst.line));
                    self.var_of.insert(inst.name.clone(), x.clone());
                    self.path.wrote(&x, &inst.name);
                    self.env.insert(inst.name.clone(), Bind::Var(x));
                    continue;
                }
                if let Some((e, until)) = self.fold_pure(cur, i)? {
                    let mut vars = Vec::new();
                    collect_vars(&e, &mut vars);
                    for v in vars {
                        self.pure_pin
                            .entry(v)
                            .and_modify(|u| *u = (*u).max(until))
                            .or_insert(until);
                    }
                    self.env.insert(inst.name.clone(), Bind::Pure(e));
                    continue;
                }
                let v = self.var_for(&inst.name, Role::Value);
                let n = out.len();
                match &inst.op {
                    Op::Div(d, a, b) => out.extend(self.divide(*d, inst.width, (a, b), &v)?),
                    Op::Bin(op @ (Bin::Shl | Bin::Lshr | Bin::Ashr), a, n @ Operand::Local(_)) => {
                        out.extend(self.shift((*op, inst.width, &inst.name), (a, n), &v)?)
                    }
                    Op::Intrinsic(f @ (Intrinsic::Fshl | Intrinsic::Fshr), args)
                        if matches!(args.get(2), Some(Operand::Local(_))) =>
                    {
                        out.extend(self.funnel(
                            (*f, inst.width, &inst.name),
                            (&args[0], &args[1], &args[2]),
                            &v,
                        )?)
                    }
                    Op::Intrinsic(Intrinsic::Ctlz, args)
                        if matches!(args.first(), Some(Operand::Local(_))) =>
                    {
                        out.extend(self.ctlz(&inst.name, &args[0], &v)?)
                    }
                    Op::Load(a, k, x) => {
                        let m = self.f.memory.as_ref().ok_or_else(|| {
                            Error::Internal(format!("the load `%{}` of no array", inst.name))
                        })?;
                        let is_slice = self.f.slices.iter().any(|s| s.ptr == m.arrays[*a].param);
                        let len = if is_slice { 0 } else { m.arrays[*a].len() - k };
                        out.push(crate::rules::load(
                            &v,
                            (m.reached(*a) + k, len),
                            self.read(x, None)?.e,
                        ));
                    }
                    _ => {
                        let e = self.expr(inst, None)?;
                        let op = match &e.kind {
                            ExprKind::Bin(
                                recant_syntax::ast::BinOp::Add
                                | recant_syntax::ast::BinOp::Sub
                                | recant_syntax::ast::BinOp::Mul,
                                _,
                                _,
                            ) => UpdateOp::Add,
                            _ => UpdateOp::Xor,
                        };
                        out.push(update(op, &v, e));
                    }
                }
                self.at.place_all(&mut out[n..], inst.line);
                self.path.wrote(&v, &inst.name);
                self.env.insert(inst.name.clone(), Bind::Var(v));
            }
            self.pure_pin.clear();
            match &blk.term {
                Term::Stop => {
                    let s = self.aux_for("stop", Role::Stop);
                    out.push(self.at.place(crate::rules::stop(&s), blk.term_line));
                    self.path.dead();
                    return Ok(out);
                }
                Term::Ret(vs) => {
                    if stop.is_some() {
                        return Err(self
                            .refuse(format!("a return inside a branch (block `%{}`)", blk.label)));
                    }
                    let reads = vs.iter().map(|v| self.read(v, None).map(|a| a.e));
                    self.ret = Some(reads.collect::<Result<_, _>>()?);
                    self.ret_line = blk.term_line;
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
                    let n = out.len();
                    let c = self.cond(c, &mut out)?;
                    self.at.place_all(&mut out[n..], blk.term_line);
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
                    let s = stmt(StmtKind::If {
                        c: c.clone(),
                        t: t_arm,
                        f: f_arm,
                        d: c,
                    });
                    out.push(self.at.place(s, blk.term_line));
                    cur = join;
                }
            }
        }
    }

    /// The mark of iteration `j` of the unrolled loop at `head`
    /// ([`crate::rules::mark`]), with a counter of its own. It is a loop
    /// top where the lifter states the relation; `inv(C)` counts it back
    /// to 0.
    fn mark(&mut self, head: String, j: usize) -> Stmt {
        let k = self.aux_for(&format!("k.{head}~{j}.{}", self.tops.len()), Role::Counter);
        self.tops.push(Top {
            block: head,
            iteration: Some(j),
            counter: k.clone(),
            path: self.path.clone(),
        });
        self.path.lost(&k);
        crate::rules::mark(&k)
    }

    /// The steps of the division `d` of `a` by `b` at width `w` into the
    /// ancilla `v`: the division's steps on the scratch ancillas, the copy
    /// of its result into `v`, and the steps undone (`crate::divide`).
    fn divide(
        &mut self,
        d: crate::llvm::Div,
        w: u32,
        (a, b): (&Operand, &Operand),
        v: &str,
    ) -> Result<Vec<Stmt>, Error> {
        let (a, b) = (self.read(a, None)?, self.read(b, None)?);
        let scratch = |i: usize| self.aux_for(&format!("div.{i}"), Role::Scratch);
        let (mut steps, result) = crate::divide::divide(d, w, &a, &b, scratch);
        let undo = crate::embed::invert(&steps).map_err(Error::Internal)?;
        steps.push(update(UpdateOp::Xor, v, result));
        steps.extend(undo);
        Ok(steps)
    }

    /// The steps of the funnel shift `f` of `a` and `b` by the value `n`
    /// at width `w` into `v`, with an ancilla of its own for `2^(n & (w - 1))`
    /// (`m`, `crate::rules::funnel_steps`, #608).
    fn funnel(
        &mut self,
        (f, w, name): (Intrinsic, u32, &str),
        (a, b, n): (&Operand, &Operand, &Operand),
        v: &str,
    ) -> Result<Vec<Stmt>, Error> {
        let (a, b, n) = (
            self.read(a, None)?,
            self.read(b, None)?,
            self.read(n, None)?,
        );
        let m = self.aux_for(&format!("shift.{name}"), Role::Power);
        self.path.lost(&m);
        Ok(crate::rules::funnel_steps(f, w, &a, &b, &n, &m, v))
    }

    /// The steps of `llvm.ctlz.i32(a, false)` into `v`, with four stage
    /// ancillas (`crate::rules::ctlz_steps`, #640).
    fn ctlz(&mut self, name: &str, a: &Operand, v: &str) -> Result<Vec<Stmt>, Error> {
        let a = self.read(a, None)?;
        let y = [
            self.aux_for(&format!("ctlz.{name}.0"), Role::Ctlz),
            self.aux_for(&format!("ctlz.{name}.1"), Role::Ctlz),
            self.aux_for(&format!("ctlz.{name}.2"), Role::Ctlz),
            self.aux_for(&format!("ctlz.{name}.3"), Role::Ctlz),
        ];
        for s in &y {
            self.path.lost(s);
        }
        Ok(crate::rules::ctlz_steps(
            &a,
            [&y[0], &y[1], &y[2], &y[3]],
            v,
        ))
    }

    /// The steps of the shift `op` of `a` by the value `n` at width `w` into
    /// the ancilla `v`, with an ancilla of its own for `2^n` (`m`,
    /// `crate::rules::shift_steps`, #367).
    fn shift(
        &mut self,
        (op, w, name): (Bin, u32, &str),
        (a, n): (&Operand, &Operand),
        v: &str,
    ) -> Result<Vec<Stmt>, Error> {
        let (a, n) = (self.read(a, None)?, self.read(n, None)?);
        let m = self.aux_for(&format!("shift.{name}"), Role::Power);
        // `m` holds `2^n`, no LLVM value, at every loop top after here
        self.path.lost(&m);
        Ok(crate::rules::shift_steps(op, w, &a, &n, &m, v))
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
        let v = self.aux_for(&key, Role::Cond);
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
                out.push(self.at.place(update(UpdateOp::Xor, &v, e.e), p.line));
            }
            self.path.wrote(&v, &p.name);
            self.env.insert(p.name.clone(), Bind::Var(v));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PURE_PIN_IR: &str = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
define noundef i32 @pure_pin(i32 noundef %a, i32 noundef %b) unnamed_addr {
start:
  %m = and i32 %a, 1
  %s = add i32 %a, %b
  %out = xor i32 %s, %m
  ret i32 %out
}
"#;

    const ADDITIVE_ANCILLA_IR: &str = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
define noundef i32 @additive_ancilla(i32 noundef %a, i32 noundef %b) unnamed_addr {
start:
  %p = mul i32 %a, %b
  %q = add i32 %p, %a
  %r = xor i32 %p, %b
  %out = xor i32 %q, %r
  ret i32 %out
}
"#;

    #[test]
    fn pure_pin_guards_live_operand_against_in_place_overwrite() {
        let l = crate::lift(PURE_PIN_IR, "pure_pin").expect("lifts");
        // `%m` folds pure into `%out` without an ancilla, pinning `%a` so `%s`
        // cannot overwrite `%a`'s variable in place before `%out` reads `%m`.
        assert!(!l.values.contains_key("m"), "single-use `and` folds pure");
        let a_var = &l.program.vars[0].text;
        assert_ne!(
            l.values.get("s").map(String::as_str),
            Some(a_var.as_str()),
            "`%s` must not overwrite pinned `%a` in place"
        );
        let c = l.checked().expect("wf");
        for (a, b) in [(0u32, 0u32), (1, 5), (0xffff_ffff, 7), (42, 99)] {
            let want = a.wrapping_add(b) ^ (a & 1);
            let start = l.store(&[a, b]);
            let end = recant_mir::interp::run(&c, recant_mir::ir::Dir::Forward, 4, 0, &start)
                .expect("ok");
            assert_eq!(end[l.outputs[0]], want, "({a}, {b})");
            let back =
                recant_mir::interp::run(&c, recant_mir::ir::Dir::Backward, 4, 0, &end).expect("ok");
            assert_eq!(back, start, "backward ({a}, {b})");
        }
    }

    #[test]
    fn fresh_32bit_mul_ancilla_uses_additive_update() {
        let l = crate::lift(ADDITIVE_ANCILLA_IR, "additive_ancilla").expect("lifts");
        let body = &l.program.procs[0].body;
        let p_var = &l.values["p"];
        assert!(
            body.iter().any(|s| matches!(
                &s.kind,
                StmtKind::Update {
                    op: UpdateOp::Add,
                    x,
                    ..
                } if &x.text == p_var
            )),
            "fresh 32-bit mul ancilla emits `+=`"
        );
    }
}
