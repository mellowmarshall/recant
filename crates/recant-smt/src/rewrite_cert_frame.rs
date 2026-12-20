//! Frame-rule projection for the `rewrite` certificate (issue #2198):
//! omits store positions that flow untouched from the same producer slot
//! (`head[i]` or `call_k.results[j]`) to the same consumer slot
//! (`call_{k'}.args[j']` or `tail[t]`) in both block versions, with no
//! read, write, flag, memory, or condition reference anywhere in either
//! block. Such positions emit identical symbols on both sides, so their
//! pairwise equalities are tautologies and they cannot trigger a stop.

use crate::rmir_block::reads;
use recant_mir::ir::{Block, Instr, Link, Value, Values};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Origin {
    Head(usize),
    CallOut(usize, usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sink {
    CallIn(usize, usize),
    Tail(usize),
}

/// The two blocks projected onto their touched store positions, alongside
/// the original slot indices retained for stable SMT-LIB variable names.
pub(crate) struct Projected {
    pub(crate) x: Block,
    pub(crate) y: Block,
    pub(crate) head_idx: Vec<usize>,
    pub(crate) call_out_idx: Vec<Vec<usize>>,
}

struct WireCounts {
    dirty: HashSet<Value>,
    defs: HashMap<Value, usize>,
    uses: HashMap<Value, usize>,
}

impl WireCounts {
    fn of(b: &Block, calls: &[(&Values, &Values)]) -> Self {
        let mut dirty = HashSet::new();
        let mut defs = HashMap::new();
        let mut uses = HashMap::new();
        if let Link::Fork(f) = &b.head {
            dirty.extend(reads(&f.cond));
        }
        if let Link::Fork(f) = &b.tail {
            dirty.extend(reads(&f.cond));
        }
        for v in b.head.values().iter() {
            *defs.entry(v).or_default() += 1;
        }
        for v in b.tail.values().iter() {
            *uses.entry(v).or_default() += 1;
        }
        for ins in &b.body {
            match ins {
                Instr::Update { dst, src, e, .. } => {
                    dirty.insert(*dst);
                    dirty.insert(*src);
                    dirty.extend(reads(e));
                }
                Instr::Mem { dst, src, addr, .. } => {
                    dirty.insert(*dst);
                    dirty.insert(*src);
                    dirty.extend(reads(addr));
                }
                Instr::Swap { dst, src } => {
                    dirty.extend([dst.0, dst.1, src.0, src.1]);
                }
                Instr::Flag { dst, src, .. } => {
                    dirty.extend([*dst, *src]);
                }
                Instr::Call { .. } => {}
            }
        }
        for &(args, results) in calls {
            for v in args.iter() {
                *uses.entry(v).or_default() += 1;
            }
            for v in results.iter() {
                *defs.entry(v).or_default() += 1;
            }
        }
        Self { dirty, defs, uses }
    }

    fn clean(&self, v: Value) -> bool {
        !self.dirty.contains(&v)
            && self.defs.get(&v).copied().unwrap_or(0) == 1
            && self.uses.get(&v).copied().unwrap_or(0) == 1
    }
}

fn call_slices(b: &Block) -> Vec<(&Values, &Values)> {
    b.body
        .iter()
        .filter_map(|ins| match ins {
            Instr::Call { args, results, .. } => Some((args, results)),
            _ => None,
        })
        .collect()
}

fn identity(x: &Block, y: &Block, calls_x: &[(&Values, &Values)]) -> Projected {
    Projected {
        x: x.clone(),
        y: y.clone(),
        head_idx: (0..x.head.values().len()).collect(),
        call_out_idx: calls_x
            .iter()
            .map(|(_, res)| (0..res.len()).collect())
            .collect(),
    }
}

fn origins(b: &Block, calls: &[(&Values, &Values)], counts: &WireCounts) -> HashMap<Value, Origin> {
    let mut map = HashMap::new();
    for (i, v) in b.head.values().iter().enumerate() {
        if counts.clean(v) {
            map.insert(v, Origin::Head(i));
        }
    }
    for (k, &(_, results)) in calls.iter().enumerate() {
        for (j, v) in results.iter().enumerate() {
            if counts.clean(v) {
                map.insert(v, Origin::CallOut(k, j));
            }
        }
    }
    map
}

fn consumers(
    b: &Block,
    calls: &[(&Values, &Values)],
    origin_map: &HashMap<Value, Origin>,
) -> HashMap<Origin, Sink> {
    let mut map = HashMap::new();
    for (k, &(args, _)) in calls.iter().enumerate() {
        for (j, v) in args.iter().enumerate() {
            if let Some(&o) = origin_map.get(&v) {
                map.insert(o, Sink::CallIn(k, j));
            }
        }
    }
    for (t, v) in b.tail.values().iter().enumerate() {
        if let Some(&o) = origin_map.get(&v) {
            map.insert(o, Sink::Tail(t));
        }
    }
    map
}

fn filter_values(vs: &Values, drop_mask: &[bool]) -> Values {
    vs.iter()
        .enumerate()
        .filter_map(|(i, v)| (!drop_mask[i]).then_some(v))
        .collect::<Vec<_>>()
        .into()
}

fn rewrite_link(link: &Link, drop_mask: &[bool]) -> Link {
    match link {
        Link::Ends(vs) => Link::Ends(filter_values(vs, drop_mask)),
        Link::Jump(l, vs) => Link::Jump(*l, filter_values(vs, drop_mask)),
        Link::Fork(f) => {
            let mut next = f.clone();
            next.values = filter_values(&f.values, drop_mask);
            Link::Fork(next)
        }
    }
}

fn rewrite_block(
    b: &Block,
    drop_head: &[bool],
    drop_in: &[Vec<bool>],
    drop_out: &[Vec<bool>],
    drop_tail: &[bool],
) -> Block {
    let mut call_idx = 0usize;
    let body = b
        .body
        .iter()
        .map(|ins| match ins {
            Instr::Call {
                dir,
                proc,
                args,
                results,
            } => {
                let k = call_idx;
                call_idx += 1;
                Instr::Call {
                    dir: *dir,
                    proc: *proc,
                    args: filter_values(args, &drop_in[k]),
                    results: filter_values(results, &drop_out[k]),
                }
            }
            other => other.clone(),
        })
        .collect();
    Block {
        head: rewrite_link(&b.head, drop_head),
        body,
        tail: rewrite_link(&b.tail, drop_tail),
    }
}

fn kept_indices(drop_mask: &[bool]) -> Vec<usize> {
    drop_mask
        .iter()
        .enumerate()
        .filter_map(|(i, &d)| (!d).then_some(i))
        .collect()
}

fn same_shape(x: &Block, y: &Block, cx: &[(&Values, &Values)], cy: &[(&Values, &Values)]) -> bool {
    std::mem::discriminant(&x.head) == std::mem::discriminant(&y.head)
        && std::mem::discriminant(&x.tail) == std::mem::discriminant(&y.tail)
        && x.head.values().len() == y.head.values().len()
        && x.tail.values().len() == y.tail.values().len()
        && cx.len() == cy.len()
        && cx
            .iter()
            .zip(cy)
            .all(|((ax, rx), (ay, ry))| ax.len() == ay.len() && rx.len() == ry.len())
}

/// Project `x` and `y` onto touched store positions, or fail closed to the
/// full unprojected pair when shapes or linearity invariants differ.
pub(crate) fn project(x: &Block, y: &Block) -> Projected {
    let (cx, cy) = (call_slices(x), call_slices(y));
    if !same_shape(x, y, &cx, &cy) {
        return identity(x, y, &cx);
    }
    let (cnt_x, cnt_y) = (WireCounts::of(x, &cx), WireCounts::of(y, &cy));
    let (ox, oy) = (origins(x, &cx, &cnt_x), origins(y, &cy, &cnt_y));
    let (con_x, con_y) = (consumers(x, &cx, &ox), consumers(y, &cy, &oy));

    let mut drop_head = vec![false; x.head.values().len()];
    let mut drop_tail = vec![false; x.tail.values().len()];
    let mut drop_in: Vec<Vec<bool>> = cx.iter().map(|(a, _)| vec![false; a.len()]).collect();
    let mut drop_out: Vec<Vec<bool>> = cx.iter().map(|(_, r)| vec![false; r.len()]).collect();
    let mut any_dropped = false;

    let mut malformed = false;
    let mut try_drop = |o: Origin| {
        let Some(&sink) = con_x.get(&o) else {
            return;
        };
        if con_y.get(&o) != Some(&sink) {
            return;
        }
        if let (Origin::CallOut(kd, _), Sink::CallIn(ku, _)) = (o, sink)
            && kd >= ku
        {
            malformed = true;
            return;
        }
        match o {
            Origin::Head(i) => drop_head[i] = true,
            Origin::CallOut(k, j) => drop_out[k][j] = true,
        }
        match sink {
            Sink::CallIn(k, j) => drop_in[k][j] = true,
            Sink::Tail(t) => drop_tail[t] = true,
        }
        any_dropped = true;
    };

    for (i, (vx, vy)) in x
        .head
        .values()
        .iter()
        .zip(y.head.values().iter())
        .enumerate()
    {
        if vx == vy
            && ox.get(&vx) == Some(&Origin::Head(i))
            && oy.get(&vy) == Some(&Origin::Head(i))
        {
            try_drop(Origin::Head(i));
        }
    }
    for (k, (&(_, rx), &(_, ry))) in cx.iter().zip(&cy).enumerate() {
        for (j, (vx, vy)) in rx.iter().zip(ry.iter()).enumerate() {
            let o = Origin::CallOut(k, j);
            if ox.get(&vx) == Some(&o) && oy.get(&vy) == Some(&o) {
                try_drop(o);
            }
        }
    }

    if malformed || !any_dropped {
        return identity(x, y, &cx);
    }

    Projected {
        x: rewrite_block(x, &drop_head, &drop_in, &drop_out, &drop_tail),
        y: rewrite_block(y, &drop_head, &drop_in, &drop_out, &drop_tail),
        head_idx: kept_indices(&drop_head),
        call_out_idx: drop_out.iter().map(|m| kept_indices(m)).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::project;
    use recant_mir::ir::{Block, Dir, Instr, Link, Value};

    #[test]
    fn duplicate_and_backward_call_wires_fail_closed() {
        let dup = Block {
            head: Link::Ends(vec![Value(0), Value(0)].into()),
            body: Vec::new(),
            tail: Link::Ends(vec![Value(0), Value(0)].into()),
        };
        let p = project(&dup, &dup);
        assert_eq!(p.head_idx, vec![0, 1]);

        let cycle = Block {
            head: Link::Ends(vec![Value(0)].into()),
            body: vec![
                Instr::Call {
                    dir: Dir::Forward,
                    proc: 0,
                    args: vec![Value(1)].into(),
                    results: vec![Value(2)].into(),
                },
                Instr::Call {
                    dir: Dir::Forward,
                    proc: 0,
                    args: vec![Value(0)].into(),
                    results: vec![Value(1)].into(),
                },
            ],
            tail: Link::Ends(vec![Value(2)].into()),
        };
        let p = project(&cycle, &cycle);
        assert_eq!(p.head_idx, vec![0]);
        assert_eq!(p.call_out_idx, vec![vec![0], vec![0]]);
    }

    #[test]
    fn identical_call_free_pass_through_projects_empty_and_keeps_shapes() {
        let b = Block {
            head: Link::Ends(vec![Value(0), Value(1)].into()),
            body: Vec::new(),
            tail: Link::Ends(vec![Value(0), Value(1)].into()),
        };
        let p = project(&b, &b);
        assert!(p.head_idx.is_empty());
        assert!(p.x.head.values().is_empty());
        assert!(p.y.tail.values().is_empty());
    }
}
