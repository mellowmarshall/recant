//! A segment of a loop-free piece of R-MIR, for the `lift-sim`
//! certificate (crate README, The R-MIR encoding): the blocks from a given
//! block, entered with given words, up to a set of cut labels or the
//! procedure's end, in control-flow order, with `crate::rmir`'s encoder. A
//! segment is a run of words alone (`crate::rmir_state`), or, given a data
//! memory, a run with park flags (every value live at the start) and that
//! memory (#368: the lifted program's run-time loads, MXOR; #423: its
//! run-time stores, EXCH, so each arrival and the end give the memory
//! there).

use crate::machine::{self, Mem};
use crate::rmir::{Arrival, Body, Enc, EncodeError};
use crate::rmir_state::Side;
use crate::rmir_word::Known;
use crate::smtlib::{Script, not};
use recant_mir::ir::{Label, Link, Module, Proc};
use std::collections::HashSet;

/// The run of a segment of a procedure ([`segment`]).
#[derive(Clone, Debug)]
pub struct Segment {
    /// The runs that reach a cut label: the label, the `Bool` that the run
    /// gets there, the words it passes, and the memory's array there
    /// (none in a run of words alone).
    pub arrivals: Vec<(Label, String, Vec<String>, Option<String>)>,
    /// The run that reaches the procedure's `end`: its `Bool`, words and
    /// memory's array.
    pub end: Option<(String, Vec<String>, Option<String>)>,
    /// The `Bool` that the segment stops (with `SAssert`; given a memory,
    /// also with `SMem` or `SParked`).
    pub stops: String,
}

/// Encode the segment of `p` (of module `m`) that starts at block `start`
/// with `words` and runs until a label of `cuts` or the procedure's end.
/// When the start block's head is a conditional entry, `first` is the
/// `Bool` that the run enters by its first label (its entry assertion is
/// checked as a join's is); a cut label is never followed, so the
/// segment's blocks have no cycle (else it is refused). A join reached by
/// one arm only checks its assertion against that arm. With `mem`, the
/// run has that data memory (else a memory instruction is unencoded).
pub fn segment(
    s: &mut Script,
    m: &Module,
    p: &Proc,
    (start, first): (usize, &str),
    (words, mem): (&[String], Option<&Mem>),
    (cuts, div): (&HashSet<Label>, Option<&crate::rmir_div::Chains>),
) -> Result<Segment, EncodeError> {
    segment_with_calls(s, (m, p), (start, first), (words, mem), (cuts, div, None))
}

pub(crate) fn segment_with_calls(
    s: &mut Script,
    (m, p): (&Module, &Proc),
    (start, first): (usize, &str),
    (words, mem): (&[String], Option<&Mem>),
    (cuts, div, calls): (
        &HashSet<Label>,
        Option<&crate::rmir_div::Chains>,
        Option<&crate::rmir_scall::Sites>,
    ),
) -> Result<Segment, EncodeError> {
    let mut e = Enc {
        m,
        s,
        stack: vec![],
        known: Known::default(),
        div,
        calls,
    };
    let mut b = Body::new(p);
    b.cuts.clone_from(cuts);
    // the blocks the segment runs, and how many of their labels it reaches
    let (mut runs, mut todo) = (HashSet::from([start]), vec![start]);
    b.need = vec![0; p.blocks.len()];
    while let Some(k) = todo.pop() {
        for l in p.blocks[k]
            .tail
            .labels()
            .iter()
            .filter(|l| !cuts.contains(l))
        {
            let t = *b
                .heads
                .get(l)
                .ok_or_else(|| b.malformed(format!("label L{} lands nowhere", l.0)))?;
            b.need[t] += 1;
            if runs.insert(t) {
                todo.push(t);
            }
        }
    }
    let at = |guard: String| Arrival {
        guard,
        words: words.to_vec(),
        parks: vec![machine::live(); words.len()],
        side: match mem {
            Some(m) => Side::machine(&[], &[], Some(m.clone())),
            None => Side::words(),
        },
    };
    match &p.blocks[start].head {
        Link::Ends(_) => {}
        Link::Jump(l, _) => drop(b.pending.insert(*l, at("true".to_string()))),
        Link::Fork(f) => {
            b.need[start] = 2;
            b.pending.insert(f.labels[0], at(first.to_string()));
            b.pending.insert(f.labels[1], at(not(first)));
        }
    }
    let (visited, end) = b.visit(&mut e, vec![start], &at("true".to_string()))?;
    if visited != runs.len() {
        return Err(b.malformed("a segment's blocks have a cycle that no cut label breaks"));
    }
    let conds: Vec<String> = b.stops.into_iter().map(|(c, _)| c).collect();
    Ok(Segment {
        arrivals: b
            .arrivals
            .into_iter()
            .map(|(l, a)| (l, a.guard, a.words, a.side.mem.map(|m| m.array)))
            .collect(),
        end: end.map(|a| (a.guard, a.words, a.side.mem.map(|m| m.array))),
        stops: machine::any(&conds),
    })
}
