//! The store loops of the structural lift check (#2039, [`crate::lift_struct`]):
//! a loop of [`crate::llvm_store_loop`]'s form lifted as one R-MIR loop
//! (`recant_lift::store_loop`). Trusted code, with the rest of the check.
//!
//! **What it checks.** The history fill ([`St::history_fill`]): right
//! after the shadows' fill, `z <=> m[h + j]` for each word `j` of each
//! history region, in array order, each `z` a fresh ancilla of no value,
//! so the region is 0 from there on (`z` held 0). The loop
//! ([`St::store_loop`]):
//!
//! `from k == 0 do k += 1; B; c ^= v; inv(B); c <=> m[s + i]; c <=>
//! m[h + i]; x += 1 loop skip until x_n == L`, where
//! - `k` is a fresh ancilla, the entry assertion exactly `k == 0`, the
//!   return part empty, the body's first statement exactly `k += 1`;
//! - the counters' ancillas `x` are their phis' (the entry edge's copies
//!   wrote them), distinct;
//! - `B` is the walk of the loop's blocks from `h` to the latch and of the
//!   latch's instructions, its stores left out, by the loop-free check
//!   (each instruction its rule, each branch its `if`, each unrolled
//!   iteration its mark), from the path at the top;
//! - one copy `c ^= v` per store, in order, `v` the read of its value at
//!   `B`'s end and `c` a fresh ancilla of no value;
//! - `inv(B)` is `B` inverted, by this crate's own `inv`;
//! - per store, `c <=> m[s + i]` and `c <=> m[h + i]` with `s + i` the
//!   store's own address (its base, length and index as the loop-free
//!   store's, `crate::lift_store`) and `h + i` the same index into its
//!   slice's history region, the index read from the counter's ancilla
//!   (`x`, or `x + j` for `add` of the counter and an integer `j`);
//! - one step `x += 1` per counter, in phi order; then nothing;
//! - the exit test `x_n == L`, `x_n` the exit counter's ancilla and `L`
//!   the read of the limit before the loop.
//!
//! **Why it is the LLVM loop.** By induction on the passes, at the top:
//! each counter's ancilla holds its phi; every ancilla `B` writes is 0
//! (fresh before the loop, and `inv(B)` gives back the store `B` started
//! from, core's inverse theorem: `B`, the copies and `inv(B)` leave
//! every variable but the carriers as the top had it, and touch no
//! data word but by loads); each carrier is 0; each history word the
//! store has not reached is 0. A pass then runs `B` as the loop-free check
//! reads it, so the carrier gets the stored value's word; the first
//! exchange is the loop-free store `h ^= v; h <=> m[s + i]` (its store and
//! history lemmas, `crate::lift_store`), so the shadow word gets the value
//! and the carrier the word it overwrote; the second puts that word into
//! the history region and takes the 0 there: the exit counter steps by 1
//! (the invariant lemma, `crate::lift_store_loop_lemma`), so its index
//! never repeats and no pass reaches a history word an earlier pass
//! reached. The steps make each ancilla hold its phi's back-edge value
//! (`add p, 1`), and the loop leaves exactly where LLVM's `icmp eq`
//! does. `k` counts the passes from 0, so the entry assertion holds on
//! entry only. The memory relation of `crate::lift_store` holds at every
//! word but the history regions', which no load and no copy reads (their
//! addresses are inside their arrays and shadows by the bound lemmas).
//!
//! The lifter's header of the loop must hold at the top on the path to
//! it (`crate::lift_loop`'s check): every variable `B` writes is 0 there
//! by the back edge too.

use crate::lift_struct_path::{Loc, Path, St, xor};
use crate::llvm_ir::Kind;
use crate::llvm_store_loop::StoreLoop;
use recant_ast::ast::{BinOp, Expr, ExprKind, MemOp, Name, Stmt, StmtKind, UpdateOp};
use recant_ast::span::Span;
use recant_lift::ops;
use recant_lift::walk::update;

fn exch(x: &str, e: Expr) -> Stmt {
    Stmt {
        kind: StmtKind::Mem {
            op: MemOp::Exch,
            x: Name {
                text: x.to_string(),
                span: Span::default(),
            },
            e,
        },
        span: Span::default(),
    }
}

impl St<'_> {
    /// The history fill of `body` from `at` (module documentation).
    pub(crate) fn history_fill(
        &self,
        p: &mut Path,
        body: &[Stmt],
        at: &mut usize,
    ) -> Result<(), String> {
        let Some(m) = &self.f.memory else {
            return Ok(());
        };
        for a in &m.arrays {
            let Some(h) = a.history else { continue };
            for j in 0..a.len() {
                let s = body.get(*at).ok_or("no statement for the history fill")?;
                let z = match &s.kind {
                    StmtKind::Mem { x, .. } => x.text.clone(),
                    _ => String::new(),
                };
                if *s != exch(&z, ops::lit(h + j)) || !self.no_value(p, &z) {
                    return Err(format!(
                        "the history fill of `%{}` is not `z <=> m[{}]` on a fresh ancilla",
                        a.name,
                        h + j
                    ));
                }
                p.written.insert(z);
                *at += 1;
            }
        }
        Ok(())
    }

    /// The store loop `sl` against the next statement, then its exit
    /// edge's copies; the block it exits to.
    pub(crate) fn store_loop(
        &mut self,
        p: &mut Path,
        sl: &StoreLoop,
        stmts: &[Stmt],
        at: &mut usize,
    ) -> Result<usize, String> {
        let label = self.f.blocks[sl.header].label.clone();
        let err = |m: &str| format!("store loop `%{label}`: {m}");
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
        let k = match &a.kind {
            ExprKind::Bin(BinOp::Eq, x, _) => match &x.kind {
                ExprKind::Var(k) => k.text.clone(),
                _ => String::new(),
            },
            _ => String::new(),
        };
        if *a != ops::bin(BinOp::Eq, ops::var(&k), ops::lit(0)) || !self.fresh_ancilla(p, &k) {
            return Err(err(
                "the entry assertion is not `k == 0` of a fresh counter",
            ));
        }
        if !r.is_empty() || body.first() != Some(&update(UpdateOp::Add, &k, ops::lit(1))) {
            return Err(err(
                "the return part is not empty, or the counter does not step by 1 first",
            ));
        }
        let mut carried = Vec::new();
        for c in &sl.counters {
            match p.env.get(&c.phi) {
                Some(Loc::Var(v)) if p.held.get(v) == Some(&c.phi) && !carried.contains(v) => {
                    carried.push(v.clone())
                }
                _ => {
                    return Err(err(&format!(
                        "the counter `%{}` is not in an ancilla of its own",
                        c.phi
                    )));
                }
            }
        }
        self.header(p, (&label, None), &k, (None, None))?;
        p.written.insert(k.clone());
        let mut q = p.clone();
        let mut j = 1;
        self.pass = Some(sl.header);
        let walked = self.region(&mut q, sl.header, Some(sl.latch), body, &mut j);
        self.pass = None;
        walked?;
        let mut i = 0;
        while i < self.f.blocks[sl.latch].insts.len() {
            if sl.stores.iter().any(|s| s.at == i) {
                i += 1;
                continue;
            }
            self.wide_before(&q, (sl.latch, i), j);
            i += self.inst(&mut q, sl.latch, i, body, &mut j)?;
            self.wide_after(&q, (sl.latch, i), body, j);
        }
        let pass = body[1..j].to_vec();
        let mut carriers = Vec::new();
        for st in &sl.stores {
            let Kind::Store { val, .. } = &self.f.blocks[sl.latch].insts[st.at].kind else {
                return Err(err("a store is not a run-time store"));
            };
            let s = body.get(j).ok_or(err("no copy of a stored value"))?;
            let c = match &s.kind {
                StmtKind::Update { x, .. } => x.text.clone(),
                _ => String::new(),
            };
            let v = self.read(&q, val)?;
            if *s != xor(&c, v.clone())
                || !self.no_value(&q, &c)
                || carriers.contains(&c)
                || ops::reads(&v, &c)
            {
                return Err(err(
                    "a stored value's copy is not `c ^= v` into a fresh carrier",
                ));
            }
            carriers.push(c);
            j += 1;
        }
        for x in carriers.iter().chain([&k]) {
            if crate::lift_struct::mentions(&pass, x, &|e| ops::reads(e, x)) {
                return Err(err(&format!("the pass mentions `{x}`")));
            }
        }
        let undo = crate::lift_cfg::inv(&pass)?;
        if body.get(j..j + undo.len()) != Some(&undo[..]) {
            return Err(err("the pass is not undone by its inverse"));
        }
        j += undo.len();
        let m = self.f.memory.as_ref().ok_or(err("no memory"))?;
        for (st, c) in sl.stores.iter().zip(&carriers) {
            let Kind::Store {
                array, base, len, ..
            } = &self.f.blocks[sl.latch].insts[st.at].kind
            else {
                return Err(err("a store is not a run-time store"));
            };
            let arr = &m.arrays[*array];
            let (Some(s0), Some(h0)) = (arr.shadow, arr.history) else {
                return Err(err(&format!(
                    "`%{}` has no shadow or no history region",
                    arr.name
                )));
            };
            let x = match st.plus {
                0 => ops::var(&carried[st.counter]),
                n => ops::bin(
                    BinOp::Add,
                    ops::var(&carried[st.counter]),
                    ops::lit(n as u32),
                ),
            };
            let x = match st.scale {
                1 => x,
                2 => ops::bin(BinOp::Shl, x, ops::lit(1)),
                _ => return Err(err("bad store scale")),
            };
            let hist = base
                .checked_sub(s0)
                .ok_or(err("a store below its shadow"))?
                + h0;
            let want = [
                exch(
                    c,
                    recant_lift::store::bounded_address(*base, *len, x.clone()),
                ),
                exch(c, recant_lift::store::bounded_address(hist, *len, x)),
            ];
            if body.get(j..j + 2) != Some(&want[..]) {
                return Err(err(
                    "a store is not its two exchanges, into the shadow, then the history region",
                ));
            }
            j += 2;
            for c in crate::lift_store::lemmas(self.f, &self.f.blocks[sl.latch].insts[st.at])? {
                self.lemmas.entry(c.query.clone()).or_insert(c);
            }
            self.instances += 1;
        }
        for x in &carried {
            if body.get(j) != Some(&update(UpdateOp::Add, x, ops::lit(1))) {
                return Err(err(&format!("`{x}` does not step by 1 at the end")));
            }
            j += 1;
        }
        if j != body.len() {
            return Err(err("the body has statements left over"));
        }
        let limit = self.read(p, &sl.limit)?;
        if *until != ops::bin(BinOp::Eq, ops::var(&carried[sl.test]), limit) {
            return Err(err(
                "the exit test is not the exit counter's ancilla equal to the limit",
            ));
        }
        for c in crate::lift_store_loop_lemma::lemmas(self.f, sl)? {
            self.lemmas.entry(c.query.clone()).or_insert(c);
        }
        p.written.extend(q.written);
        p.written.extend(carriers);
        for (c, x) in sl.counters.iter().zip(&carried) {
            p.held.remove(x);
            p.env.remove(&c.phi);
        }
        p.held.remove(&k);
        self.copies(p, (sl.latch, sl.exit), stmts, at)?;
        Ok(sl.exit)
    }
}
