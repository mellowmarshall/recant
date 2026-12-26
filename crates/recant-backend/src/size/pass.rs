//! One pass of a target's far fixpoint ([`super::target`]): each block's
//! count in it, and the labels the pass adds to its far labels.
//!
//! **The far check by block** (issue #185). [`Pass::grows`] is
//! [`far::grows`] on the pass's code: a near pair's distance is its
//! come-from's instruction index less its branch's, and a label's index
//! is its block's start (the counts of the blocks before it) plus its
//! index in its block. Each pair's ends are kept as (block, index in the
//! block) ([`Span`]), found once from the labels when the pass is
//! emitted; a recount ([`Pass::with`]) finds again only the ends in the
//! blocks it emits again, and the starts come from the counts. Each label
//! a pair names is defined once in a target's code (the assembler refuses
//! a label defined twice), in the block the graph puts it in
//! ([`crate::flow::Graph`]), so its end is in the same block in a
//! recount whose graph is the same. Only a branch end is found again: a
//! come-from label is in its block's head (`flow/link.rs`), after only
//! the fixed pair pieces (jump, cond-jump, cond-entry and the far forms,
//! each of a fixed length set by the graph and the far labels), and a
//! recount has the old pass's graph and far labels, so the label keeps
//! its index in a block emitted again (#285; a debug assertion checks
//! it). A pass under far labels no old pass had ([`Pass::redone`]) has
//! other pairs: its ends are found again from every block's labels.

use crate::emitted::{Emitted, Reads};
use crate::far::{self, Far};
use crate::flow::{Graph, ProcCode};
use crate::long;
use crate::regs::Layout;
use crate::{Error, Target};
use recant_mir::ir::Proc;
use std::collections::HashMap;
use std::sync::Arc;

/// One block's emitted code, counted.
#[derive(Debug)]
pub(super) struct Piece {
    /// Its instructions.
    pub(super) len: u32,
    /// Where each label its flow pieces define is, from the block's start
    /// ([`Emitted::labels`]).
    pub(super) labels: Vec<(String, u32)>,
    /// Its near conditional pairs ([`Emitted::shorts`]).
    pub(super) shorts: Vec<(String, String)>,
    /// Its call and return offsets ([`Emitted::links`]).
    pub(super) links: Vec<(String, String)>,
    pub(super) calls: Vec<long::Site>,
    /// The far labels it read ([`Emitted::reads`]).
    pub(super) reads: Reads,
}

impl Piece {
    /// The piece of `e`.
    pub(super) fn of(e: &Emitted) -> Piece {
        Piece {
            len: e.len,
            labels: e.labels.clone(),
            shorts: e.shorts.clone(),
            links: e.links.clone(),
            calls: e.calls.clone(),
            reads: e.reads.clone(),
        }
    }

    pub(super) fn from_emitted(e: Emitted) -> Piece {
        Piece {
            len: e.len,
            labels: e.labels,
            shorts: e.shorts,
            links: e.links,
            calls: e.calls,
            reads: e.reads,
        }
    }

    /// The index of label `l` from the block's start.
    fn at(&self, l: &str) -> Option<u32> {
        self.labels.iter().find(|(m, _)| m == l).map(|(_, o)| *o)
    }
}

pub(super) type CountedTarget = (Arc<Graph>, Vec<Arc<Piece>>, Vec<u32>);

pub(super) fn count_targets(
    targets: &[(Target, Proc, Vec<Arc<recant_mir::ir::Block>>)],
    stops: bool,
    layout: Layout,
) -> Result<(Vec<CountedTarget>, u32), Error> {
    let graphs: Vec<Arc<Graph>> = targets
        .iter()
        .map(|(_, code, _)| Arc::new(Graph::of(code, stops)))
        .collect();
    let total_blocks: usize = graphs.iter().map(|g| g.order().len()).sum();
    let workers = crate::compile_par::par_workers(total_blocks);
    let none = Far::new();
    if workers <= 1 {
        let mut counted = Vec::with_capacity(targets.len());
        let mut most = 0u32;
        for ((t, code, _), graph) in targets.iter().zip(graphs) {
            let mut pc = ProcCode::counting(code, &graph, *t, layout, (&none, long::NONE));
            let nblocks = pc.order().len();
            let mut pieces = Vec::with_capacity(nblocks);
            let mut slots_t = Vec::with_capacity(nblocks);
            for k in 0..nblocks {
                let e = pc.block(k)?;
                most = most.max(e.slots);
                slots_t.push(e.slots);
                pieces.push(Arc::new(Piece::from_emitted(e)));
            }
            counted.push((graph, pieces, slots_t));
        }
        return Ok((counted, most));
    }
    let lengths: Vec<usize> = graphs.iter().map(|g| g.order().len()).collect();
    let buckets = crate::compile_par::partition_lengths(&lengths, total_blocks, workers);
    let run_bucket = |bucket: &[(usize, std::ops::Range<usize>)]| {
        let mut out = Vec::with_capacity(bucket.len());
        let mut max_slots = 0u32;
        for (ti, range) in bucket {
            let (t, code, _) = &targets[*ti];
            let mut pc = ProcCode::counting(code, &graphs[*ti], *t, layout, (&none, long::NONE));
            let mut pieces = Vec::with_capacity(range.len());
            let mut slots_t = Vec::with_capacity(range.len());
            for k in range.clone() {
                let e = pc.block(k)?;
                max_slots = max_slots.max(e.slots);
                slots_t.push(e.slots);
                pieces.push(Arc::new(Piece::from_emitted(e)));
            }
            out.push((*ti, pieces, slots_t));
        }
        Ok::<_, Error>((out, max_slots))
    };
    let results = std::thread::scope(|s| {
        let mut handles = Vec::with_capacity(buckets.len().saturating_sub(1));
        for bucket in &buckets[1..] {
            handles.push(s.spawn(recant_meter::carry(move || run_bucket(bucket))));
        }
        let first = run_bucket(&buckets[0]);
        let mut out = Vec::with_capacity(buckets.len());
        out.push(first);
        for h in handles {
            out.push(h.join().expect("parallel count_targets worker panicked"));
        }
        out
    });
    let mut pieces_all: Vec<Vec<Arc<Piece>>> =
        lengths.iter().map(|&n| Vec::with_capacity(n)).collect();
    let mut slots_all: Vec<Vec<u32>> = lengths.iter().map(|&n| Vec::with_capacity(n)).collect();
    let mut most = 0u32;
    for r in results {
        let (parts, slots) = r?;
        most = most.max(slots);
        for (ti, pieces, slots_t) in parts {
            pieces_all[ti].extend(pieces);
            slots_all[ti].extend(slots_t);
        }
    }
    let counted = graphs
        .into_iter()
        .zip(pieces_all)
        .zip(slots_all)
        .map(|((g, p), s)| (g, p, s))
        .collect();
    Ok((counted, most))
}

/// A block emitted under a pass's far labels, charged as compiled
/// instructions (so a target with far labels is charged once a pass).
pub(super) fn charge(e: &Emitted) {
    charge_len(e.len);
}

pub(super) fn charge_len(len: u32) {
    recant_meter::charge(recant_meter::Unit::Compile, u64::from(len));
}

/// One end of a near pair: its block's emission position and its label's
/// index in the block.
#[derive(Clone, Copy, Debug)]
struct End {
    block: usize,
    at: u32,
}

/// A near pair of a pass: where it is among the pieces' pairs (the
/// emission position, its index in the block's pairs), and its ends.
#[derive(Clone, Copy, Debug)]
struct Span {
    pair: (usize, usize),
    s: End,
    t: End,
}

/// One emission of a target, a pass of its far fixpoint.
#[derive(Clone, Debug)]
pub(super) struct Pass {
    /// The far labels it is emitted with.
    pub(super) far: Arc<Far>,
    /// Its blocks, in emission order.
    pub(super) pieces: Vec<Arc<Piece>>,
    /// Its near pairs' ends, or a pair one of whose labels is not there.
    spans: Result<Arc<Vec<Span>>, (String, String)>,
}

impl Pass {
    /// Target `t`'s code `code` (graph `graph`) under `layout` and `far`,
    /// by block (the error, with the emission position of the block that
    /// fails).
    pub(super) fn emit(
        code: &Proc,
        graph: &Graph,
        t: Target,
        layout: Layout,
        far: &Far,
    ) -> Result<Pass, (Error, usize)> {
        let nb = graph.order().len();
        let workers = crate::compile_par::par_workers(nb);
        if workers <= 1 {
            let mut pc = ProcCode::counting(code, graph, t, layout, (far, long::NONE));
            let mut pieces = Vec::with_capacity(nb);
            for k in 0..nb {
                let e = pc.block(k).map_err(|e| (e, k))?;
                charge(&e);
                pieces.push(Arc::new(Piece::from_emitted(e)));
            }
            return Ok(Pass::new(Arc::new(far.clone()), pieces));
        }
        let chunk = nb.div_ceil(workers);
        let run_range = |start: usize, end: usize| -> (Vec<Arc<Piece>>, Option<(Error, usize)>) {
            let mut pc = ProcCode::counting(code, graph, t, layout, (far, long::NONE));
            let mut out = Vec::with_capacity(end - start);
            for k in start..end {
                match pc.block(k) {
                    Ok(e) => out.push(Arc::new(Piece::from_emitted(e))),
                    Err(e) => return (out, Some((e, k))),
                }
            }
            (out, None)
        };
        let ranges: Vec<(usize, usize)> = (0..workers)
            .map(|w| (w * chunk, ((w + 1) * chunk).min(nb)))
            .filter(|(s, e)| s < e)
            .collect();
        let results = std::thread::scope(|s| {
            let mut handles = Vec::with_capacity(ranges.len().saturating_sub(1));
            for &(start, end) in &ranges[1..] {
                handles.push(s.spawn(recant_meter::carry(move || run_range(start, end))));
            }
            let first = run_range(ranges[0].0, ranges[0].1);
            let mut out = Vec::with_capacity(ranges.len());
            out.push(first);
            for h in handles {
                out.push(h.join().expect("parallel size worker panicked"));
            }
            out
        });
        let mut pieces = Vec::with_capacity(nb);
        for (part, err) in results {
            for p in part {
                charge_len(p.len);
                pieces.push(p);
            }
            if let Some(err) = err {
                return Err(err);
            }
        }
        Ok(Pass::new(Arc::new(far.clone()), pieces))
    }

    pub(super) fn emit_from_prev(
        prev: &Pass,
        code: &Proc,
        graph: &Graph,
        t: Target,
        layout: Layout,
        far: &Far,
    ) -> Result<Pass, (Error, usize)> {
        let mut pc = ProcCode::counting(code, graph, t, layout, (far, long::NONE));
        let mut pieces = Vec::with_capacity(graph.order().len());
        for (k, old) in prev.pieces.iter().enumerate() {
            if old.reads.hold(far, long::NONE) {
                charge_len(old.len);
                pieces.push(Arc::clone(old));
            } else {
                let e = pc.block(k).map_err(|e| (e, k))?;
                charge(&e);
                pieces.push(Arc::new(Piece::from_emitted(e)));
            }
        }
        Ok(Pass::new(Arc::new(far.clone()), pieces))
    }

    /// The pass under `far` of the blocks `pieces`.
    pub(super) fn new(far: Arc<Far>, pieces: Vec<Arc<Piece>>) -> Pass {
        let spans = spans(&pieces).map(Arc::new);
        Pass { far, pieces, spans }
    }

    /// The pass under `far` (other far labels than this pass's) whose
    /// blocks are this pass's, but at the emission positions of `new`.
    pub(super) fn redone(&self, far: Arc<Far>, new: Vec<(usize, Arc<Piece>)>) -> Pass {
        let mut pieces = self.pieces.clone();
        for (k, p) in new {
            pieces[k] = p;
        }
        Pass::new(far, pieces)
    }

    pub(super) fn spans_ok(&self) -> bool {
        self.spans.is_ok()
    }

    /// The labels this pass adds to its far labels ([`far::grows`] on its
    /// code: module docs).
    pub(super) fn grows(&self) -> Result<Far, Error> {
        let spans = self.spans.as_ref().map_err(|(s, t)| Error::TooFar {
            msg: format!("no label {s} or {t}"),
        })?;
        let mut start = Vec::with_capacity(self.pieces.len());
        let mut n = 0u32;
        for p in &self.pieces {
            start.push(n);
            n += p.len;
        }
        let at = |e: End| i64::from(start[e.block] + e.at);
        let mut add = Far::new();
        for sp in spans.iter() {
            let s = &self.pieces[sp.pair.0].shorts[sp.pair.1].0;
            if !far::fits(at(sp.t) - at(sp.s)) && !self.far.contains(s) {
                add.insert(s.clone());
            }
        }
        Ok(add)
    }

    /// This pass with the blocks at the emission positions of `new`
    /// emitted again, each with the same pairs (`None`: a pair's label is
    /// not in the block it was in; module docs).
    pub(super) fn with(&self, new: Vec<(usize, Arc<Piece>)>) -> Option<Pass> {
        let mut pass = self.clone();
        let mut again = vec![false; pass.pieces.len()];
        for (k, p) in new {
            again[k] = true;
            pass.pieces[k] = p;
        }
        let Ok(spans) = &mut pass.spans else {
            return Some(pass);
        };
        let pieces = &pass.pieces;
        let find = |e: &mut End, l: &str| -> Option<()> {
            if again[e.block] {
                e.at = pieces[e.block].at(l)?;
            }
            Some(())
        };
        // a come-from end never moves in its block (module docs): checked
        // in debug builds, not found again
        #[cfg(debug_assertions)]
        for sp in spans.iter() {
            let t = &pieces[sp.pair.0].shorts[sp.pair.1].1;
            debug_assert!(
                !again[sp.t.block] || pieces[sp.t.block].at(t) == Some(sp.t.at),
                "{t} moved in its re-emitted block {}",
                sp.t.block
            );
        }
        if spans.iter().any(|sp| again[sp.s.block]) {
            for sp in Arc::make_mut(spans) {
                let s = &pieces[sp.pair.0].shorts[sp.pair.1].0;
                find(&mut sp.s, s)?;
            }
        }
        Some(pass)
    }
}

/// The ends of every near pair of `pieces` (a target's code by block), or
/// a pair one of whose labels is not there. A label defined twice is
/// taken at its last definition, as [`far::grows`]'s caller reads it.
fn spans(pieces: &[Arc<Piece>]) -> Result<Vec<Span>, (String, String)> {
    let mut end = HashMap::new();
    for (block, p) in pieces.iter().enumerate() {
        for (l, at) in &p.labels {
            end.insert(l.as_str(), End { block, at: *at });
        }
    }
    let mut out = Vec::new();
    for (k, p) in pieces.iter().enumerate() {
        for (i, (s, t)) in p.shorts.iter().enumerate() {
            let (Some(a), Some(b)) = (end.get(s.as_str()), end.get(t.as_str())) else {
                return Err((s.clone(), t.clone()));
            };
            out.push(Span {
                pair: (k, i),
                s: *a,
                t: *b,
            });
        }
    }
    Ok(out)
}
