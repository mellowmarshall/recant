//! Straight-line updates in place (#258): outside loops, an instruction
//! that overwrites a dead predecessor through a reversible operation
//! becomes an update of the predecessor's variable, with no ancilla of its
//! own.
//!
//! **The rule.** Instruction `i` of block `b`, `%v = op(u, e)`, is lifted
//! as `x op= e'` (`e'` the read of `e`) when all of these hold:
//! - it is 32 bits wide — or, for `xor` only, any width below 32 (#682:
//!   bitwise XOR cannot carry across the width boundary, so when both
//!   operands are held zero-extended below `2^w`, the 32-bit `x ^= e'`
//!   result is exact and stays below `2^w`) — and `op` is one of the
//!   reversible forms of [`candidates`]: `add` (either operand is `u`),
//!   `xor` (either), `sub` (the first), or a rotation `fshl`/`fshr(u, u, n)`;
//!   they become `x += e'`, `x ^= e'`, `x -= e'`, `x rotl= n` and
//!   `x rotr= n`. Each is a bijection of `x` for every fixed `e'`. A
//!   multiplication is not one of them: R-MIR has no multiplying update
//!   (`x * odd` stays Bennett), and `and`, `or` and the shifts lose bits;
//! - `u` is held by variable `x` (an input or the ancilla of an earlier
//!   value, never a loop's state variable, which only its loop updates);
//! - `u` is dead after the instruction: every use of `u` is an instruction
//!   of block `b` at or before `i` (no later instruction, no phi, no
//!   terminator, no other block; `Cfg::uses`). So nothing reads `x` as `u`
//!   again, and `x` holds `%v` from here on;
//! - `e'` does not read `x` (an update whose operand reads its own
//!   variable is no bijection, and R-MIR refuses it: `R-CHK SelfUpdate`).
//!   In `add u, u` both operands are `u`: it is not dead at the update's
//!   read of `e`, so it stays Bennett.
//!
//! Any other instruction keeps the Bennett form (`crate::walk`).
//!
//! **Why the embedding stays correct.** The program is still `C; out ^= r;
//! inv(C)` (`crate::embed`). `C` now changes some inputs and ancillas in
//! place, but it never reads or writes `out`, and `inv(C)` undoes `C`
//! statement by statement whatever `C` writes (core's inverse theorem), so
//! the run still ends with the inputs back, `out` the result and every
//! ancilla 0. Each read in `C` reads the value it wants because a value's
//! variable changes only at the value's last use. The lifter is
//! untrusted: recant-smt's structural lift check (`lift_struct_match`)
//! checks each in-place update against its rule's update lemma
//! (`lift_rules::update_lemma`, proved once per instance) and refuses a
//! read of a value whose variable was updated since.
//!
//! **What it saves.** The value needs no ancilla, and a rotation is one
//! `rotl=` in place of a shift, a shift and an `or`. The uncompute half
//! stays: the lifted contract gives back the inputs, so every forward
//! update is undone once (`u` = 1 − 1/F is a property of that contract,
//! not of the Bennett form).

use crate::llvm::{Bin, Intrinsic, Op, Operand};
use crate::walk::{Bind, Walk};
use recant_syntax::ast::{Expr, UpdateOp};

/// The reversible in-place forms of `op`: `(u, e, op=)`, the operand the
/// update's variable holds, the operand it adds (xors, subtracts, turns
/// by) and the update. The loop lift (`crate::inplace`) takes these too.
pub(crate) fn candidates(op: &Op) -> Vec<(&Operand, &Operand, UpdateOp)> {
    match op {
        Op::Bin(Bin::Add, x, y) => vec![(x, y, UpdateOp::Add), (y, x, UpdateOp::Add)],
        Op::Bin(Bin::Xor, x, y) => vec![(x, y, UpdateOp::Xor), (y, x, UpdateOp::Xor)],
        Op::Bin(Bin::Sub, x, y) => vec![(x, y, UpdateOp::Sub)],
        Op::Intrinsic(Intrinsic::Fshl, a) if a[0] == a[1] => {
            vec![(&a[0], &a[2], UpdateOp::Rotl)]
        }
        Op::Intrinsic(Intrinsic::Fshr, a) if a[0] == a[1] => {
            vec![(&a[0], &a[2], UpdateOp::Rotr)]
        }
        _ => Vec::new(),
    }
}

impl Walk<'_> {
    /// Instruction `i` of block `b` (outside loops) as an in-place update:
    /// the variable, the operator and the operand's read; `None` keeps the
    /// Bennett form. When `narrow` is `false`, only 32-bit updates qualify
    /// (tried before `fold_pure`); when `narrow` is `true`, only `< 32`-bit
    /// `xor` qualifies (tried after `fold_pure`, so single-use narrow XORs
    /// still fold to 0 statements instead of emitting a compute/uncompute pair).
    /// `fold_pure`'s 9-node bitwise cap asks the narrow form too (#779).
    pub(crate) fn straight(
        &self,
        b: usize,
        i: usize,
        narrow: bool,
    ) -> Result<Option<(String, UpdateOp, Expr)>, crate::error::Error> {
        let inst = &self.f.blocks[b].insts[i];
        let qualifies = match narrow {
            false => inst.width == 32,
            true => inst.width < 32 && matches!(inst.op, Op::Bin(Bin::Xor, _, _)),
        };
        if !qualifies {
            return Ok(None);
        }
        for (u, e, op) in candidates(&inst.op) {
            let Operand::Local(u) = u else { continue };
            let Some(Bind::Var(x)) = self.env.get(u) else {
                continue;
            };
            if self.mutable.contains(x)
                || (self.preserve_inputs && self.inputs.contains(x))
                || self.pinned_vars.contains(x)
                || self.pure_pin.get(x).is_some_and(|&until| i < until)
                || !self.dies_at(u, b, i)
            {
                continue;
            }
            let e = self.read(e, None)?.e;
            if crate::ops::reads(&e, x) {
                continue;
            }
            return Ok(Some((x.clone(), op, e)));
        }
        Ok(None)
    }
}
