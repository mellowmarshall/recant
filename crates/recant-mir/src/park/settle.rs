use super::walk;
use super::{BlockFlags, EXTRA_ROUNDS, Fault, SettledFaults, Summary, Sums, round_with_faults};
use crate::ir::{Block, Dir, FlagOp, Instr, Module, Proc, Value, Values};
use crate::wf::CheckedFlow;

struct CallGraph {
    callees: Vec<Vec<usize>>,
    callers: Vec<Vec<usize>>,
    self_loop: Vec<bool>,
}

struct Staged {
    proc: usize,
    call: Summary,
    uncall: Summary,
    fwd_faults: Vec<Fault>,
    bwd_faults: Vec<Fault>,
}

pub(super) fn module_uses_park_or_borrow(m: &Module) -> bool {
    if !m.main.borrowed.is_empty()
        || m.procs.iter().any(|p| !p.borrowed.is_empty())
        || proc_has_park_or_wake(&m.main)
    {
        return true;
    }
    let mut srcs = Vec::new();
    let mut dsts = Vec::new();
    for p in &m.procs {
        if proc_has_park_or_wake(p) || !proc_preserves_untouched_slots(p, &mut srcs, &mut dsts) {
            return true;
        }
    }
    false
}

fn proc_has_park_or_wake(p: &Proc) -> bool {
    p.blocks.iter().any(|b| {
        b.body.iter().any(|ins| {
            matches!(
                ins,
                Instr::Flag {
                    op: FlagOp::Park { .. } | FlagOp::Wake { .. },
                    ..
                }
            )
        })
    })
}

fn proc_preserves_untouched_slots(p: &Proc, srcs: &mut Vec<Value>, dsts: &mut Vec<Value>) -> bool {
    p.blocks
        .iter()
        .all(|b| block_preserves_untouched_slots(b, srcs, dsts))
}

fn block_preserves_untouched_slots(
    b: &Block,
    srcs: &mut Vec<Value>,
    dsts: &mut Vec<Value>,
) -> bool {
    let mut in_vals = b.head.values();
    let mut seg_start = 0;
    for (i, ins) in b.body.iter().enumerate() {
        if let Instr::Call { args, results, .. } = ins {
            let seg = &b.body[seg_start..i];
            if !segment_preserves_untouched_slots(in_vals, seg, args, srcs, dsts) {
                return false;
            }
            in_vals = results;
            seg_start = i + 1;
        }
    }
    let tail = &b.body[seg_start..];
    segment_preserves_untouched_slots(in_vals, tail, b.tail.values(), srcs, dsts)
}

fn segment_preserves_untouched_slots(
    in_vals: &Values,
    seg: &[Instr],
    out_vals: &Values,
    srcs: &mut Vec<Value>,
    dsts: &mut Vec<Value>,
) -> bool {
    if seg.is_empty() {
        return in_vals == out_vals;
    }
    if in_vals.len() != out_vals.len() {
        return false;
    }
    srcs.clear();
    dsts.clear();
    for ins in seg {
        match ins {
            Instr::Update { dst, src, .. }
            | Instr::Mem { dst, src, .. }
            | Instr::Flag { dst, src, .. } => {
                srcs.push(*src);
                dsts.push(*dst);
            }
            Instr::Swap { dst, src } => {
                srcs.push(src.0);
                srcs.push(src.1);
                dsts.push(dst.0);
                dsts.push(dst.1);
            }
            Instr::Call { .. } => unreachable!(),
        }
    }
    if srcs.len() > 16 {
        srcs.sort_unstable();
        dsts.sort_unstable();
    }
    spans_match_or_in(in_vals, out_vals, srcs, dsts)
}

#[inline]
fn has_value(list: &[Value], v: Value) -> bool {
    if list.len() > 16 {
        list.binary_search(&v).is_ok()
    } else {
        list.contains(&v)
    }
}

fn spans_match_or_in(in_vals: &Values, out_vals: &Values, srcs: &[Value], dsts: &[Value]) -> bool {
    let mut a_it = in_vals.spans();
    let mut b_it = out_vals.spans();
    let mut a = (0u32, 0usize);
    let mut b = (0u32, 0usize);
    loop {
        while a.1 == 0 {
            match a_it.next() {
                Some((v, n)) => a = (v.0, n),
                None => return b.1 == 0 && b_it.next().is_none(),
            }
        }
        while b.1 == 0 {
            match b_it.next() {
                Some((v, n)) => b = (v.0, n),
                None => return false,
            }
        }
        let step = a.1.min(b.1);
        if a.0 != b.0 {
            if step > srcs.len() {
                return false;
            }
            for i in 0..step as u32 {
                if !has_value(srcs, Value(a.0.wrapping_add(i)))
                    || !has_value(dsts, Value(b.0.wrapping_add(i)))
                {
                    return false;
                }
            }
        }
        a.0 = a.0.wrapping_add(step as u32);
        a.1 -= step;
        b.0 = b.0.wrapping_add(step as u32);
        b.1 -= step;
    }
}

pub(super) fn all_live_main_blocks(
    main: &Proc,
    n_vars: usize,
    barriers: bool,
) -> Vec<Option<BlockFlags>> {
    main.blocks
        .iter()
        .map(|b| {
            let count = if barriers {
                let mut n = 2;
                for ins in &b.body {
                    if matches!(ins, Instr::Flag { .. } | Instr::Call { .. }) {
                        n += 1;
                    }
                }
                n
            } else {
                b.body.len() + 1
            };
            Some(vec![vec![None; n_vars]; count])
        })
        .collect()
}

fn build_call_graph(m: &Module) -> CallGraph {
    let np = m.procs.len();
    let mut callees = vec![Vec::new(); np];
    let mut callers = vec![Vec::new(); np];
    let mut self_loop = vec![false; np];
    for (p, proc) in m.procs.iter().enumerate() {
        for b in &proc.blocks {
            for ins in &b.body {
                if let Instr::Call { proc: q, .. } = ins {
                    let q = *q;
                    if q < np {
                        if q == p {
                            self_loop[p] = true;
                        }
                        callees[p].push(q);
                    }
                }
            }
        }
        callees[p].sort_unstable();
        callees[p].dedup();
        for &q in &callees[p] {
            callers[q].push(p);
        }
    }
    CallGraph {
        callees,
        callers,
        self_loop,
    }
}

fn tarjan_sccs(callees: &[Vec<usize>]) -> Vec<Vec<usize>> {
    let np = callees.len();
    let mut index = vec![u32::MAX; np];
    let mut lowlink = vec![0u32; np];
    let mut on_stack = vec![false; np];
    let mut stack = Vec::new();
    let mut frames: Vec<(usize, usize)> = Vec::new();
    let mut next_index = 0u32;
    let mut sccs = Vec::new();

    for start in 0..np {
        if index[start] != u32::MAX {
            continue;
        }
        index[start] = next_index;
        lowlink[start] = next_index;
        next_index += 1;
        stack.push(start);
        on_stack[start] = true;
        frames.push((start, 0));

        while let Some(&(v, ei)) = frames.last() {
            if ei < callees[v].len() {
                if let Some(top) = frames.last_mut() {
                    top.1 = ei + 1;
                }
                let w = callees[v][ei];
                if index[w] == u32::MAX {
                    index[w] = next_index;
                    lowlink[w] = next_index;
                    next_index += 1;
                    stack.push(w);
                    on_stack[w] = true;
                    frames.push((w, 0));
                } else if on_stack[w] {
                    lowlink[v] = lowlink[v].min(index[w]);
                }
            } else {
                if lowlink[v] == index[v] {
                    let mut comp = Vec::new();
                    while let Some(w) = stack.pop() {
                        on_stack[w] = false;
                        comp.push(w);
                        if w == v {
                            break;
                        }
                    }
                    sccs.push(comp);
                }
                frames.pop();
                if let Some(&(parent, _)) = frames.last() {
                    lowlink[parent] = lowlink[parent].min(lowlink[v]);
                }
            }
        }
    }
    sccs
}

pub(super) fn summaries_settled(
    c: &impl CheckedFlow,
    symmetric_zero_park: bool,
) -> (Sums, Vec<usize>, Option<SettledFaults>) {
    let m = c.module();
    let (n, np) = (m.vars.len(), m.procs.len());
    if np == 0 {
        return (
            Sums {
                call: Vec::new(),
                uncall: Vec::new(),
            },
            Vec::new(),
            Some((Vec::new(), Vec::new())),
        );
    }
    let graph = build_call_graph(m);
    let sccs = tarjan_sccs(&graph.callees);
    let has_recursion = sccs
        .iter()
        .any(|comp| comp.len() > 1 || graph.self_loop[comp[0]]);
    if !symmetric_zero_park && has_recursion && m.procs.iter().any(proc_has_park_or_wake) {
        return jacobi_summaries_settled(c);
    }
    let mut sums = Sums {
        call: vec![Summary::identity(n); np],
        uncall: vec![Summary::identity(n); np],
    };
    let mut fwd_faults: Vec<Vec<Fault>> = vec![Vec::new(); np];
    let mut bwd_faults: Vec<Vec<Fault>> = vec![Vec::new(); np];
    let mut comp_id = vec![0usize; np];
    for (cid, comp) in sccs.iter().enumerate() {
        for &p in comp {
            comp_id[p] = cid;
        }
    }
    let mut in_dirty = vec![false; np];
    let mut dirty = Vec::new();
    let mut next_dirty = Vec::new();
    let mut staged: Vec<Staged> = Vec::new();

    for (cid, comp) in sccs.iter().enumerate() {
        let recursive = comp.len() > 1 || graph.self_loop[comp[0]];
        if !recursive {
            let p = comp[0];
            let (ff, fs) = walk::proc(c, Some(p), Dir::Forward, &sums);
            let (bf, bs) = if symmetric_zero_park {
                (Vec::new(), fs.clone())
            } else {
                walk::proc(c, Some(p), Dir::Backward, &sums)
            };
            sums.call[p] = fs;
            sums.uncall[p] = bs;
            fwd_faults[p] = ff;
            bwd_faults[p] = bf;
            continue;
        }

        dirty.clear();
        dirty.extend_from_slice(comp);
        dirty.sort_unstable();
        let max_rounds = comp.len() + EXTRA_ROUNDS;
        let mut settled_comp = false;
        for _ in 0..max_rounds {
            staged.clear();
            for &p in &dirty {
                let (ff, fs) = walk::proc(c, Some(p), Dir::Forward, &sums);
                let (bf, bs) = if symmetric_zero_park {
                    (Vec::new(), fs.clone())
                } else {
                    walk::proc(c, Some(p), Dir::Backward, &sums)
                };
                staged.push(Staged {
                    proc: p,
                    call: fs,
                    uncall: bs,
                    fwd_faults: ff,
                    bwd_faults: bf,
                });
            }
            next_dirty.clear();
            for item in staged.drain(..) {
                let p = item.proc;
                let changed = item.call != sums.call[p] || item.uncall != sums.uncall[p];
                sums.call[p] = item.call;
                sums.uncall[p] = item.uncall;
                fwd_faults[p] = item.fwd_faults;
                bwd_faults[p] = item.bwd_faults;
                if changed {
                    for &caller in &graph.callers[p] {
                        if comp_id[caller] == cid && !in_dirty[caller] {
                            in_dirty[caller] = true;
                            next_dirty.push(caller);
                        }
                    }
                }
            }
            for &p in &next_dirty {
                in_dirty[p] = false;
            }
            if next_dirty.is_empty() {
                settled_comp = true;
                break;
            }
            std::mem::swap(&mut dirty, &mut next_dirty);
        }
        if !settled_comp {
            return jacobi_summaries_settled(c);
        }
    }
    (sums, Vec::new(), Some((fwd_faults, bwd_faults)))
}

fn jacobi_summaries_settled(c: &impl CheckedFlow) -> (Sums, Vec<usize>, Option<SettledFaults>) {
    let m = c.module();
    let (n, np) = (m.vars.len(), m.procs.len());
    let mut sums = Sums {
        call: vec![Summary::identity(n); np],
        uncall: vec![Summary::identity(n); np],
    };
    let mut moved = Vec::new();
    let mut settled = None;
    for _ in 0..np + EXTRA_ROUNDS {
        let (next, fwd_faults, bwd_faults) = round_with_faults(c, &sums);
        moved = (0..np)
            .filter(|&p| next.call[p] != sums.call[p] || next.uncall[p] != sums.uncall[p])
            .collect();
        sums = next;
        if moved.is_empty() {
            settled = Some((fwd_faults, bwd_faults));
            break;
        }
    }
    (sums, moved, settled)
}
