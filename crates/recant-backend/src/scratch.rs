//! When a compile takes the registers-only layout with no condition
//! register ([`Layout::scratch`], #1046): r(n + 1) ..= r29 are all
//! temporaries, so at 28 variables r29 is one (RFC 8439 ChaCha20's 32-bit
//! constant adds need exactly one, #732).
//!
//! The condition register is only ever read or written by control flow: a
//! conditional jump's or entry's condition code and its `BNZ`/`CBNZ` pair
//! (`if`, `loop`, a `Fork` link, `crate::flow`), the far forms of those
//! pairs (`crate::far`), and a guarded memory access's trap pair is a
//! branch too (`crate::flow::mem`). A compile takes the scratch layout only
//! when two checks pass, either one enough on its own:
//!
//! - **Before** ([`free`]): every block of `main` and of every procedure
//!   in the table (called or not) has an `Ends` head and tail (no `Jump`,
//!   no `Fork`: one block each, so no `if`, no `loop`, no label), and
//!   every statement is an update or a swap (no call, so no procedure's
//!   code at all; no memory access; no park, wake, burn or unburn).
//!   The data memory must be empty too (`msize` 0).
//! - **After** ([`plain`]): every instruction of the assembled program is
//!   a register data instruction or `HALT`: no branch, come-from or
//!   `SWAPBR`, no `CSWAP` (a conditional swap's control word is a
//!   condition too, #769; the scratch layout keeps out of it), no `EXCH`
//!   or `MXOR`, no park, wake, burn, `IN` or `OUT`.
//!
//! And selection gives the condition no register in the scratch layout
//! (`crate::spill`), so code that names it does not emit. Otherwise the
//! compile spills as before ([`crate::compile_mem`]), and every module the
//! registers-only layout fits compiles as before: the scratch layout is
//! tried only after that layout runs out of temporaries.
//!
//! r29 is a temporary like any other there: 0 before its first use and
//! after its last in each statement's code, so 0 at `main`'s entry and at
//! its `HALT`, run either way (the emulator's clean end,
//! [`crate::exec`]; recant-smt's backend certificates claim it).

use crate::regs::Layout;
use recant_emu::asm::Program;
use recant_emu::encoding::decode;
use recant_emu::isa::Instr as P;
use recant_mir::ir::{Instr, Link, Module};

/// Does nothing in `m` name a condition register (module doc, before)?
pub fn free(m: &Module) -> bool {
    let ends = |l: &Link| matches!(l, Link::Ends(_));
    std::iter::once(&m.main)
        .chain(&m.procs)
        .flat_map(|p| &p.blocks)
        .all(|b| {
            ends(&b.head)
                && ends(&b.tail)
                && b.body
                    .iter()
                    .all(|i| matches!(i, Instr::Update { .. } | Instr::Swap { .. }))
        })
}

/// Is every instruction of `p` a register data instruction or `HALT`
/// (module doc, after)?
pub fn plain(p: &Program) -> bool {
    p.machine.prog.iter().all(|w| {
        matches!(
            decode(*w),
            P::Halt
                | P::Add { .. }
                | P::Sub { .. }
                | P::Xor { .. }
                | P::Neg { .. }
                | P::Addi { .. }
                | P::Xori { .. }
                | P::Andx { .. }
                | P::Orx { .. }
                | P::Mac { .. }
                | P::Sllx { .. }
                | P::Srlx { .. }
                | P::Swap { .. }
                | P::Rotl { .. }
                | P::Rotr { .. }
                | P::Sltux { .. }
        )
    })
}

/// The scratch layout for `m` with `msize` words of data memory, where
/// [`free`] passes (module doc); the caller still checks [`plain`].
pub(crate) fn layout(m: &Module, msize: u32) -> Option<Layout> {
    (msize == 0 && free(m))
        .then(|| Layout::scratch(m.vars.len()).ok())
        .flatten()
}
