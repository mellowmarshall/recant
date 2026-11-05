//! The size of a compiled program, recounted when one procedure changes
//! (issue #185): the number of instructions [`crate::compile`] gives,
//! without compiling the procedures that did not change.
//!
//! [`crate::compile`] emits each target (`main`, a procedure, an inverted
//! procedure) on its own, under one layout, and joins them. A target's code
//! depends only on its R-MIR code, the layout and its own far labels: a far
//! label is a near pair of the same target ([`crate::far`]), so the far
//! fixpoint of the whole program is each target's own fixpoint. The program
//! is the targets' code in order, so its length is the sum of theirs.
//!
//! [`Sizes::recount`] emits the changed procedure's targets again and
//! keeps the others' counts. It gives the count of a whole compile only
//! where that count is the same, and else compiles the whole module:
//!
//! - **The layout.** A registers-only program stays one when the new
//!   targets fit the registers. A spilled program stays one with the same
//!   frame when a target before the changed one, which did not change,
//!   already needs more registers (or the variables do not fit them), and
//!   the largest number of temporary slots does not change.
//! - **The calls.** The new targets call the same targets in the same
//!   order, so the targets found from `main`, and their order, are the
//!   same.
//! - **The offsets.** Each call and return offset (`ADDI r31`) is
//!   checked again from the targets' new starts, as [`crate::compile`]
//!   checks it. `BRA` and `CBRA` offsets are within a target; the program
//!   is shorter than their field reaches. The immediates the selection
//!   emits are typed to their fields ([`crate::op`]).

use crate::far::{self, Far};
use crate::flow::ProcCode;
use crate::regs::Layout;
use crate::{Error, Target, callees, compile};
use recant_emu::asm::extent;
use recant_mir::ir::Module;
use recant_mir::wf::Checked;
use std::collections::{HashMap, HashSet};

/// A program at most this long has every `BRA`/`CBRA` offset in its
/// 26-bit field.
const NEAR: u32 = 1 << 24;

/// One target's emitted code, counted.
#[derive(Clone, Debug)]
struct Part {
    target: Target,
    /// Its instructions.
    len: u32,
    /// The temporary slots of its first spilled emission (no far labels).
    slots: u32,
    /// The label pairs of its `ADDI r31` offsets.
    links: Vec<(String, String)>,
    /// Where each label that an offset names is, from the target's start.
    at: HashMap<String, u32>,
    /// The targets it calls, in order.
    calls: Vec<Target>,
}

/// A compiled program's size, by target.
#[derive(Clone, Debug)]
pub struct Sizes {
    layout: Layout,
    /// The targets in emission order.
    parts: Vec<Part>,
    /// For a spilled program, the first target that does not fit the
    /// registers (`None`: the variables alone do not fit them).
    first_spill: Option<usize>,
}

impl Sizes {
    /// The sizes of the whole compile of `c` ([`crate::compile`]), or its
    /// error.
    pub fn of(c: &Checked) -> Result<Sizes, Error> {
        let layout = compile(c)?.layout;
        let m = c.module();
        let n = m.vars.len();
        let mut parts = Vec::new();
        let mut found = vec![Target::Main];
        let mut k = 0;
        while let Some(&t) = found.get(k) {
            k += 1;
            let Some(p) = part(m, t, layout)? else {
                continue;
            };
            for c in &p.calls {
                if !found.contains(c) {
                    found.push(*c);
                }
            }
            parts.push(p);
        }
        let first_spill = match Layout::registers(n) {
            // (every target fits when none is found: then no target may
            // change here)
            Ok(r) if layout.is_spilled() => Some(
                parts
                    .iter()
                    .position(|p| {
                        p.target.code(m).is_some_and(|code| {
                            matches!(
                                ProcCode::emit(&code, p.target, r, &Far::new()),
                                Err(Error::TooManyTemporaries { .. })
                            )
                        })
                    })
                    .unwrap_or(parts.len()),
            ),
            _ => None,
        };
        Ok(Sizes {
            layout,
            parts,
            first_spill,
        })
    }

    /// The program's instructions.
    pub fn len(&self) -> usize {
        self.parts.iter().map(|p| p.len as usize).sum()
    }

    /// Whether the program has no instructions (it always has `main`'s).
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The sizes of `c`, a module that differs from this one's only in
    /// procedure `proc` (`None`: `main`): its own targets emitted again,
    /// the others' counts kept, where that gives the whole compile's
    /// count (module docs); else the whole compile ([`Sizes::of`]).
    pub fn recount(&self, c: &Checked, proc: Option<usize>) -> Result<Sizes, Error> {
        self.local(c.module(), proc)
            .map_or_else(|| Sizes::of(c), Ok)
    }

    /// [`Sizes::recount`] without the whole compile: `None` where the
    /// counts kept may not be the whole compile's (the module docs' cases;
    /// `tests/size.rs` drives each one).
    pub fn local(&self, m: &Module, proc: Option<usize>) -> Option<Sizes> {
        let changed = |t: Target| match (t, proc) {
            (Target::Main, None) => true,
            (Target::Proc(i, _), Some(j)) => i == j,
            _ => false,
        };
        if m.vars.len() != self.layout.vars() {
            return None;
        }
        let mut parts = self.parts.clone();
        for (i, p) in parts.iter_mut().enumerate() {
            if !changed(p.target) {
                continue;
            }
            if self.layout.is_spilled() && self.first_spill.is_some_and(|f| i <= f) {
                return None;
            }
            let new = part(m, p.target, self.layout).ok()??;
            if new.calls != p.calls {
                return None;
            }
            *p = new;
        }
        if self.layout.is_spilled() {
            let slots = parts.iter().map(|p| p.slots).max().unwrap_or(0);
            if Layout::spilled(m.vars.len(), slots).ok()? != self.layout {
                return None;
            }
        }
        let sizes = Sizes {
            layout: self.layout,
            parts,
            first_spill: self.first_spill,
        };
        sizes.links_fit().then_some(sizes)
    }

    /// Whether every call and return offset fits its signed 16-bit
    /// immediate, as [`crate::compile`] checks it, and the program is
    /// within [`NEAR`].
    fn links_fit(&self) -> bool {
        let mut start = 0u32;
        let mut at = HashMap::new();
        for p in &self.parts {
            for (l, o) in &p.at {
                at.insert(l.as_str(), i64::from(start + o));
            }
            start += p.len;
        }
        start <= NEAR
            && self.parts.iter().flat_map(|p| &p.links).all(|(to, from)| {
                match (at.get(to.as_str()), at.get(from.as_str())) {
                    (Some(a), Some(b)) => i16::try_from(a - b).is_ok(),
                    _ => false,
                }
            })
    }
}

/// Target `t`'s code under `layout`, with its own far labels, counted
/// (`None` when `m` has no such target).
fn part(m: &Module, t: Target, layout: Layout) -> Result<Option<Part>, Error> {
    let Some(code) = t.code(m) else {
        return Ok(None);
    };
    let too_far = |e: recant_emu::asm::AsmError| Error::TooFar { msg: e.to_string() };
    let slots = if layout.is_spilled() {
        let zero = Layout::spilled(layout.vars(), 0)?;
        ProcCode::emit(&code, t, zero, &Far::new())?.slots
    } else {
        0
    };
    let e = far::fixpoint(|far| ProcCode::emit(&code, t, layout, far))?;
    let (labels, len) = extent(&e.text).map_err(too_far)?;
    // the labels the offsets name: its own, and the entry and exit that
    // its callers' offsets name
    let mut named: HashSet<String> = e.links.iter().flat_map(|(a, b)| [a, b]).cloned().collect();
    named.extend([t.entry(), t.exit()]);
    let at = labels
        .into_iter()
        .filter(|(l, _)| named.contains(l))
        .collect();
    recant_meter::charge(recant_meter::Unit::Compile, u64::from(len));
    Ok(Some(Part {
        target: t,
        len,
        slots,
        links: e.links,
        at,
        calls: callees(&code).collect(),
    }))
}
