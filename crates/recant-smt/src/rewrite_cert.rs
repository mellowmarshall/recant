//! The `rewrite` certificate (issue #150): a pass that rewrites code
//! inside blocks (`recant-opt`'s linear regions) keeps the meaning of
//! every block it changes.
//!
//! The two modules must have the same store, the same procedures and, in
//! each procedure, the same blocks with the same heads, the same tail
//! labels and the same calls (procedure and direction, in order); a block
//! may differ in its body and in the values its tail passes. For each
//! block that differs, from free words for its head's values (and, for a
//! conditional entry, a free label it is entered by) under which its
//! entry assertion holds:
//!
//! - each call of the rewritten block gets the same words as the same call
//!   of the first;
//! - it leaves by the same label (a conditional jump: the same choice);
//! - its tail passes the same words.
//!
//! **Calls** are not inlined. Call `k` of both blocks gets the same free
//! outcome (words, ends, stops). This is sound because a call's outcome is
//! a function of its words (and, in a module with I/O, of its I/O
//! position, which is the same in both runs by induction on `k` because
//! calls stay in order and no rewritten block holds an I/O operation; any
//! module with a flag instruction, I/O included, takes the park path,
//! where `crate::rmir_state` refuses the six I/O `FlagOp`s with
//! `EncodeError::Unencoded`, and `recant-opt` skips every I/O block):
//! the claim holds for every outcome, so for the real one; with call `k`'s
//! words equal (the claim, by induction on `k`), both blocks' real
//! outcomes of call `k` are the same. So the certificate holds for loops
//! and recursion: a block is straight-line code (`crate::rmir_block`).
//!
//! **Frame rule** (`crate::rewrite_cert_frame`, #2198). Each block pair
//! is projected onto the store positions touched by either block version
//! (reads, writes, memory, flags, conditions, or unmatched call/tail
//! slots). Untouched pass-through positions flow identically on both
//! sides, so their pairwise equalities are tautologies and they cannot
//! trigger a stop.
//!
//! The words and operators are `crate::rmir_word`'s, shared by every R-MIR
//! certificate and checked against the interpreter; none of it reads the
//! pass's linear reading.
//!
//! **A module with flags** (any `Instr::Flag`, I/O included) is read
//! with its park flags and data memory instead, forward and backward
//! (`crate::rewrite_cert_park`, `park::both`, #1049), where
//! `crate::rmir_state` refuses the six I/O `FlagOp`s with
//! `EncodeError::Unencoded`. A module with no flag keeps the reading of
//! words alone above (the same text only when the frame rule keeps every
//! head and call slot; dropped pass-through slots omit their declarations
//! and equalities); any flag or memory instruction in it is still refused
//! with `EncodeError::Unencoded`.

use crate::cert::{Certificate, Claim, two_checks};
use crate::rewrite_cert_frame as frame;
use crate::rewrite_cert_park as park;
use crate::rmir::EncodeError;
use crate::rmir_block::{Blocks, Called, Calls, Exit, Via};
use crate::rmir_state::Side;
use crate::smtlib::{Script, Sort, and, eq, not};
use recant_mir::ir::{Block, Dir, Instr, Link, Proc};
use recant_mir::wf::Checked;
use std::sync::Arc;

pub use crate::rewrite_cert_park_cache::ParkPath;
pub use crate::rewrite_cert_session::{Session, Step, StepError, StepStats};

/// The outcome of call `k` is shared by both blocks; the words each block
/// gives each call are kept.
struct Shared {
    call_out_idx: Vec<Vec<usize>>,
    outcomes: Vec<Called>,
    args: Vec<Vec<String>>,
}

impl Shared {
    fn new(call_out_idx: Vec<Vec<usize>>) -> Self {
        Self {
            call_out_idx,
            outcomes: Vec::new(),
            args: Vec::new(),
        }
    }
}

impl Calls for Shared {
    fn call(
        &mut self,
        s: &mut Script,
        _dir: Dir,
        _proc: usize,
        (args, _, _): (&[String], &[String], &Side),
    ) -> Result<Called, EncodeError> {
        let k = self.args.len();
        self.args.push(args.to_vec());
        if let Some(c) = self.outcomes.get(k) {
            return Ok(c.clone());
        }
        let c = Called {
            ok: s.declare(&format!("call{k}_ends"), Sort::Bool),
            assert: s.declare(&format!("call{k}_asserts"), Sort::Bool),
            results: self.call_out_idx[k]
                .iter()
                .map(|i| s.declare(&format!("call{k}_r{i}"), Sort::Bv(32)))
                .collect(),
            machine: None,
        };
        self.outcomes.push(c.clone());
        Ok(c)
    }
}

/// The calls of a block: procedure and direction, in order.
pub(crate) fn calls(b: &Block) -> Vec<(usize, Dir)> {
    b.body
        .iter()
        .filter_map(|i| match i {
            Instr::Call { proc, dir, .. } => Some((*proc, *dir)),
            _ => None,
        })
        .collect()
}

/// The labels and kind of a tail, without its values.
fn shape(
    l: &Link,
) -> (
    u8,
    Vec<recant_mir::ir::Label>,
    Option<recant_mir::ir::Region>,
) {
    match l {
        Link::Ends(_) => (0, Vec::new(), None),
        Link::Jump(t, _) => (1, vec![*t], None),
        Link::Fork(f) => (2, f.labels.to_vec(), Some(f.region)),
    }
}

pub(crate) fn emit_block_certs(
    p: &Proc,
    k: usize,
    (x, y): (&Block, &Block),
    (name, parks): (&str, bool),
    ensure_park: &mut dyn FnMut() -> Result<(), EncodeError>,
    out: &mut Vec<Certificate>,
) -> Result<(), EncodeError> {
    if x.head != y.head || shape(&x.tail) != shape(&y.tail) || calls(x) != calls(y) {
        return Err(EncodeError::Malformed {
            proc: p.name.clone(),
            msg: format!("the rewrite changed block {k}'s head, tail labels or calls"),
        });
    }
    let at = format!("{name} {} b{k}", p.name);
    let stops = park::can_assert(x) || park::can_assert(y);
    if parks || stops || park::has_mem(x) || park::has_mem(y) {
        ensure_park()?;
        out.extend(park::both(p, x, y, &at)?);
    } else {
        out.push(block(p, x, y, &at)?);
    }
    Ok(())
}

/// The rewrite certificates of `after` against `before`: one per block
/// that differs, named `<name> <procedure> b<k>`; refused when the two
/// differ in anything but blocks' bodies and tail values. When either
/// module parks, wakes or burns, two per block that differs (forward,
/// then `<name> <procedure> b<k> backward`), with park flags and memory
/// (`crate::rewrite_cert_park`), and refused unless the park-flag check
/// finds no fault in either module. A block whose update can stop with
/// `SAssert` (a 64-bit division lane) is read the same way, so its claim
/// holds the stops too.
pub fn rewrite(
    before: &Checked,
    after: &Checked,
    name: &str,
) -> Result<Vec<Certificate>, EncodeError> {
    let (a, b) = (before.module(), after.module());
    if a.vars != b.vars || a.procs.len() != b.procs.len() {
        return Err(EncodeError::Malformed {
            proc: a.main.name.clone(),
            msg: "the rewrite changed the store or the procedure table".to_string(),
        });
    }
    let parks = park::parks(a) || park::parks(b);
    let mut park_checked = false;
    let mut ensure_park = || -> Result<(), EncodeError> {
        if !park_checked {
            park::checked(before, after)?;
            park_checked = true;
        }
        Ok(())
    };
    if parks {
        ensure_park()?;
    }
    let pairs = a.procs.iter().zip(&b.procs).chain([(&a.main, &b.main)]);
    let mut out = Vec::new();
    for (p, q) in pairs {
        if p.name != q.name || p.blocks.len() != q.blocks.len() {
            return Err(EncodeError::Malformed {
                proc: p.name.clone(),
                msg: "the rewrite changed a procedure's name or blocks".to_string(),
            });
        }
        for (k, (x, y)) in p.blocks.iter().zip(&q.blocks).enumerate() {
            if Arc::ptr_eq(x, y) || x == y {
                continue;
            }
            emit_block_certs(p, k, (x, y), (name, parks), &mut ensure_park, &mut out)?;
        }
    }
    Ok(out)
}

/// The certificate that block `y` equals block `x` of procedure `p`.
fn block(p: &Proc, x: &Block, y: &Block, name: &str) -> Result<Certificate, EncodeError> {
    let proj = frame::project(x, y);
    let (x, y) = (&proj.x, &proj.y);
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt rewrite certificate: {name}\nclaim: from every entry that passes the block's entry assertion, the rewritten block makes each call with the words of the first, leaves by the same label and passes the same words\nthe first check-sat (the block can be entered) must be sat, the second unsat"
    ));
    let words: Vec<String> = proj
        .head_idx
        .iter()
        .map(|i| s.declare(&format!("h{i}"), Sort::Bv(32)))
        .collect();
    let mut inputs = words.clone();
    let via = match &x.head {
        Link::Ends(_) => Via::Begin,
        Link::Jump(l, _) => Via::Label(*l),
        Link::Fork(_) => {
            inputs.push(s.declare("first", Sort::Bool));
            Via::First("first".to_string())
        }
    };
    let mut blocks = Blocks::default();
    let enter = blocks.assertion(&mut s, &p.name, &x.head, &via, &words)?;
    s.assert_named("entered", &enter);
    let mut shared = Shared::new(proj.call_out_idx);
    let one = blocks.run(&mut s, &mut shared, &p.name, x, &words)?;
    let first_args = std::mem::take(&mut shared.args);
    let two = blocks.run(&mut s, &mut shared, &p.name, y, &words)?;
    let mut claims: Vec<String> = first_args
        .iter()
        .zip(&shared.args)
        .flat_map(|(u, v)| u.iter().zip(v).map(|(a, b)| eq(a, b)))
        .collect();
    claims.extend(one.words.iter().zip(&two.words).map(|(a, b)| eq(a, b)));
    match (&one.exit, &two.exit) {
        (Exit::Fork { first: f, .. }, Exit::Fork { first: g, .. }) => claims.push(eq(f, g)),
        (Exit::End, Exit::End) => {}
        (Exit::Jump(l), Exit::Jump(m)) if l == m => {}
        _ => {
            return Err(EncodeError::Malformed {
                proc: p.name.clone(),
                msg: format!("{name}: the two blocks leave differently"),
            });
        }
    }
    if inputs.is_empty() {
        for c in &shared.outcomes {
            inputs.push(c.ok.clone());
            inputs.push(c.assert.clone());
            inputs.extend(c.results.iter().cloned());
        }
    }
    if inputs.is_empty()
        && let (Exit::Fork { first: f, .. }, Exit::Fork { first: g, .. }) = (&one.exit, &two.exit)
    {
        inputs.push(f.clone());
        inputs.push(g.clone());
    }
    let premises = s.clone();
    s.assert_named("rewrite_differs", &not(&and(&claims)));
    Ok(Certificate {
        lemmas: Vec::new(),
        claim: Claim::Rewrite,
        name: name.to_string(),
        query: two_checks(&premises, &s),
        inputs,
        refine: None,
    })
}
