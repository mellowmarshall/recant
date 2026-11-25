//! The word routes and the slot reservation table of the FFT mapping
//! ([`super::fft`]): every operation goes to the earliest slot where its PE
//! is free and, for a move, the link latch is free from the `SEND` to the
//! `RECV`; a RELAY register holds one passing word at a time. The port
//! words are kept with their slots, so the controller's streams are in the
//! order the array takes and gives them.

use std::collections::BTreeMap;

use crate::config::{SegmentBuilder, Topology};
use crate::op::{Dir, Op, Reg};

/// A word the array sends out at a slot: `None` for a returned operand
/// or twiddle, else (position, 0 = re / 1 = im) of a result.
pub(crate) type OutWord = (usize, Option<(usize, usize)>);

/// The register an intermediate PE passes a word through.
pub(crate) const RELAY: Reg = Reg::r(30);

/// A word the controller streams in.
#[derive(Clone, Copy)]
pub(crate) enum In {
    Twiddle(u32),
    /// (bit-reversed position, 0 = re / 1 = im)
    Data(usize, usize),
}

/// One end of a word's route.
#[derive(Clone, Copy)]
pub(crate) enum End {
    Reg(Reg),
    Port,
}

/// Reserved PE slots and latches, and the port words in slot order.
pub(crate) struct Table {
    pub(crate) topo: Topology,
    pub(crate) seg: SegmentBuilder,
    pub(crate) busy: Vec<Vec<bool>>,
    pub(crate) latches: BTreeMap<(usize, Dir), Vec<(usize, usize)>>,
    pub(crate) relays: Vec<Vec<(usize, usize)>>,
    pub(crate) ins: Vec<Vec<(usize, In)>>,
    /// `None`: a word returned as garbage; else (position, component).
    pub(crate) outs: Vec<Vec<OutWord>>,
}

fn overlaps(list: &[(usize, usize)], a: usize, b: usize) -> bool {
    list.iter().any(|&(x, y)| x <= b && a <= y)
}

impl Table {
    pub(crate) fn free(&self, pe: usize, s: usize) -> bool {
        !self.busy[pe].get(s).copied().unwrap_or(false)
    }

    pub(crate) fn first_free(&self, pe: usize, from: usize) -> usize {
        (from..).find(|&s| self.free(pe, s)).expect("a free slot")
    }

    pub(crate) fn put(&mut self, pe: usize, s: usize, op: Op) {
        let b = &mut self.busy[pe];
        if b.len() <= s {
            b.resize(s + 1, false);
        }
        b[s] = true;
        self.seg.place(pe, s, op);
    }

    pub(crate) fn port(&self, pe: usize) -> (Dir, usize) {
        self.topo.first_port(pe).expect("an edge PE")
    }

    fn dir(&self, p: usize, q: usize) -> Dir {
        *Dir::ALL
            .iter()
            .find(|&&d| self.topo.neighbour(p, d) == Some(q))
            .expect("neighbours")
    }

    /// The route of one word along `path` (neighbouring PEs), from `src`
    /// on its first PE to `dst` on its last, starting at slot `lb` or
    /// later, with its last operation at `last_lb` or later. Returns the
    /// slots of the first and last operations.
    pub(crate) fn route(
        &mut self,
        path: &[usize],
        src: End,
        dst: End,
        lb: usize,
        last_lb: usize,
    ) -> (usize, usize) {
        let ops = (lb..)
            .find_map(|t| self.try_route(path, src, dst, t, last_lb))
            .expect("a route");
        for &(pe, s, op) in &ops {
            self.put(pe, s, op);
            if let Op::Send { dir, .. } = op
                && let Some(q) = self.topo.neighbour(pe, dir)
            {
                let r = ops.iter().find(|o| o.0 == q).expect("the receive").1;
                self.latches.entry((pe, dir)).or_default().push((s, r));
            }
            if let Op::Recv { d: RELAY, .. } = op {
                let out = ops
                    .iter()
                    .find(|o| o.0 == pe && o.1 > s)
                    .expect("the send")
                    .1;
                self.relays[pe].push((s, out));
            }
        }
        (ops[0].1, ops[ops.len() - 1].1)
    }

    fn try_route(
        &self,
        path: &[usize],
        src: End,
        dst: End,
        t: usize,
        last_lb: usize,
    ) -> Option<Vec<(usize, usize, Op)>> {
        let k = path.len() - 1;
        let dst_reg = |last: bool| match (last, dst) {
            (true, End::Reg(r)) => r,
            _ => RELAY,
        };
        let mut ops = Vec::new();
        let mut cur = t;
        let mut held = None;
        let mut carry = match src {
            End::Reg(r) => r,
            End::Port => {
                let d = dst_reg(k == 0);
                let s = self.first_free(path[0], if k == 0 { t.max(last_lb) } else { t });
                ops.push((
                    path[0],
                    s,
                    Op::Recv {
                        d,
                        dir: self.port(path[0]).0,
                    },
                ));
                held = (k > 0).then_some(s);
                cur = s + 1;
                d
            }
        };
        for i in 0..k {
            let (p, q) = (path[i], path[i + 1]);
            let dir = self.dir(p, q);
            let s = self.first_free(p, cur);
            if held.is_some_and(|h| overlaps(&self.relays[p], h, s)) {
                return None;
            }
            let last = i + 1 == k && matches!(dst, End::Reg(_));
            let d = dst_reg(last);
            let r = self.first_free(q, if last { (s + 1).max(last_lb) } else { s + 1 });
            if overlaps(self.latches.get(&(p, dir)).map_or(&[], Vec::as_slice), s, r) {
                return None;
            }
            ops.push((p, s, Op::Send { dir, s: carry }));
            ops.push((
                q,
                r,
                Op::Recv {
                    d,
                    dir: dir.opposite(),
                },
            ));
            held = (!last).then_some(r);
            carry = d;
            cur = r + 1;
        }
        if let End::Port = dst {
            let pe = path[k];
            let s = self.first_free(pe, cur.max(last_lb));
            if held.is_some_and(|h| overlaps(&self.relays[pe], h, s)) {
                return None;
            }
            ops.push((
                pe,
                s,
                Op::Send {
                    dir: self.port(pe).0,
                    s: carry,
                },
            ));
        }
        Some(ops)
    }
}

/// The PEs from `from` to `to`: rows first, then columns.
pub(crate) fn path(topo: Topology, from: usize, to: usize) -> Vec<usize> {
    let ((mut r, mut c), (tr, tc)) = (topo.pos(from), topo.pos(to));
    let mut out = vec![from];
    while r != tr {
        r = if r < tr { r + 1 } else { r - 1 };
        out.push(topo.pe(r, c));
    }
    while c != tc {
        c = if c < tc { c + 1 } else { c - 1 };
        out.push(topo.pe(r, c));
    }
    out
}

/// `pe` if it has an edge port, else its row neighbour toward the nearer
/// side edge.
pub(crate) fn edge_of(topo: Topology, pe: usize) -> usize {
    if topo.first_port(pe).is_some() {
        return pe;
    }
    let (r, c) = topo.pos(pe);
    topo.pe(
        r,
        if c <= (topo.cols - 1) / 2 {
            c - 1
        } else {
            c + 1
        },
    )
}
