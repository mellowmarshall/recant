//! Greedy issue-slot pairing model of the Pass 3 beam scheduler
//! (`crate::sched::beam`, issues #909, #920, #941): which PISA op each R-MIR
//! node, call, guard, and procedure exit issues, the register-file operands
//! it reads, and which of them share a dual-issue bundle.
//!
//! **Call sites.** The backend lowers every `call`/`uncall` to
//! `ADDI r31; SWAPBR r31; ADDI r31`: the two link fix-ups are adder ops on the
//! reserved link register `r31`, which no block instruction touches, so each
//! can dual-issue with the adjacent non-barrier, non-call instruction, while
//! `SWAPBR` writes BR and issues alone. The greedy pairing walk models this
//! ([`Open::Link`]), so back-to-back calls (whose fix-ups both write `r31`)
//! score the pairs they lose on the dual-issue core.
//!
//! **Assertion guards.** An assertion-only diamond (`crate::sched::guards`)
//! lowers according to its exit condition (`recant-backend::flow::order`,
//! `#2211`): when `guard_lead` holds (`!prefers_negate`), the `if 1` entry
//! emits a leading `XORI r7, 1` that pairs with the pending lane-0 slot;
//! otherwise (`prefers_negate`), `if 1` lowers with `negate = true` to bare
//! `BNZ` and closes any pending slot alone. Branches and come-froms issue
//! alone. When `guard_trail` holds (the join condition is not a direct
//! register test under its polarity), the last clear op stays pending
//! ([`Open::Trail`]): for an assertion with a literal operand that op rewrites
//! a backend scratch temporary (`XORI r8, k`), so it pairs with the next
//! instruction only when that one uses no temporary; otherwise it reads the
//! asserted variables and pairs only with an instruction that writes none of
//! them. Direct-zero guards (`v == 0`, `0 == v`, `!v`) have neither lead nor
//! trail op (`BNZ` + `CBNZ`, UNCALIBRATED model of `recant-backend::flow`).
//!
//! **Procedure exits** (issue #941). The last block of a procedure other
//! than `main` falls into its return epilogue, whose first op can share a
//! bundle with the pending slot ([`Exit`]): `EXCH r31, [r30]` in a procedure
//! that calls (it restores the saved link), else the `ADDI r31` exit fix-up.

use crate::sched::dag::{Dag, Exit, Island};

/// A lane-0 slot waiting for a dual-issue partner in the greedy walk.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Open {
    /// A block instruction (original index).
    Instr(usize),
    /// The `ADDI r31` link fix-up after a call returns.
    Link,
    /// The last clear op of guard node `g`'s exit assertion code.
    Trail(usize),
}

/// One PISA issue slot of the greedy walk: its functional sub-island and
/// the register-file operands it reads in ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Op {
    pub(super) island: Island,
    pub(super) reads: u32,
}

/// A guard's `XORI r7, 1` entry test (one operand read).
pub(super) const GUARD: Op = Op {
    island: Island::Logic,
    reads: 1,
};

/// Can node `v` share a bundle with guard `g`'s last clear op?
fn trails_with(dag: &Dag, g: usize, v: usize) -> bool {
    let (gn, vn) = (&dag.nodes[g], &dag.nodes[v]);
    links_with(dag, v)
        && if gn.uses_temp {
            !vn.uses_temp
        } else {
            !vn.writes.iter().any(|s| gn.reads.contains(s))
        }
}

/// A call's `ADDI r31` link fix-up (one operand read).
pub(super) const LINK: Op = Op {
    island: Island::Add,
    reads: 1,
};

/// Can node `u` share a bundle with a call's `ADDI r31` link fix-up?
pub(super) fn links_with(dag: &Dag, u: usize) -> bool {
    let n = &dag.nodes[u];
    !n.is_barrier() && !n.is_call && !n.is_guard
}

/// Would issuing node `v` complete a bundle with `open`?
pub(super) fn joins(dag: &Dag, open: Open, v: usize) -> bool {
    match open {
        Open::Instr(u) if dag.nodes[v].is_call => links_with(dag, u),
        Open::Instr(u) => dag.can_pair(u, v),
        Open::Link => !dag.nodes[v].is_call && links_with(dag, v),
        Open::Trail(_) if dag.nodes[v].is_call => true,
        Open::Trail(g) => trails_with(dag, g, v),
    }
}

/// [`joins`] without a shared backend scratch temporary.
pub(super) fn joins_clean(dag: &Dag, open: Open, v: usize) -> bool {
    match open {
        Open::Instr(u) if !dag.nodes[v].is_call => dag.clean_pair(u, v),
        _ => joins(dag, open, v),
    }
}

/// The issuing op of node `g` (for a guard or call: its branch or `SWAPBR`).
pub(super) fn node_op(dag: &Dag, g: usize) -> Op {
    let n = &dag.nodes[g];
    Op {
        island: n.island,
        reads: n.rf_reads,
    }
}

pub(super) fn open_op(dag: &Dag, open: Open) -> Op {
    match open {
        Open::Instr(u) => node_op(dag, u),
        Open::Link => LINK,
        // `XORI r8, k` on a temporary, else a two-operand op that reads an
        // asserted variable into the condition register.
        Open::Trail(g) => Op {
            reads: if dag.nodes[g].uses_temp { 1 } else { 2 },
            ..GUARD
        },
    }
}

/// The first op of the procedure epilogue after the walk, if it can share
/// a bundle with the pending slot `open` (never with a call's `ADDI r31`
/// fix-up, which writes the same link register).
pub(super) fn exit_op(dag: &Dag, open: Open) -> Option<Op> {
    let (op, mem_ok) = match dag.exit {
        Exit::Opaque => return None,
        Exit::Restore => (
            Op {
                island: Island::Mem,
                reads: 2,
            },
            false,
        ),
        Exit::Return => (LINK, true),
    };
    let pairs = match open {
        Open::Instr(u) => links_with(dag, u) && (mem_ok || !dag.nodes[u].is_mem),
        Open::Link => false,
        Open::Trail(_) => true,
    };
    pairs.then_some(op)
}
