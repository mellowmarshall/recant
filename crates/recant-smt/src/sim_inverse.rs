//! The backward simulation form (#418): `backend-sim backward`
//! ([`crate::sim_backend::backend_backward`]), the PISA-T code of every
//! code run backward against the R-MIR run of that code's inverse
//! (`recant_mir::invert::proc`, the run the interpreter takes backward),
//! loops and recursion included, cut by cut as `backend-sim` runs it
//! forward.
//!
//! - **The cuts are block body ends.** Block `k`'s body end is where its
//!   tail's code starts (the `_b{k}_t` step label), or with no tail code
//!   the index after its body: from its body start (`_b{k}`), each
//!   statement's step label plus its rule instances' words, and each
//!   call's code end (`backend_link::call_ends`), the backend's own
//!   records, as the relation's block starts are (the words form needs no
//!   structural check). Any cut is sound: each path that reaches one
//!   stops there, and the relation is checked on it. A backward segment from
//!   block `k`'s body end undoes its body, its head's code and a
//!   predecessor's tail's code, to that predecessor's body end: on the
//!   R-MIR side, the run of the inverse's block for `k` (its body
//!   inverted, its tail the mirror of `k`'s head) and the next block's
//!   head (the mirror of the predecessor's tail). The inverse lays the
//!   blocks out in reverse order, so its block `i` is block `n - 1 - i`.
//! - **The relation** at a body end is `backend-sim`'s at a body start:
//!   the words in the homes, BR 0, r30, r31 and the stack as the code
//!   keeps them (read from the first segment's run, then checked at every
//!   cut), every other register and data word 0, and the flags and the
//!   program's memory.
//! - **A code's ends.** The inverse's `begin` block (the code's end
//!   block) starts at the code's end: `main`'s `HALT`, clean, or a
//!   procedure's return `SWAPBR` with any link `X` in r31 and the stack
//!   base free (the stack above it 0). The inverse ends where the code
//!   starts: `main` past index 0 (`TPc` before it, clean, as the whole-run
//!   `backend backward` has it), a procedure after its entry `SWAPBR`,
//!   with r30 back and `(c - e) - X` in r31 (R-CALL undone: the link the
//!   forward run had there). The inverse starts at the end index and runs
//!   backward from the word before it, so its run never takes the word at
//!   that index. Since #444 the form checks both such words itself:
//!   `main`'s first segment claims that the forward run from its start
//!   stops there with `THalt` and BR 0 (the `HALT` lemma, or in the words
//!   form the encoding: `sim_segment`'s `halts`), so the backward run it
//!   certifies starts where a forward run ends; and a backward path enters
//!   a callee at its return `SWAPBR` only through the call's transfer
//!   undone from `p + 1`, whose lemma (or, in the words form, the
//!   encoding) runs that word. So the backward form alone certifies a
//!   backward run (before #444, together with `backend-sim`: in `nested`,
//!   `main_halt: SWAPBR r31` proved the words form).
//! - **Calls, by induction over depth.** A backward path enters a callee
//!   at its return `SWAPBR`. There the hook checks the callee's backward
//!   start relation (the R-MIR call of the inverse, `uncall` for `call`,
//!   with its words, flags and memory, and the stack base as
//!   `backend-sim` checks it) and puts the path after the callee's entry
//!   `SWAPBR` with the call's end words, flags and memory
//!   ([`crate::sim_call::Segment`] with `Dir::Backward`). Each code's
//!   backward claim is proved by the same certificate, so the summary
//!   holds at every depth, as `backend-sim`'s.
//! - **Stops** are as the whole-run `backend backward` maps them: `SAssert`
//!   a `TCome` on a `BNZ` on the condition register, `SMem` a `TMem` on a
//!   trap stub's `EXCH`, `SParked` `TPark`, `SNull` `TNull`, `SHorizon`
//!   `THorizon`, with the state before the inverse's stopping statement;
//!   a body statement's stop is a stop in its own code (`[start, end)`).
//! - **Effects and lemmas from the related machine (#427).** Each
//!   statement's span is undone as its effect and each branch pair's
//!   path, call code stretch, call transfer and link `EXCH` as its lemma
//!   says, by R-STEP from the start the hook makes of the end, under the
//!   guard that the start meets the lemma's premise; where the guard is
//!   false, the words run by the encoding ([`crate::sim_undo`] states the
//!   argument). Such a form needs the structural check
//!   ([`crate::sim_backend::backend_backward`]); its words form
//!   ([`crate::sim_backend::backend_backward_words`], #418's) runs every
//!   word by the encoding and needs none.
//! - **Words alone (#427).** A program of words alone has a backward form
//!   too (every flag live, no memory). Where a procedure's `begin` block
//!   has no code, the inverse's end block starts at the code's start, and
//!   its segment is empty (the hook cuts a fresh backward path there).

use crate::backend_cert::BackendError;
use crate::backend_struct::Span;
use crate::sim_backend::Mode;
use crate::sim_relation::Relation;
use recant_backend::{At, Compiled, Target};
use recant_mir::ir::{Block, Dir, Instr, Link, Proc};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// The R-MIR inverse of one code, and where each of its blocks starts in
/// the code run backward.
#[derive(Clone, Debug)]
pub(crate) struct Inverse {
    pub(crate) proc: Proc,
    /// For each block of the inverse: the body end of the code's block it
    /// mirrors; for its `begin` block, the code's end.
    pub(crate) starts: Vec<u32>,
    /// For each block of the inverse, each body statement's code `[start,
    /// end)` in the inverse's order (`None` for a call).
    pub(crate) own: Vec<Vec<Option<(u32, u32)>>>,
}

/// The inverse of every code of `rel` (of `p`), with its blocks' body
/// ends (module doc).
pub(crate) fn inverses(p: &Compiled, rel: &Relation) -> Result<Vec<Inverse>, BackendError> {
    let calls = crate::backend_link::call_ends(p).map_err(BackendError::Mismatch)?;
    let mut out = Vec::new();
    for code in &rel.codes {
        let t = code.target;
        let proc = recant_mir::invert::proc(&code.proc);
        let n = proc.blocks.len();
        let (mut starts, mut own) = (Vec::new(), Vec::new());
        for (i, b) in proc.blocks.iter().enumerate() {
            let k = n - 1 - i;
            // a threaded block has no code (#791, `sim_relation::NO_CODE`)
            if code.threaded.contains(&k) {
                own.push(Vec::new());
                starts.push(code.starts[k]);
                continue;
            }
            let (mut stmts, end) = body(p, t, (&code.proc.blocks[k], k), &calls)?;
            stmts.reverse();
            own.push(stmts);
            starts.push(match &b.head {
                Link::Ends(_) => code.exit,
                _ => end,
            });
        }
        let end = code.entry.and_then(|_| code.begin_start());
        // the end block (it mirrors the `begin` block) starts at the
        // code's start where the `begin` block has no code (#427): its
        // segment is empty
        let empty =
            |(i, s): (usize, &u32)| Some(*s) == end && matches!(proc.blocks[i].tail, Link::Ends(_));
        let distinct: BTreeSet<u32> = starts.iter().copied().collect();
        let empties = starts.iter().enumerate().filter(|x| empty(*x)).count();
        let cuts: BTreeSet<u32> = distinct.iter().copied().chain(end).collect();
        if distinct.len() != starts.len()
            || cuts.len() + empties != starts.len() + usize::from(end.is_some())
        {
            return Err(BackendError::Mismatch(format!(
                "{}: two body ends share an index",
                t.prefix()
            )));
        }
        out.push(Inverse { proc, starts, own });
    }
    Ok(out)
}

/// Each body statement's code `[start, end)` of block `k` (`b`) of code
/// `t` (`None` for a call), and the block's body end (module doc).
type Body = (Vec<Option<(u32, u32)>>, u32);

fn body(
    p: &Compiled,
    t: Target,
    (b, k): (&Block, usize),
    calls: &HashMap<u32, u32>,
) -> Result<Body, BackendError> {
    let label = |l: String| {
        let at = p.program.labels.get(&l).copied();
        at.ok_or_else(|| BackendError::Mismatch(format!("no asm label `{l}`")))
    };
    let (mut pc, mut stmts) = (label(t.body(k))?, Vec::new());
    for (j, i) in b.body.iter().enumerate() {
        let none =
            |what: &str| BackendError::Mismatch(format!("{}: no {what}", t.step(k, At::Stmt(j))));
        let at = (t, k, At::Stmt(j));
        match i {
            Instr::Call { .. } => {
                pc = *calls.get(&pc).ok_or_else(|| none("call code"))?;
                stmts.push(None);
            }
            _ => {
                let s = p.steps.iter().find(|s| (s.target, s.block, s.at) == at);
                let mut n = 0;
                for x in &s.ok_or_else(|| none("step"))?.insts {
                    n += crate::backend_rules::words(x)
                        .map_err(BackendError::Mismatch)?
                        .len();
                }
                let start = label(t.step(k, At::Stmt(j)))?;
                pc = start + n as u32;
                stmts.push(Some((start, pc)));
            }
        }
    }
    let end = label(t.step(k, At::Tail)).unwrap_or(pc);
    Ok((stmts, end))
}

/// What a segment of block `k` of a code runs, in the query's mode.
pub(crate) struct Sides<'r> {
    /// The R-MIR code: the code's own, or its inverse.
    pub(crate) proc: &'r Proc,
    /// Where the segment starts.
    pub(crate) start: u32,
    /// Where a path stops (outside calls): the other blocks' starts and a
    /// procedure's end.
    pub(crate) cuts: BTreeSet<u32>,
    /// A procedure's end (forward its return `SWAPBR`, backward after its
    /// entry `SWAPBR`); `None` for `main`.
    pub(crate) end: Option<u32>,
    /// The block's call sites, in the R-MIR block's order.
    pub(crate) sites: Vec<u32>,
    /// Each body statement's code `[start, end)`, where it has a span.
    pub(crate) own: Vec<Option<(u32, u32)>>,
    pub(crate) dir: Dir,
}

/// The sides of the segment of block `k` of code `ci` of `rel` in `mode`
/// (`inverse`: [`inverses`], in [`Mode::Inverse`]).
pub(crate) fn sides<'r>(
    (rel, inverse, spans): (&'r Relation, &'r [Inverse], &BTreeMap<u32, Span>),
    mode: Mode,
    ci: usize,
    k: usize,
) -> Sides<'r> {
    let code = &rel.codes[ci];
    let span = |a: &Option<u32>| a.and_then(|a| spans.get(&a).map(|sp| (a, sp.end)));
    let (proc, starts, end, dir) = match mode {
        Mode::Inverse => {
            let inv = &inverse[ci];
            let begin = code.entry.and_then(|_| code.begin_start());
            (&inv.proc, &inv.starts, begin, Dir::Backward)
        }
        _ => {
            let exit = code.entry.map(|_| code.exit);
            (&code.proc, &code.starts, exit, Dir::Forward)
        }
    };
    let cuts = (0..proc.blocks.len())
        .filter(|j| !matches!(proc.blocks[*j].head, Link::Ends(_)))
        .map(|j| starts[j])
        .chain(end)
        .collect();
    let calls = |p: &Proc, k: usize| {
        let b = &p.blocks[k];
        b.body
            .iter()
            .filter(|i| matches!(i, Instr::Call { .. }))
            .count()
    };
    let (sites, own) = match mode {
        Mode::Inverse => {
            // the code's block `kk`, its sites and statements reversed
            let kk = proc.blocks.len() - 1 - k;
            let from = code.starts[kk];
            let mut sites: Vec<u32> = code
                .sites
                .iter()
                .copied()
                .filter(|s| (from..starts[k]).contains(s))
                .collect();
            sites.reverse();
            (sites, inverse[ci].own[k].clone())
        }
        _ => {
            let at = starts[k];
            let sites = code.sites.iter().copied().filter(|s| *s > at);
            let sites = sites.take(calls(proc, k)).collect();
            (sites, code.stmts[k].iter().map(span).collect())
        }
    };
    Sides {
        proc,
        start: starts[k],
        cuts,
        end,
        sites,
        own,
        dir,
    }
}
