//! Loops: a block that jumps to itself becomes
//! `from k == 0 do k += 1; U loop skip until c`, where `k` is a fresh
//! iteration counter (zero on entry, at least 1 on every return, so the
//! entry assertion holds exactly on entry), `U` updates the loop's state
//! in place and `c` is the exit condition. The loop's phis are its state:
//! each gets one ancilla, set on the entry edge and then changed only by
//! reversible updates. No per-iteration history is kept, so the loop costs
//! no garbage; the price is the restriction below.
//!
//! The body is read in order. An instruction is an *update* of state
//! variable `x` when it is a 32-bit `add`, `xor` (either operand), `sub`
//! (first operand) or a rotation `fshl`/`fshr(u, u, n)` of a value `u`
//! that `x` holds now and that nothing after the instruction reads (no
//! later instruction of the body, no phi, no terminator, no other block):
//! it becomes `x += e`, `x ^= e`, `x -= e`, `x rotl= n` or `x rotr= n`, with
//! `e` the other operand, which must not read `x`. Any other instruction is
//! *pure*: it has no variable, and each reader inlines its expression.
//! Every read checks that the variable it reads still holds the value it
//! wants (a value is current until its variable is next updated); at the
//! end of the body each state variable must hold its phi's value for the
//! back edge. A body that fails any check is [`Error::NotInPlace`], never a
//! wrong lift.
//!
//! A reflected-CRC body (`crc`, `crc_byte`) has clean temporaries
//! (`temps`). When two or more of its steps share the polynomial's `k`,
//! `kp ^= k` sets `kp` right before the loop and gives it back its 0
//! right after it (#777): the header states it `Holds::Const(k)`, and the
//! path loses it after the loop. A byte loaded only for one byte chain
//! goes straight into the chain's state variable (`crc_byte`).
//!
//! An erased slice loop takes the countdown form (#787): `rem ^= len` right
//! before the loop (and before `kp ^= k`), then `from i == 0 do rem -= 1;
//! U loop skip until rem == 0`, `i` the counter phi's ancilla (0 on entry,
//! the passes done by the back edge). At the top `rem` is `len - i`
//! (`Holds::Left`), so the exit is a test of zero and `rem` leaves the loop
//! 0. The lifter walks again in this form only once a closed-form erase
//! holds for the loop (`crate::embed`).

use crate::cfg::Use;
use crate::error::Error;
use crate::llvm::{Bin, Op, Operand, Pred, Term};
use crate::ops::{self, Arg};
use crate::relation::Top;
use crate::walk::{Bind, Role, Walk, stmt, update};
use recant_syntax::ast::{BinOp, Stmt, StmtKind, UpdateOp};
use std::collections::HashMap;

mod crc;
mod crc_byte;
mod temps;

/// Where a value of a loop body lives.
pub(crate) enum Loc {
    /// In this state variable, until the variable is updated again.
    Version(String),
    /// Nowhere: instruction `i` of the body, inlined at each read.
    Pure(usize),
}

/// A loop's state: during the walk of its body, then its final state for
/// the reads after the loop.
pub(crate) struct LoopCtx {
    /// The loop's block.
    pub(crate) block: usize,
    /// The value each state variable holds now.
    cur: HashMap<String, String>,
    /// Where each value of the body (phis included) lives.
    pub(crate) loc: HashMap<String, Loc>,
}

impl Walk<'_> {
    /// Read value `n` of the loop `c`.
    pub(crate) fn read_loop(&self, n: &str, c: &LoopCtx) -> Result<Arg, Error> {
        let blk = &self.f.blocks[c.block];
        match c.loc.get(n) {
            Some(Loc::Version(x)) if c.cur.get(x).is_some_and(|v| v == n) => Ok(Arg {
                e: ops::var(x),
                k: None,
            }),
            Some(Loc::Version(x)) => Err(self.not_in_place(
                c.block,
                blk.term_line,
                format!("`%{n}` is read after `{x}`, which held it, was updated"),
            )),
            Some(Loc::Pure(i)) => Ok(Arg {
                e: self.expr(&blk.insts[*i], Some(c))?,
                k: None,
            }),
            None => Err(Error::Internal(format!(
                "`%{n}` is not a value of the loop"
            ))),
        }
    }

    /// A [`Error::NotInPlace`] of the loop at block `block`, which the
    /// lifter then tries to unroll (`Walk::retry`).
    pub(crate) fn not_in_place(&self, block: usize, line: usize, msg: String) -> Error {
        self.retry.set(Some(block));
        Error::NotInPlace {
            func: self.f.name.clone(),
            line,
            msg,
        }
    }

    /// The statements of self-looping block `b` (its loop, between
    /// `kp ^= k` and `kp ^= k` when it hoists `k`), and the block it
    /// exits to.
    pub(crate) fn lift_loop(&mut self, b: usize) -> Result<(Vec<Stmt>, usize), Error> {
        let f = self.f;
        let blk = &f.blocks[b];
        // a counter of its own for each loop emitted (a block emitted in
        // two arms is two loops), so the counter names the loop; or, in
        // the countdown form, `rem` and the counter phi's ancilla `i`
        let down = self
            .down
            .clone()
            .filter(|(phi, _)| self.var_of.contains_key(phi));
        let k = match &down {
            Some(_) => self.aux_for(
                &format!("rem.{}.{}", blk.label, self.loops.len()),
                Role::Down,
            ),
            None => self.aux_for(
                &format!("k.{}.{}", blk.label, self.loops.len()),
                Role::Counter,
            ),
        };
        let down = down.map(|(phi, len)| (self.var_of[&phi].clone(), len));
        // the body's clean temporaries (`temps`); `kp` is set before the
        // loop, so its top states `Holds::Const(k)` for it
        let mut temps = temps::Temps::default();
        let pre = self.hoist(b, &mut temps);
        if let Some((kp, k)) = &temps.kp {
            self.path.wrote_const(kp, *k);
        }
        self.tops.push(Top {
            block: blk.label.clone(),
            iteration: None,
            counter: down.as_ref().map_or(&k, |(i, _)| i).clone(),
            left: down.as_ref().map(|(_, len)| (k.clone(), len.clone())),
            path: self.path.clone(),
        });
        let mut ctx = LoopCtx {
            block: b,
            cur: HashMap::new(),
            loc: HashMap::new(),
        };
        for p in &blk.phis {
            if p.width == 64 {
                return Err(self.not_in_place(
                    b,
                    p.line,
                    format!("64-bit phi `%{}` is not updated in place", p.name),
                ));
            }
            let x = self.var_for(&p.name, Role::Carried);
            self.mutable.insert(x.clone());
            ctx.cur.insert(x.clone(), p.name.clone());
            ctx.loc.insert(p.name.clone(), Loc::Version(x));
        }
        let mut body = vec![match &down {
            Some(_) => update(UpdateOp::Sub, &k, ops::lit(1)),
            None => update(UpdateOp::Add, &k, ops::lit(1)),
        }];
        // the guarded rotations, run after the exit test (the loop's `r`)
        let mut back = Vec::new();
        let mut frozen: Vec<String> = Vec::new();
        let mut next = HashMap::new();
        // the byte chain taken (`crc_byte`), until its step 7
        let mut byte: Option<crc_byte::Chain> = None;
        for (i, inst) in blk.insts.iter().enumerate() {
            if inst.width == 64 || inst.arg_width == 64 {
                return Err(self.not_in_place(
                    b,
                    inst.line,
                    format!(
                        "64-bit instruction `%{}` is not updated in place",
                        inst.name
                    ),
                ));
            }
            if let Op::Store(a, ..) = inst.op {
                if self.f.memory.as_ref().is_some_and(|m| m.arrays[a].slice) {
                    return Err(self.not_in_place(
                        b,
                        inst.line,
                        "a store into a mutable slice".into(),
                    ));
                }
                return Err(crate::store::in_loop(&self.f.name, inst.line));
            }
            if let Op::Call(callee, _) = &inst.op {
                // a call site is no update in place: the loop is unrolled
                // when its trips are bounded (`crate::scall`, #1026)
                let msg = format!("the call `%{}` of `@{callee}` is not in place", inst.name);
                return Err(self.not_in_place(b, inst.line, msg));
            }
            self.rules
                .insert(inst.name.clone(), crate::rules::name(&inst.op));
            if self.skip_direct((b, i), &mut ctx, &byte) {
                continue;
            }
            let walked = (&mut temps, &mut body, &mut byte);
            if let Op::Load(a, off, x) = &inst.op
                && self.open_load((b, i), (*a, *off, x), (&mut ctx, &frozen), walked)?
            {
                continue;
            }
            if let Some(x) = self.guarded(b, i, &ctx, &frozen) {
                back.push(
                    self.at
                        .place(update(UpdateOp::Rotr, &x, ops::lit(1)), inst.line),
                );
                frozen.push(x.clone());
                next.insert(x.clone(), inst.name.clone());
                ctx.loc.insert(inst.name.clone(), Loc::Version(x));
                continue;
            }
            let walked = (&frozen[..], &mut temps, &mut body);
            if self.crc_byte((b, i), &mut ctx, walked, &mut byte) {
                continue;
            }
            if let Some((x, d, sh)) = self.crc(b, i, &ctx, (&frozen, &temps.barred()))? {
                temps.close(Some(&x), &mut ctx, &mut body);
                let t = self.crc_temp(b, &mut temps);
                let steps = crate::rules::crc_step(&x, &t, d, temps.k(sh.k));
                body.extend(steps.into_iter().map(|s| self.at.place(s, inst.line)));
                ctx.cur.insert(x.clone(), inst.name.clone());
                ctx.loc.insert(inst.name.clone(), Loc::Version(x));
                continue;
            }
            match self.chain(b, i, &ctx)? {
                Some((x, ..)) if frozen.contains(&x) => {
                    return Err(self.not_in_place(
                        b,
                        blk.term_line,
                        format!("`{x}` is updated after its guarded rotation"),
                    ));
                }
                Some((x, op, e)) => {
                    temps.close(Some(&x), &mut ctx, &mut body);
                    body.push(self.at.place(update(op, &x, e), inst.line));
                    ctx.cur.insert(x.clone(), inst.name.clone());
                    ctx.loc.insert(inst.name.clone(), Loc::Version(x));
                }
                None => {
                    ctx.loc.insert(inst.name.clone(), Loc::Pure(i));
                }
            }
        }
        if byte.is_some() {
            let msg = "a byte chain does not end in the body".to_string();
            return Err(self.not_in_place(b, blk.term_line, msg));
        }
        // the open bracket closed, last
        temps.close(None, &mut ctx, &mut body);
        temps.leave(&mut ctx);
        // by the back edge each rotated variable holds its rotation
        for (x, v) in &ctx.cur {
            next.entry(x.clone()).or_insert_with(|| v.clone());
        }
        for p in &blk.phis {
            let back = p.incoming.iter().find(|(_, l)| *l == blk.label);
            let x = &self.var_of_phi(&ctx, &p.name);
            let ok = match back {
                Some((Operand::Local(n), _)) => next.get(x) == Some(n),
                _ => false,
            };
            if !ok {
                return Err(self.not_in_place(
                    b,
                    p.line,
                    format!(
                        "the next value of `%{}` is not an in-place update of it",
                        p.name
                    ),
                ));
            }
        }
        let Term::CondBr(c, t, e) = &blk.term else {
            return Err(self.refuse(format!("loop `%{}` has no exit", blk.label)));
        };
        let (t, e) = (self.cfg.index[t], self.cfg.index[e]);
        let cond = self.read(c, Some(&ctx))?.e;
        let (until, exit) = match (t == b, e == b) {
            (false, true) => (cond, t),
            (true, false) => (ops::not(cond), e),
            _ => return Err(self.refuse(format!("loop `%{}` has no exit", blk.label))),
        };
        let mut out: Vec<Stmt> = Vec::new();
        let (a, until) = match &down {
            // `i` is 0 on entry and the passes done by the back edge, and
            // the loop leaves when `rem = len - (i + 1)` is 0
            Some((i, len)) if exit == t => {
                let len = self.read(&Operand::Local(len.clone()), None)?.e;
                out.push(update(UpdateOp::Xor, &k, len));
                (ops::var(i), ops::bin(BinOp::Eq, ops::var(&k), ops::lit(0)))
            }
            Some(_) => return Err(self.refuse(format!("loop `%{}` leaves on false", blk.label))),
            None => (ops::var(&k), until),
        };
        let s = stmt(StmtKind::Loop {
            a: ops::bin(BinOp::Eq, a, ops::lit(0)),
            b: body,
            r: back,
            c: until,
        });
        out.extend(pre);
        out.push(self.at.place(s, blk.term_line));
        // after the loop: `kp` given back its 0 (written, so a later top
        // states it `Any`), each state variable holds the loop's last
        // value, and the counter the number of iterations
        if let Some((kp, kl)) = &temps.kp {
            out.push(update(UpdateOp::Xor, kp, ops::lit(*kl)));
            self.path.lost(kp);
        }
        for (x, v) in &ctx.cur {
            self.path.wrote(x, v);
        }
        self.path.lost(&k);
        let names: Vec<String> = ctx.loc.keys().cloned().collect();
        self.loops.push(ctx);
        for n in names {
            self.env.insert(n, Bind::Loop(self.loops.len() - 1));
        }
        Ok((out, exit))
    }

    /// Instruction `i` of loop block `b` as a rotation under its even
    /// guard: `lshr i32 u, 1` of a value `u` that state variable `x` holds
    /// now (and not rotated yet), whose one use is the back edge's phi of
    /// `x`, where the loop goes on exactly when `u & 1 == 0`. There
    /// `lshr u, 1` is `u rotr 1`, so it is `x rotr= 1` in the loop's `r`,
    /// which runs only on the back edge. `x` (`None` if it is not one).
    fn guarded(&self, b: usize, i: usize, ctx: &LoopCtx, frozen: &[String]) -> Option<String> {
        let blk = &self.f.blocks[b];
        let inst = &blk.insts[i];
        let Op::Bin(Bin::Lshr, Operand::Local(u), Operand::Const(1)) = &inst.op else {
            return None;
        };
        let Some(Loc::Version(x)) = ctx.loc.get(u) else {
            return None;
        };
        if inst.width != 32 || ctx.cur.get(x) != Some(u) || frozen.contains(x) {
            return None;
        }
        // the one use: the back edge's phi of `x`
        let phi = blk
            .phis
            .iter()
            .find(|p| matches!(ctx.loc.get(&p.name), Some(Loc::Version(y)) if y == x))?;
        let back = phi.incoming.iter().find(|(_, l)| *l == blk.label)?;
        let only = self
            .cfg
            .uses
            .get(&inst.name)
            .is_some_and(|us| us.len() == 1 && us[0] == Use::Other(b));
        if back.0 != Operand::Local(inst.name.clone()) || !only {
            return None;
        }
        let Term::CondBr(Operand::Local(c), t, _) = &blk.term else {
            return None;
        };
        let on = self.cfg.index[t] == b;
        (self.even(b, c, u) == Some(on)).then(|| x.clone())
    }

    /// Is `c` (a value of block `b`) `icmp eq (and u, 1), 0` (`Some(true)`)
    /// or `icmp ne (and u, 1), 0` (`Some(false)`)?
    fn even(&self, b: usize, c: &str, u: &str) -> Option<bool> {
        let insts = &self.f.blocks[b].insts;
        let def = |n: &str| insts.iter().find(|i| i.name == n);
        let ci = def(c)?;
        let (eq, a) = match &ci.op {
            Op::Icmp(Pred::Eq, Operand::Local(a), Operand::Const(0)) => (true, a),
            Op::Icmp(Pred::Ne, Operand::Local(a), Operand::Const(0)) => (false, a),
            _ => return None,
        };
        let ai = def(a)?;
        let one = |x: &Operand, y: &Operand| {
            *x == Operand::Local(u.to_string()) && *y == Operand::Const(1)
        };
        match &ai.op {
            Op::Bin(Bin::And, x, y) if ai.width == 32 && (one(x, y) || one(y, x)) => Some(eq),
            _ => None,
        }
    }

    /// The phis of loop block `b` that are even at its top: each one's
    /// value by every edge into `b` is even where the edge is taken (by
    /// [`Walk::evens`] of the edge's branch).
    fn even_at_top(&self, b: usize) -> Vec<String> {
        let label = &self.f.blocks[b].label;
        self.f.blocks[b]
            .phis
            .iter()
            .filter(|p| {
                !p.incoming.is_empty()
                    && p.incoming.iter().all(|(v, from)| {
                        let pb = self.cfg.index[from];
                        self.evens(pb, label).iter().any(|e| e == v)
                    })
            })
            .map(|p| p.name.clone())
            .collect()
    }

    /// The values that are even when block `p` branches to `to`: its
    /// condition is `icmp eq (and w, 1), 0` taken to `to` when true (or
    /// `icmp ne` when false), and `w` is such a value or `or x, y` of two.
    fn evens(&self, p: usize, to: &str) -> Vec<Operand> {
        let blk = &self.f.blocks[p];
        let Term::CondBr(Operand::Local(c), t, e) = &blk.term else {
            return Vec::new();
        };
        let def = |n: &str| blk.insts.iter().find(|i| i.name == n);
        let (pred, a) = match def(c).map(|i| &i.op) {
            Some(Op::Icmp(pred, Operand::Local(a), Operand::Const(0))) => (*pred, a),
            _ => return Vec::new(),
        };
        let taken = matches!(
            (pred, t == to, e == to),
            (Pred::Eq, true, false) | (Pred::Ne, false, true)
        );
        let w = match def(a) {
            Some(i) if i.width == 32 => match &i.op {
                Op::Bin(Bin::And, w, Operand::Const(1))
                | Op::Bin(Bin::And, Operand::Const(1), w) => w,
                _ => return Vec::new(),
            },
            _ => return Vec::new(),
        };
        let Operand::Local(wn) = w else {
            return Vec::new();
        };
        match def(wn).map(|i| &i.op) {
            Some(Op::Bin(Bin::Or, x, y)) if taken => vec![x.clone(), y.clone()],
            _ if taken => vec![w.clone()],
            _ => Vec::new(),
        }
    }

    fn var_of_phi(&self, ctx: &LoopCtx, phi: &str) -> String {
        match ctx.loc.get(phi) {
            Some(Loc::Version(x)) => x.clone(),
            _ => String::new(),
        }
    }

    /// Instruction `i` of loop block `b` as an in-place update: the state
    /// variable, the operator and the operand expression; `None` if it is
    /// pure.
    fn chain(
        &self,
        b: usize,
        i: usize,
        ctx: &LoopCtx,
    ) -> Result<Option<(String, UpdateOp, recant_syntax::ast::Expr)>, Error> {
        let inst = &self.f.blocks[b].insts[i];
        if inst.width != 32 {
            return Ok(None);
        }
        let mut cands = crate::straight::candidates(&inst.op);
        // a phi even at the top, shifted: there `lshr u, 1` is `u rotr 1`
        if let Op::Bin(Bin::Lshr, x @ Operand::Local(u), y @ Operand::Const(1)) = &inst.op
            && self.even_at_top(b).contains(u)
        {
            cands.push((x, y, UpdateOp::Rotr));
        }
        for (u, e, op) in cands {
            let Operand::Local(u) = u else { continue };
            let Some(Loc::Version(x)) = ctx.loc.get(u) else {
                continue;
            };
            if ctx.cur.get(x) != Some(u) || !self.dies_at(u, b, i) {
                continue;
            }
            let e = self.read(e, Some(ctx))?.e;
            if ops::reads(&e, x) {
                continue;
            }
            return Ok(Some((x.clone(), op, e)));
        }
        Ok(None)
    }

    /// Is instruction `i` of block `b` the last reader of `u`?
    pub(crate) fn dies_at(&self, u: &str, b: usize, i: usize) -> bool {
        self.cfg.uses.get(u).is_none_or(|us| {
            us.iter()
                .all(|x| matches!(*x, Use::Inst(bb, j) if bb == b && j <= i))
        })
    }
}
