//! The countdown form of an in-place slice loop (#787) in the structural
//! lift check ([`crate::lift_loop`]): `rem ^= len` right before the loop
//! (and before a hoisted `kp ^= k`), then `from i == 0 do rem -= 1; U
//! loop R until rem == 0` (`recant_lift::inplace`). Trusted code, pinned
//! by the `lift_loop_down` tests.
//!
//! **What it checks.** The block is a slice loop by the checker's own
//! reading ([`crate::lift_load_loop::counter`]: a counter phi `%i`, 0 by
//! every edge from outside, `%n = add i32 %i, 1` by the back edge, leaving
//! when `icmp eq %n, %len` is true); the lifter's stated pass count is
//! never read. Then
//! - `rem` is a fresh ancilla and the statement before the loop is exactly
//!   `rem ^= len`, the read of `%len`: `rem` is `len` on entry;
//! - the entry assertion is exactly `i == 0` for the ancilla that holds
//!   `%i` (on the path, from the checker's own environment): `i` is 0 on
//!   entry and, a counter from 0 by 1, the passes done by the back edge,
//!   not 0 under `pre_*count` (as the counter `k` of the other form);
//! - the body's first statement is exactly `rem -= 1`, and no other
//!   statement of the body or of `R` writes `rem`;
//! - the exit test is exactly `rem == 0`.
//!
//! So at every arrival at the top `rem = len - i` (the header's
//! `Holds::Left`): on entry `len - 0`; a pass takes 1 from `rem` and steps
//! `i` to `%n = i + 1`. The lemma ([`crate::lift_erase_loop::down_lemma`])
//! proves on free words that the invariant is kept and that the exit test
//! `rem - 1 == 0` is the branch's condition `i + 1 == len`, so the run
//! leaves the loop when LLVM does, `rem` 0 and `i` the length.

use crate::lift_load_loop::counter;
use crate::lift_struct_path::{Loc, Path, St};
use crate::llvm_ir::Arg as LArg;
use recant_ast::ast::{BinOp, Expr, ExprKind, Stmt, StmtKind, UpdateOp};
use recant_lift::ops;
use recant_lift::walk::update;

/// A countdown loop met: its countdown, its counter (the ancilla of the
/// counter phi) and the slice's length parameter.
pub(crate) struct Down {
    pub(crate) rem: String,
    pub(crate) i: String,
    pub(crate) len: String,
}

/// Does a statement of `body` write `v`, at any depth?
fn writes(body: &[Stmt], v: &str) -> bool {
    body.iter().any(|s| match &s.kind {
        StmtKind::Update { x, .. } | StmtKind::Mem { x, .. } => x.text == v,
        StmtKind::Park { x, .. }
        | StmtKind::Wake { x, .. }
        | StmtKind::Burn(x)
        | StmtKind::InExch(x)
        | StmtKind::InEnd(x) => x.text == v,
        StmtKind::Swap(a, b) => a.text == v || b.text == v,
        StmtKind::If { t, f, .. } => writes(t, v) || writes(f, v),
        StmtKind::Loop { b, r, .. } => writes(b, v) || writes(r, v),
        StmtKind::OutCommit(_) | StmtKind::Skip | StmtKind::Call(_) | StmtKind::Uncall(_) => false,
    })
}

impl St<'_> {
    /// The countdown's `rem ^= len` at `*at`, before the loop of block
    /// `b`: the loop met (module doc), or `None` when the statement is no
    /// `x ^= e` of a non-literal `e` (the other form). Such a statement
    /// before a loop that is no slice loop is refused.
    pub(crate) fn down_pre(
        &self,
        p: &mut Path,
        b: usize,
        stmts: &[Stmt],
        at: &mut usize,
    ) -> Result<Option<Down>, String> {
        let Some(StmtKind::Update {
            op: UpdateOp::Xor,
            x,
            e,
        }) = stmts.get(*at).map(|s| &s.kind)
        else {
            return Ok(None);
        };
        if matches!(e.kind, ExprKind::Lit(_)) {
            return Ok(None);
        }
        let err = |m: &str| format!("loop `%{}`: {m}", self.f.blocks[b].label);
        let Some(c) = counter(self.f, b) else {
            return Err(err("a countdown before no counter of a slice loop"));
        };
        let Some(Loc::Var(i)) = p.env.get(&c.i).cloned() else {
            return Err(err("the counter phi is not in an ancilla"));
        };
        let len = self.read(p, &LArg::Local(c.len.clone()))?;
        if *e != len || !self.fresh_ancilla(p, &x.text) || x.text == i {
            return Err(err(
                "the countdown is not a fresh ancilla set to the slice's length",
            ));
        }
        *at += 1;
        p.written.insert(x.text.clone());
        Ok(Some(Down {
            rem: x.text.clone(),
            i,
            len: c.len,
        }))
    }

    /// The countdown loop's entry assertion `a`, body `body` and `r`
    /// (module doc).
    pub(crate) fn down_entry(
        &self,
        d: &Down,
        a: &Expr,
        body: &[Stmt],
        r: &[Stmt],
    ) -> Result<(), String> {
        if *a != ops::bin(BinOp::Eq, ops::var(&d.i), ops::lit(0)) {
            return Err("the entry assertion is not `i == 0` of the slice's counter phi".into());
        }
        if body.first() != Some(&update(UpdateOp::Sub, &d.rem, ops::lit(1))) {
            return Err("the countdown does not step by 1 first".into());
        }
        if writes(&body[1..], &d.rem) || writes(r, &d.rem) {
            return Err("the loop writes the countdown again".into());
        }
        Ok(())
    }

    /// The countdown loop's exit test `until` (module doc), and its lemma.
    pub(crate) fn down_exit(&mut self, d: &Down, until: &Expr) -> Result<(), String> {
        if *until != ops::bin(BinOp::Eq, ops::var(&d.rem), ops::lit(0)) {
            return Err("the exit test is not `rem == 0`".into());
        }
        let c = crate::lift_erase_loop::down_lemma(1)?;
        self.lemmas.entry(c.query.clone()).or_insert(c);
        Ok(())
    }
}
