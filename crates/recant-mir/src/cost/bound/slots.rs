use super::Delta;
use crate::ir::{Block, Expr, FlagOp, Instr, UpdateOp, Value};
use std::collections::HashMap;

#[doc = "What the statements `range` of a forward pass of `blk` do to each of"]
#[doc = "the `n` store variables (the slots followed from the head), and, with"]
#[doc = "`tail`, the tail's slots. A call at `range.end` (not run) passes its"]
#[doc = "arguments: one out of its slot writes the slot's variable."]
pub(crate) fn span(
    blk: &Block,
    n: usize,
    writes: &[Vec<bool>],
    range: std::ops::Range<usize>,
    tail: bool,
) -> Vec<Delta> {
    let mut at: HashMap<_, usize> = blk
        .head
        .values()
        .iter()
        .enumerate()
        .map(|(i, v)| (v, i))
        .collect();
    let mut d = vec![Delta::Off(0); n];
    for (j, i) in blk.body.iter().enumerate() {
        if j == range.end
            && let Instr::Call { args, .. } = i
        {
            for (s, v) in args.iter().enumerate() {
                if at.get(&v) != Some(&s) {
                    any(&mut d, Some(s));
                }
            }
        }
        let into = range.contains(&j).then_some(d.as_mut_slice());
        step(i, &mut at, into, writes);
    }
    if tail {
        for (i, v) in blk.tail.values().iter().enumerate() {
            if at.get(&v) != Some(&i) {
                any(&mut d, Some(i));
            }
        }
    }
    d
}

#[doc = "Variable `k` (when a store variable of `d`'s) written otherwise."]
fn any(d: &mut [Delta], k: Option<usize>) {
    if let Some(k) = k.filter(|k| *k < d.len()) {
        d[k] = Delta::Any;
    }
}

#[doc = "One statement `i` of a forward pass: its slots moved in `at`, its"]
#[doc = "changes added to `d`."]
fn step(i: &Instr, at: &mut HashMap<Value, usize>, d: Option<&mut [Delta]>, writes: &[Vec<bool>]) {
    match i {
        Instr::Update { op, dst, src, e } => {
            let k = at.remove(src);
            if let Some(k) = k {
                at.insert(*dst, k);
            }
            if let Some(d) = d {
                let add = match (op, e) {
                    (UpdateOp::Add, Expr::Lit(c)) => Some(*c),
                    (UpdateOp::Sub, Expr::Lit(c)) => Some(c.wrapping_neg()),
                    (UpdateOp::Xor | UpdateOp::Rotl | UpdateOp::Rotr, Expr::Lit(0)) => Some(0),
                    _ => None,
                };
                match (k.and_then(|k| d.get_mut(k)), add) {
                    (Some(Delta::Off(o)), Some(c)) => *o = o.wrapping_add(c),
                    _ => any(d, k),
                }
            }
        }
        Instr::Swap { dst, src } => {
            let (a, b) = (at.remove(&src.0), at.remove(&src.1));
            if let (Some(a), Some(b)) = (a, b) {
                at.insert(dst.0, a);
                at.insert(dst.1, b);
            }
            if let Some(d) = d {
                any(d, a);
                any(d, b);
            }
        }
        Instr::Call {
            proc,
            args,
            results,
            ..
        } => {
            if let Some(d) = d {
                for (i, v) in args.iter().enumerate() {
                    if at.get(&v) != Some(&i) {
                        any(d, Some(i));
                    }
                }
                for (k, x) in d.iter_mut().enumerate() {
                    if writes.get(*proc).is_none_or(|w| w[k]) {
                        *x = Delta::Any;
                    }
                }
            }
            at.clear();
            at.extend(results.iter().enumerate().map(|(i, v)| (v, i)));
        }
        Instr::Mem { dst, src, .. } | Instr::Flag { dst, src, .. } => {
            let k = at.remove(src);
            if let Some(k) = k {
                at.insert(*dst, k);
            }
            if let Some(d) = d
                && !matches!(
                    i,
                    Instr::Flag {
                        op: FlagOp::Park { .. } | FlagOp::Wake { .. },
                        ..
                    }
                )
            {
                any(d, k);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Delta::*, span, writes};

    #[test]
    fn span_tracks_slots_around_partial_ranges_and_call_boundaries() {
        let parse = |call, tail| {
            crate::parse::parse(&format!(
                "vars k a b\nproc helper\nbegin(%0, %1, %2)\n  %3 := %1 += 1\n  end(%0, %3, %2)\n\
                 proc r\nbegin(%0, %1, %2)\n  %3 := %0 -= 1\n  %4 := %1 += 5\n  ({call})\n\
                 \x20 %8 := %5 += 2\n  end({tail})\n\
                 proc main\nbegin(%0, %1, %2)\n  (%3, %4, %5) := call r(%0, %1, %2)\n  end(%3, %4, %5)\n"
            ))
            .expect("R-MIR")
        };
        let m = parse("%5, %6, %7) := call helper(%3, %4, %2", "%8, %6, %7");
        let (w, blk) = (writes(&m), &m.procs[1].blocks[0]);
        assert_eq!(
            span(blk, 3, &w, 0..2, false),
            [Off(u32::MAX), Off(5), Off(0)]
        );
        assert_eq!(span(blk, 3, &w, 3..4, true), [Off(2), Off(0), Off(0)]);
        assert_eq!(
            span(blk, 3, &w, 0..1, true),
            [Off(u32::MAX), Off(0), Off(0)]
        );
        assert_eq!(span(blk, 3, &w, 0..4, true), [Off(1), Any, Off(0)]);

        let moved = parse("%5, %6, %7) := call helper(%4, %3, %2", "%6, %8, %7");
        let (wm, mb) = (writes(&moved), &moved.procs[1].blocks[0]);
        assert_eq!(span(mb, 3, &wm, 0..2, false), [Any, Any, Off(0)]);
        assert_eq!(
            span(mb, 3, &wm, 0..1, false),
            [Off(u32::MAX), Off(0), Off(0)]
        );
        assert_eq!(span(mb, 3, &wm, 0..1, true), [Any, Any, Off(0)]);
    }
}
