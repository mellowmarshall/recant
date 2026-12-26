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
//! A block that jumps to itself is a loop (`crate::inplace`); a loop with
//! stores kept as a loop is `crate::store_loop`'s.

use crate::cfg::Cfg;
use crate::error::Error;
use crate::llvm::{Function, Operand, Term};
use crate::ops;
use crate::position::Positions;
use crate::relation::{Path, Top};
use recant_ast::ast::{Expr, ExprKind, Name, Stmt, StmtKind, UpdateOp};
use recant_ast::span::Span;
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
    /// An erased slice loop's countdown `rem = len - i` (#787,
    /// `crate::inplace`): `len` before the loop, 1 less each pass, 0 when
    /// the loop leaves.
    Down,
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
    /// A clean temporary of an in-place loop's body (#749): a
    /// reflected-CRC step's control bit, a read-only slice load's word or
    /// a polynomial held through the body; 0 at the loop's top and again
    /// by the end of each pass.
    Temp,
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
    /// Folded pure expression — dead pure instruction, zero-cost atom (`Lit`
    /// or `Var`), or small single-live-use expression (#648, #672); allocates
    /// no ancilla (`k: None` to match `recant-smt`'s `Loc::Pure` template
    /// substitution).
    Pure(Expr),
    /// Forwarded single-return read-only run-time load (#683): emitted directly
    /// into the output copy as `out ^= m[base + bounded(idx)]` with no ancilla
    /// or uncompute MXOR.
    Load { base: u32, len: u32, idx: Expr },
}

/// A returned word read at `Term::Ret`: an expression (`out op= e`) or a
/// forwarded read-only run-time load (`out ^= m[base + bounded(idx)]`, #683).
#[derive(Clone, Debug)]
pub enum RetVal {
    /// A scalar expression copied into the output variable.
    Expr(Expr),
    /// A read-only run-time load copied directly into the output variable.
    Load {
        /// Base word address in data memory.
        base: u32,
        /// Region length for power-of-two masking (0 for a slice).
        len: u32,
        /// Index expression added to `base`.
        idx: Expr,
    },
}

/// The walk's state.
pub struct Walk<'f> {
    pub(crate) f: &'f Function,
    pub(crate) cfg: Cfg,
    guarded_panics: bool,
    /// Each callee's copy, renamed into the store, by symbol
    /// (`crate::scall`, #1026).
    pub(crate) copies: HashMap<String, (UpdateOp, Expr)>,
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
    /// Variables read by a cross-block or non-return-terminator-used
    /// `Bind::Pure` expression (atom or dead fold), kept read-only so
    /// `straight` never updates them in place (#672).
    pub(crate) pinned_vars: HashSet<String>,
    /// Instructions `(block, inst_idx)` reachable from live roots (returns,
    /// branches, phis, stores, loops, non-foldable ops); pure instructions
    /// outside this set are dead and fold to `Bind::Pure` with 0 statements.
    pub(crate) live_insts: HashSet<(usize, usize)>,
    /// Uses of each local value excluding uses inside dead pure instructions.
    pub(crate) live_uses: HashMap<String, Vec<crate::cfg::Use>>,
    emitted: usize,
    /// The returned words, read at the end of the compute half.
    pub ret: Option<Vec<RetVal>>,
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
    /// Keep every input variable as it is (#762): no straight-line update
    /// in place of an input (`crate::straight`), so a closed-form erase
    /// (`crate::erase`) may read the inputs.
    pub(crate) preserve_inputs: bool,
    /// The input variables.
    pub(crate) inputs: HashSet<String>,
    /// The slice loop to emit in the countdown form (#787,
    /// `crate::inplace`): its counter phi and the slice's length parameter.
    pub(crate) down: Option<(String, String)>,
    /// The values' bounds in definition order (`crate::divide_bound`):
    /// a division's dividend bound.
    pub(crate) div_bounds: crate::divide_bound::Bounds,
    /// The loops with stores lifted as loops, by header
    /// (`crate::store_loop`).
    pub(crate) store_loops: HashMap<usize, crate::store_loop::StoreLoop>,
    /// The header of the store loop whose pass is being walked.
    pub(crate) pass: Option<usize>,
    /// Every indexed store has a proof and a distinct unrolled copy.
    pub(crate) checked_stores: bool,
    /// The stores that pass leaves to the loop's end.
    pub(crate) held: HashSet<String>,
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
    pub(crate) fn new(f: &'f Function, cfg: Cfg, inputs: &[String], guarded_panics: bool) -> Self {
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
        let liveness = crate::pure::compute_liveness(f, &cfg, guarded_panics);
        Walk {
            f,
            cfg,
            guarded_panics,
            copies: HashMap::new(),
            ancillas: Vec::new(),
            var_of: HashMap::new(),
            aux_of: HashMap::new(),
            rules: std::collections::BTreeMap::new(),
            env,
            loops: Vec::new(),
            mutable: HashSet::new(),
            pure_pin: HashMap::new(),
            pinned_vars: HashSet::new(),
            live_insts: liveness.insts,
            live_uses: liveness.uses,
            emitted: 0,
            ret: None,
            path,
            tops: Vec::new(),
            retry: std::cell::Cell::new(None),
            iterations: HashMap::new(),
            at: &crate::position::NONE,
            ret_line: 0,
            preserve_inputs: false,
            inputs: inputs.iter().cloned().collect(),
            down: None,
            div_bounds: crate::divide_bound::table(f),
            store_loops: HashMap::new(),
            checked_stores: false,
            pass: None,
            held: HashSet::new(),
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
                out.extend(s);
                out.extend(self.copies(cur, next)?);
                cur = next;
                continue;
            }
            if self.store_loops.contains_key(&cur) && self.pass != Some(cur) {
                let (s, next) = self.lift_store_loop(cur)?;
                out.extend(s);
                cur = next;
                continue;
            }
            self.steps(cur, &mut out)?;
            let blk = &self.f.blocks[cur];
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
                    let reads = vs.iter().map(|v| self.read_ret(v));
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

    /// The steps of block `cur` but its terminator: an unrolled
    /// iteration's mark, its instructions, and its guarded panic.
    pub(crate) fn steps(&mut self, cur: usize, out: &mut Vec<Stmt>) -> Result<(), Error> {
        let blk = &self.f.blocks[cur];
        if let Some((head, j)) = self.iterations.get(&blk.label).cloned() {
            let first = blk.phis.first().map(|p| p.line);
            let first = first.or(blk.insts.first().map(|i| i.line));
            let s = self.mark(head, j);
            out.push(self.at.place(s, first.unwrap_or(blk.term_line)));
        }
        self.insts(cur, out)?;
        if self.guarded_panics
            && let Some(panic) = self.f.panics.iter().find(|p| p.block == blk.label)
        {
            let first = out.len();
            let c = self.cond(&panic.cond, out)?;
            let scratch = self.aux_for("panic", Role::Stop);
            let (t, f) = (UpdateOp::Add, UpdateOp::Sub);
            out.push(stmt(StmtKind::If {
                c,
                t: vec![update(t, &scratch, ops::lit(1))],
                f: vec![update(f, &scratch, ops::lit(1))],
                d: ops::lit(u32::from(!panic.on)),
            }));
            let undo = if panic.on { t } else { f };
            out.push(update(undo, &scratch, ops::lit(1)));
            self.at.place_all(&mut out[first..], blk.term_line);
        }
        self.pure_pin.clear();
        Ok(())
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
        let carried = self.cfg.self_loop[to] || self.store_loops.contains_key(&to);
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
            if ops::eval(&e.e) != Some(0) {
                out.push(self.at.place(update(UpdateOp::Xor, &v, e.e), p.line));
            }
            self.path.wrote(&v, &p.name);
            self.env.insert(p.name.clone(), Bind::Var(v));
        }
        Ok(out)
    }
}
