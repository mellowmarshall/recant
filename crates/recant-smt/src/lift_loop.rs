//! The in-place loops of the structural lift check (#180,
//! [`crate::lift_struct`]): a block that jumps to itself, lifted as
//! `from k == 0 do k += 1; U loop skip until c` (`recant_lift::inplace`).
//! Trusted code, pinned by the `lift_checker` tests.
//!
//! **What it checks.** The entry edge's copies wrote each phi's ancilla
//! (fresh on the path); these are the loop's state variables. The counter
//! `k` is a fresh ancilla, so it is 0 on entry; the entry assertion is
//! exactly `k == 0`, the return block is empty, and the body's first
//! statement is exactly `k += 1`, so after `n` iterations `k` is `n`: 0 on
//! entry, `n + 1` by the back edge, which is not 0 under the precondition
//! that each loop runs at most 2^32 − 1 iterations (`pre_*count`). The
//! counter is the checker's own count; nothing else writes it. Then each
//! instruction of the block, in order, is either
//! - an update `x op= e` of a state variable `x` that holds its operand
//!   `u` now (a 32-bit `add`, `xor` or `sub`, or `fshl`/`fshr(u, u, n)`),
//!   `e` the read of the other operand, which does not read `x`: its lemma
//!   ([`lift_rules::update_lemma`]) proves the update gives the
//!   instruction's word; `x` holds the instruction's value from then on;
//! - the last instruction of a reflected-CRC step of `x`, its statements
//!   on a clean temporary ([`crate::lift_loop_crc`], #749), or of eight
//!   in a row on one loaded byte ([`crate::lift_loop_crc_byte`], #765);
//! - a load of a read-only slice, opened as a bracket on a clean
//!   temporary and closed by the same statement ([`crate::lift_load_loop`]);
//! - or pure: no statement, its rule's template (a lemma, as in the
//!   loop-free check) rebuilt at each read on the reads of its operands.
//!
//! The clean temporaries (`lift_loop_crc::Temps`): when the statement
//! right before the loop is `kp ^= k` (a literal) on a fresh ancilla, `kp`
//! holds `k` through the loop (the header states `Holds::Const(k)` there
//! and nowhere else), the body never writes it, and the statement right
//! after the loop must be `kp ^= k` again (#777); each step that reads
//! `kp` checks `k` against its own polynomial.
//!
//! Every read of a state variable checks that it still holds the value
//! read. At the end of the body each phi's back-edge value is in its
//! ancilla, and the exit test is the branch's condition (its `not` when the
//! loop exits on false). So by induction on the iterations each state
//! variable holds its phi at the top, every other variable is unchanged,
//! and the run leaves the loop when LLVM does.
//!
//! **The relation.** The lifter's stated header (`Lifted::headers`) of the
//! loop must be true at the top on entry and by the back edge: `Count` at
//! the counter and only there, a `Value` only where the checker knows the
//! variable holds it, `Zero` only where the path wrote nothing, and the
//! path's own branch facts, `Zero` at `t` and `b`, and `Const(k)` at `kp`
//! only. The body writes only the state variables (each holds its phi by
//! both edges), the counter, and `t` and `b`, each 0 again by the end of
//! the body (so 0 at the top by both edges).
//!
//! An erased slice loop in the countdown form (#787, `rem ^= len` before
//! `from i == 0 do rem -= 1; …`) has no fresh counter: its entry, first
//! statement, exit test and `Left` are [`crate::lift_loop_down`]'s.

use crate::lift_loop_crc::Temps;
use crate::lift_marks;
use crate::lift_rules::{self, Step};
use crate::lift_struct_path::{Loc, Path, St};
use crate::llvm_ir::{Arg as LArg, Ins, Kind, Term};
use recant_ast::ast::{BinOp, Expr, ExprKind, Stmt, StmtKind, UpdateOp};
use recant_lift::relation::Holds;
use recant_lift::{ops, rules};
use std::collections::HashSet;

impl St<'_> {
    /// A branch's condition and its `if`: on the condition's read, or on a
    /// fresh ancilla the read is copied into first (the lifter's form
    /// after a loop).
    pub(crate) fn cond<'s>(
        &self,
        p: &mut Path,
        c: &LArg,
        fact: Option<&str>,
        stmts: &'s [Stmt],
        at: &mut usize,
    ) -> Result<(Expr, &'s Stmt), String> {
        let e = self.read(p, c)?;
        let s = self.next(stmts, at, "the branch")?;
        let StmtKind::Update {
            op: UpdateOp::Xor,
            x,
            e: got,
        } = &s.kind
        else {
            return Ok((e, s));
        };
        let v = &x.text;
        if *got != e || !self.fresh_ancilla(p, v) {
            return Err(format!(
                "`{v}` is not a fresh ancilla holding the branch's condition"
            ));
        }
        p.written.insert(v.clone());
        if let Some(n) = fact {
            p.held.insert(v.clone(), n.to_string());
        }
        Ok((ops::var(v), self.next(stmts, at, "the branch")?))
    }

    /// `v` is an ancilla of no LLVM value, no scratch, unwritten on `p`.
    pub(crate) fn fresh_ancilla(&self, p: &Path, v: &str) -> bool {
        self.ancillas.contains(v)
            && !self.value_vars.contains(v)
            && !self.scratch.contains(v)
            && !p.written.contains(v)
    }

    /// The in-place loop of self-looping block `b` against the next
    /// statement; the block it exits to.
    pub(crate) fn in_place(
        &mut self,
        p: &mut Path,
        b: usize,
        stmts: &[Stmt],
        at: &mut usize,
    ) -> Result<usize, String> {
        let blk = &self.f.blocks[b];
        let label = &blk.label;
        let err = |m: &str| format!("loop `%{label}`: {m}");
        let Term::CondBr(c, t, f) = &blk.term else {
            return Err(err("it has no exit"));
        };
        let (t, f) = (self.target(t)?, self.target(f)?);
        let (exit, on) = match (t == b, f == b) {
            (false, true) => (t, true),
            (true, false) => (f, false),
            _ => return Err(err("it has no exit")),
        };
        // the countdown form's `rem ^= len` (`crate::lift_loop_down`)
        let down = self.down_pre(p, b, stmts, at)?;
        // the body's clean temporaries (`lift_loop_crc::Temps`): `kp ^= k`
        // (a literal) on a fresh ancilla right before the loop hoists `k`
        let mut temps = Temps::default();
        if let Some(StmtKind::Update {
            op: UpdateOp::Xor,
            x,
            e,
        }) = stmts.get(*at).map(|s| &s.kind)
            && let Some(kl) = ops::eval(e).filter(|_| matches!(e.kind, ExprKind::Lit(_)))
            && matches!(
                stmts.get(*at + 1).map(|s| &s.kind),
                Some(StmtKind::Loop { .. })
            )
            && self.fresh_ancilla(p, &x.text)
        {
            *at += 1;
            // written now: no later step may take it, nor the counter be it
            p.written.insert(x.text.clone());
            temps.kp = Some((x.text.clone(), kl));
        }
        let s = self.next(stmts, at, &err("the loop"))?;
        let StmtKind::Loop {
            a,
            b: body,
            r,
            c: until,
        } = &s.kind
        else {
            return Err(err("the statement is not a loop"));
        };
        let k = counter(a);
        match &down {
            Some(d) => self.down_entry(d, a, body, r).map_err(|e| err(&e))?,
            None if *a != ops::bin(BinOp::Eq, ops::var(&k), ops::lit(0))
                || !self.fresh_ancilla(p, &k) =>
            {
                return Err(err(
                    "the entry assertion is not `k == 0` of a fresh counter",
                ));
            }
            None if body.first()
                != Some(&recant_lift::walk::update(UpdateOp::Add, &k, ops::lit(1))) =>
            {
                return Err(err("the counter does not step by 1 first"));
            }
            None => {}
        }
        // `kp` given back its 0 right after the loop
        if let Some((kp, kl)) = &temps.kp {
            let back = recant_lift::walk::update(UpdateOp::Xor, kp, ops::lit(*kl));
            if self.next(stmts, at, &err("the loop"))? != &back {
                return Err(err("`kp` is not given back its 0 after the loop"));
            }
        }
        // the state: the phis' ancillas, which the entry edge's copies wrote
        let mut state = HashSet::new();
        for phi in &blk.phis {
            let Some(Loc::Var(v)) = p.env.get(&phi.name).cloned() else {
                return Err(err("a phi is not in an ancilla"));
            };
            p.cur.insert(v.clone(), phi.name.clone());
            state.insert(v);
        }
        if state.len() != blk.phis.len() {
            return Err(err("two phis share an ancilla"));
        }
        if temps.kp.as_ref().is_some_and(|(kp, _)| state.contains(kp)) {
            return Err(err("`kp` is a state variable"));
        }
        let left = down.as_ref().map(|d| (d.rem.as_str(), d.len.as_str()));
        let h = self.header(p, (label, None), &k, (temps.kp.as_ref(), left))?;
        p.written.insert(k.clone());
        // the variables the body may still update: a rotated one is not
        let mut open = state.clone();
        let mut rotated = Vec::new();
        let mut j = 1;
        // the byte chain taken (`lift_loop_crc_byte`), until its step 7
        let mut chain = None;
        for (i, inst) in blk.insts.iter().enumerate() {
            if self.skip_direct(&chain, (b, i))? {
                continue;
            }
            if let Some(x) = self.guarded(p, (b, i), &open, r.get(rotated.len()))? {
                open.remove(&x);
                rotated.push((x, inst.name.clone().unwrap_or_default()));
                continue;
            }
            let ctx = (k.as_str(), &state, &open);
            if let Kind::Load { .. } = inst.kind
                && self.open_load(p, (b, i), ctx, (body, &mut j), (&mut temps, &mut chain))?
            {
                continue;
            }
            // the load's bracket closes right before an update of its index
            let pending = temps.open.as_ref().map(|(s, _)| s.clone());
            let closed = self.close_load(p, (body, &mut j), &mut temps);
            let closed = pending.filter(|_| closed);
            let byte = (&mut temps, &mut chain);
            let byte = self.crc_byte(p, (b, i), (&k, &state, &open), (body, &mut j), byte)?;
            let x = match byte {
                Some(x) => x,
                None => {
                    match self.crc(p, (b, i), (&k, &state, &open), (body, &mut j), &mut temps)? {
                        Some(x) => Some(x),
                        None => self.step(p, (b, i), &open, body, &mut j)?,
                    }
                }
            };
            self.bracket_rule(&temps, closed.as_ref(), x.as_deref())?;
        }
        if chain.is_some() {
            return Err(err("a byte step does not end in the body"));
        }
        // the open bracket closed, last
        if temps.open.is_some() && !self.close_load(p, (body, &mut j), &mut temps) {
            return Err(err("the load's bracket is not closed"));
        }
        self.zeros(h, &temps).map_err(|e| err(&e))?;
        if j != body.len() || rotated.len() != r.len() {
            return Err(err("the body has statements left over"));
        }
        // the exit test, on the state before the rotations
        match &down {
            Some(d) => self.down_exit(d, until).map_err(|e| err(&e))?,
            None => {
                let cond = self.read(p, c)?;
                if *until != if on { cond.clone() } else { ops::not(cond) } {
                    return Err(err("the exit test is not the branch's condition"));
                }
            }
        }
        // by the back edge, the rotations have run (`r`)
        let exit_cur = p.cur.clone();
        for (x, n) in &rotated {
            p.cur.insert(x.clone(), n.clone());
        }
        for phi in &blk.phis {
            let back = phi.incoming.iter().find(|(_, l)| l == label);
            let ok = match (back, p.env.get(&phi.name)) {
                (Some((LArg::Local(n), _)), Some(Loc::Var(v))) => p.cur.get(v) == Some(n),
                _ => false,
            };
            if !ok {
                return Err(err(&format!(
                    "the back edge's value of `%{}` is not in its ancilla",
                    phi.name
                )));
            }
        }
        p.cur = exit_cur;
        self.seen.push(crate::lift_struct_erase::Seen {
            k: k.clone(),
            state: state.clone(),
            temps: temps.zero_temps(),
            down: down.as_ref().map(|d| d.rem.clone()),
        });
        for v in &state {
            p.held.insert(v.clone(), p.cur[v].clone());
        }
        // (a countdown's counter is a state variable: it keeps its value)
        if down.is_none() {
            p.held.remove(&k);
        }
        Ok(exit)
    }

    /// The mark of iteration `j` of the unrolled loop at `head` (the
    /// rule table's template, `recant_lift::rules::mark`, its lemma
    /// [`lift_marks::mark`]) on a fresh counter, where the stated header
    /// must hold.
    pub(crate) fn mark(
        &mut self,
        p: &mut Path,
        (head, j): (&str, usize),
        stmts: &[Stmt],
        at: &mut usize,
    ) -> Result<(), String> {
        let s = self.next(stmts, at, "the mark")?;
        let k = match &s.kind {
            StmtKind::Loop { a, .. } => counter(a),
            _ => String::new(),
        };
        if *s != rules::mark(&k) || !self.fresh_ancilla(p, &k) {
            return Err(format!(
                "`%{head}` iteration {j}: not the mark on a fresh counter"
            ));
        }
        self.header(p, (head, Some(j)), &k, (None, None))?;
        p.written.insert(k.clone());
        p.held.remove(&k);
        self.once(lift_marks::mark())
    }

    /// The stop past an unrolling (`recant_lift::rules::stop`, its lemma
    /// [`lift_marks::stop`]) on an ancilla of no value: the path stops.
    pub(crate) fn stop(
        &mut self,
        p: &mut Path,
        stmts: &[Stmt],
        at: &mut usize,
    ) -> Result<(), String> {
        let s = self.next(stmts, at, "the stop")?;
        let v = match &s.kind {
            StmtKind::If { t, .. } => match t.first().map(|t| &t.kind) {
                Some(StmtKind::Update { x, .. }) => x.text.clone(),
                _ => String::new(),
            },
            _ => String::new(),
        };
        let ok = self.ancillas.contains(&v) && !self.value_vars.contains(&v);
        if *s != rules::stop(&v) || !ok {
            return Err("past the unrolling: not the stop".into());
        }
        p.stopped = true;
        self.once(lift_marks::stop())
    }

    /// Lemma `c`, once.
    fn once(&mut self, c: Result<crate::cert::Certificate, String>) -> Result<(), String> {
        let c = c?;
        self.lemmas.entry(c.query.clone()).or_insert(c);
        Ok(())
    }

    /// The block labelled `l`.
    fn target(&self, l: &str) -> Result<usize, String> {
        self.index.get(l).copied().ok_or(format!("no block `%{l}`"))
    }

    /// The stated header of the loop at block `b` with counter `k`: true
    /// at the top on `p` (and so by the back edge, the body writing only
    /// the state and the counter). A constant word is stated only at the
    /// variable `hoisted` set before the loop, as its word; a countdown
    /// only at the countdown variable of `left`, as its length.
    pub(crate) fn header(
        &mut self,
        p: &Path,
        (label, iteration): (&str, Option<usize>),
        k: &str,
        (hoisted, left): Stated<'_>,
    ) -> Result<usize, String> {
        let at = self.vars.iter().position(|v| *v == k);
        let hs: Vec<usize> = (0..self.l.headers.len())
            .filter(|j| {
                let h = &self.l.headers[*j];
                h.block == label && h.iteration == iteration && Some(h.counter) == at
            })
            .collect();
        let (&[j], Some(at)) = (hs.as_slice(), at) else {
            return Err(format!(
                "loop `%{label}`: {} headers state its counter",
                hs.len()
            ));
        };
        let h = &self.l.headers[j];
        if h.holds.len() != self.vars.len() || h.facts != p.facts {
            return Err(format!(
                "loop `%{label}`: the relation's store or facts are not the path's"
            ));
        }
        let inputs = self.l.inputs.len();
        for (i, (x, v)) in h.holds.iter().zip(&self.vars).enumerate() {
            let ok = match x {
                Holds::Count => i == at && left.is_none(),
                // (the counter is fresh: it holds no value)
                Holds::Value(n) => p.held.get(*v) == Some(n),
                Holds::Zero => i != at && i >= inputs && !p.written.contains(*v),
                Holds::Any => i != at,
                Holds::Const(c) => hoisted.is_some_and(|(kp, kl)| kp == *v && kl == c),
                Holds::Left(n) => left == Some((*v, n.as_str())),
            };
            if !ok {
                return Err(format!(
                    "loop `%{label}`: the relation states `{v}` as {x:?}"
                ));
            }
        }
        // a countdown is stated, at its variable
        if let Some((rem, len)) = left
            && !h.holds.contains(&Holds::Left(len.to_string()))
        {
            return Err(format!(
                "loop `%{label}`: the relation does not state the countdown `{rem}`"
            ));
        }
        self.met.push(j);
        Ok(j)
    }

    /// Instruction `(b, i)` of a loop body: an update of a state variable
    /// (the statement at `j`; the variable), or pure (`None`).
    fn step(
        &mut self,
        p: &mut Path,
        (b, i): (usize, usize),
        state: &HashSet<String>,
        body: &[Stmt],
        j: &mut usize,
    ) -> Result<Option<String>, String> {
        let ins = &self.f.blocks[b].insts[i];
        let rmw = crate::lift_rmw::triple(self.f, b, i).is_some();
        if matches!(ins.kind, crate::llvm_ir::Kind::Store { .. }) || rmw {
            // no history region indexed by the counter yet (#403), and a
            // read-modify-write's load is its store's (#432)
            return Err("a store at a run-time index in an in-place loop".into());
        }
        let Some(name) = &ins.name else {
            return Ok(None); // llvm.assume: a precondition of the reading
        };
        let m = lift_rules::matched(ins).map_err(|e| format!("`%{name}`: {e}"))?;
        let cited = self.l.rules.get(name).copied();
        if cited != Some(m.rule.name) {
            return Err(format!(
                "`%{name}`: the lifter cites {cited:?}, the rule is {}",
                m.rule.name
            ));
        }
        let even = crate::llvm_summary::even_at_top(self.f, b);
        let (c, updated) = match self.update_of(p, ins, &m, (state, &even), body.get(*j))? {
            Some((x, step)) => {
                *j += 1;
                p.cur.insert(x.clone(), name.clone());
                p.env.insert(name.clone(), Loc::Var(x.clone()));
                match m.rule.name {
                    "lshr" => (lift_rules::guarded_lemma(ins, &m, step), Some(x)),
                    _ => (lift_rules::update_lemma(ins, &m, step), Some(x)),
                }
            }
            None => {
                let loc = self.fold_pure(p, name, &m)?;
                p.env.insert(name.clone(), loc);
                (lift_rules::lemma(ins, &m), None)
            }
        };
        let c = c.map_err(|e| format!("`%{name}`: {e}"))?;
        self.lemmas.entry(c.query.clone()).or_insert(c);
        self.instances += 1;
        Ok(updated)
    }

    /// Instruction `(b, i)` of a loop body as a rotation under its even
    /// guard, against `r`'s next statement `s`: `lshr i32 u, 1` of a value
    /// `u` that state variable `x` (still open) holds now, where the loop
    /// goes on exactly when `u & 1 == 0` (the branch's condition is
    /// `icmp eq (and u, 1), 0` going on when true, or `icmp ne` going on
    /// when false), and `s` is exactly `x rotr= 1`. `r` runs only by the
    /// back edge, where `u` is even, so there `x` holds the instruction's
    /// value (its lemma: [`lift_rules::guarded_lemma`]); by the read
    /// discipline nothing else reads it. `x`, or `None` if it is not one.
    fn guarded(
        &mut self,
        p: &Path,
        (b, i): (usize, usize),
        open: &HashSet<String>,
        s: Option<&Stmt>,
    ) -> Result<Option<String>, String> {
        let blk = &self.f.blocks[b];
        let ins = &blk.insts[i];
        let (Some(name), Some(s)) = (&ins.name, s) else {
            return Ok(None);
        };
        let Kind::Bin {
            op,
            a: LArg::Local(u),
            b: LArg::Int(1),
            ..
        } = &ins.kind
        else {
            return Ok(None);
        };
        let x = match p.env.get(u) {
            Some(Loc::Var(x)) if open.contains(x) && p.cur.get(x) == Some(u) => x.clone(),
            _ => return Ok(None),
        };
        if op != "lshr"
            || ins.width != 32
            || *s != recant_lift::walk::update(UpdateOp::Rotr, &x, ops::lit(1))
        {
            return Ok(None);
        }
        if !crate::llvm_summary::evens(blk, &blk.label).contains(&LArg::Local(u.clone())) {
            return Ok(None);
        }
        let m = lift_rules::matched(ins).map_err(|e| format!("`%{name}`: {e}"))?;
        let cited = self.l.rules.get(name).copied();
        if cited != Some(m.rule.name) {
            return Err(format!(
                "`%{name}`: the lifter cites {cited:?}, the rule is {}",
                m.rule.name
            ));
        }
        let step = Step {
            op: UpdateOp::Rotr,
            u: 0,
            e: 1,
        };
        let c = lift_rules::guarded_lemma(ins, &m, step).map_err(|e| format!("`%{name}`: {e}"))?;
        self.lemmas.entry(c.query.clone()).or_insert(c);
        self.instances += 1;
        Ok(Some(x))
    }

    /// `s` as the in-place update of `ins` (matched as `m`): the state
    /// variable and the step, if it is one.
    fn update_of(
        &self,
        p: &Path,
        ins: &Ins,
        m: &lift_rules::Matched,
        (state, even): (&HashSet<String>, &[String]),
        s: Option<&Stmt>,
    ) -> Result<Option<(String, Step)>, String> {
        let Some(StmtKind::Update { op, x, e }) = s.map(|s| &s.kind) else {
            return Ok(None);
        };
        if ins.width != 32 || !state.contains(&x.text) {
            return Ok(None);
        }
        let a = |k: usize| &m.args[k].0;
        let mut cands = crate::lift_struct_update::steps(m);
        // a phi even at the loop's top (`llvm_summary::even_at_top`),
        // shifted while it still holds it: `u rotr 1` there
        if m.rule.name == "lshr"
            && *a(1) == LArg::Int(1)
            && matches!(a(0), LArg::Local(u) if even.contains(u))
        {
            cands.push(Step {
                op: UpdateOp::Rotr,
                u: 0,
                e: 1,
            });
        }
        for t in cands {
            let LArg::Local(u) = a(t.u) else { continue };
            let holds =
                p.env.get(u) == Some(&Loc::Var(x.text.clone())) && p.cur.get(&x.text) == Some(u);
            if t.op != *op || !holds {
                continue;
            }
            // (a self-update the lowering refuses too: R-CHK SelfUpdate)
            if *e == self.read(p, a(t.e))? && !ops::reads(e, &x.text) {
                return Ok(Some((x.text.clone(), t)));
            }
        }
        Ok(None)
    }
}

/// What a header may state beyond the path: a hoisted constant (its
/// variable and word) and a countdown (its variable and length).
type Stated<'a> = (Option<&'a (String, u32)>, Option<(&'a str, &'a str)>);

/// The variable `k` of an entry assertion `k == …` (else none).
fn counter(a: &Expr) -> String {
    match &a.kind {
        ExprKind::Bin(BinOp::Eq, x, _) => match &x.kind {
            ExprKind::Var(k) => k.text.clone(),
            _ => String::new(),
        },
        _ => String::new(),
    }
}
