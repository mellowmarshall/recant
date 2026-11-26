//! Multi-PE cluster mapping (slices 5 and 6): one program (straight-line
//! code, structured `if`s and calls) on a chain of `K` edge PEs, for a
//! program whose registers do not fit one.
//!
//! The 12 edge PEs of [`Topology::DEFAULT`] form a perimeter ring
//! ([`RING`]); lane `l` is the consecutive slice `RING[l·K .. (l+1)·K]`,
//! so `K` sites of a lane are neighbours on the mesh (a lane may bend
//! round a corner). Each site streams through its own first edge port.
//! Store variable `v` has the home `(v / chunk, r(1 + v mod chunk))`,
//! `chunk = ⌈vars / K⌉`: the store in contiguous chunks, one per site.
//!
//! One iteration of lane 0: each received variable is `RECV`d from its
//! home site's port (in store order on each site), the program runs as
//! the walk on `K` sites (`walk`, `cluster`), and each sent variable leaves through
//! its home site's port; [`super::mesh::place`] places it. Every other
//! lane runs the same slots, with each site's port and link directions
//! relabelled to its own (lane 0's port, previous and next directions to
//! the lane's own: a bijection, as the three differ on every ring PE).

use super::MAX_OPS;
use super::cluster;
use super::error::MapError;
use super::mesh::{self, Ev, Links};
use super::walk;
use super::{Lane, Mapped, Site, sent_vars};
use crate::config::{Config, SegmentBuilder, Topology};
use crate::kernels::Plan;
use crate::op::{Dir, Op, Reg};
use recant_mir::wf::Checked;

/// The perimeter ring of [`Topology::DEFAULT`], clockwise from PE 0.
pub(super) const RING: [usize; 12] = [0, 1, 2, 3, 7, 11, 15, 14, 13, 12, 8, 4];

/// The homes of `vars` store variables on `k` sites: contiguous chunks
/// in store order (a register past the file stands in as `r0`; the
/// site's plan refuses it, `Regs::check`).
pub(super) fn homes(vars: usize, k: usize) -> Vec<(usize, Reg)> {
    let chunk = vars.div_ceil(k).max(1);
    (0..vars)
        .map(|v| {
            let r = u8::try_from(1 + v % chunk)
                .ok()
                .and_then(Reg::new)
                .unwrap_or(Reg::ZERO);
            (v / chunk, r)
        })
        .collect()
}

/// The direction from `a` toward its neighbour `b`.
fn toward(topo: Topology, a: usize, b: usize) -> Option<Dir> {
    Dir::ALL
        .into_iter()
        .find(|&d| topo.neighbour(a, d) == Some(b))
}

/// Lane `l` of `k` sites on the ring.
fn ring_lane(topo: Topology, l: usize, k: usize) -> Lane {
    let sites = RING[l * k..(l + 1) * k]
        .iter()
        .map(|&pe| {
            let (dir, port) = topo.first_port(pe).expect("a ring PE is an edge PE");
            Site { pe, dir, port }
        })
        .collect();
    Lane { sites }
}

/// The link directions of each site of `lane`.
fn links(topo: Topology, lane: &Lane) -> Vec<Links> {
    let pe = |i: usize| lane.sites.get(i).map(|s| s.pe);
    (0..lane.sites.len())
        .map(|i| Links {
            prev: i
                .checked_sub(1)
                .and_then(pe)
                .and_then(|q| toward(topo, lane.sites[i].pe, q)),
            next: pe(i + 1).and_then(|q| toward(topo, lane.sites[i].pe, q)),
        })
        .collect()
}

/// `op` with its move direction `from[j]` replaced by `to[j]`.
fn relabel(op: Op, from: &[Option<Dir>; 3], to: &[Option<Dir>; 3]) -> Op {
    let Some(d) = op.dir() else {
        return op;
    };
    let j = from.iter().position(|&f| f == Some(d)).expect("a site dir");
    let dir = to[j].expect("the same link on every lane");
    match op {
        Op::Send { s, .. } => Op::Send { dir, s },
        Op::Recv { d, .. } => Op::Recv { d, dir },
        other => other,
    }
}

/// Map `c` onto `lanes.len()` lanes of `k ≥ 2` sites (the shape is
/// checked by the caller).
pub(super) fn cluster(
    c: &Checked,
    recv: &[usize],
    lanes: &[Vec<Vec<u32>>],
    k: usize,
) -> Result<Mapped, MapError> {
    let topo = Topology::DEFAULT;
    let vars = c.module().vars.len();
    let home = homes(vars, k);
    let body = walk::body(c, recv, &home, k)?;
    let sent = sent_vars(recv, &body, vars);
    let used: Vec<Lane> = (0..lanes.len()).map(|l| ring_lane(topo, l, k)).collect();
    let dirs: Vec<Vec<[Option<Dir>; 3]>> = used
        .iter()
        .map(|lane| {
            let ls = links(topo, lane);
            (lane.sites.iter().zip(ls))
                .map(|(s, l)| [Some(s.dir), l.prev, l.next])
                .collect()
        })
        .collect();
    let port = |v: usize| used[0].sites[home[v].0].dir;
    let recv_evs: Vec<Ev> = recv
        .iter()
        .map(|&v| {
            let (s, d) = home[v];
            Ev::Op(s, Op::Recv { d, dir: port(v) })
        })
        .collect();
    let sent_evs: Vec<Ev> = sent
        .iter()
        .map(|&v| {
            let (s, r) = home[v];
            Ev::Op(s, Op::Send { dir: port(v), s: r })
        })
        .collect();
    let chunks = cluster::wrap_chunks(&body.chunks, recv_evs, sent_evs);
    let links0 = links(topo, &used[0]);
    let records = lanes[0].len();
    let mut config = Config::new(topo);
    let mut inputs = Vec::new();
    for (lane, recs) in used.iter().zip(lanes) {
        for (s, site) in lane.sites.iter().enumerate() {
            config
                .consts
                .extend(body.regs[s].consts().map(|(r, k)| (site.pe, r, k)));
            let words: Vec<u32> = recs
                .iter()
                .flat_map(|rec| {
                    recv.iter()
                        .zip(rec)
                        .filter(|&(&v, _)| home[v].0 == s)
                        .map(|(_, &w)| w)
                })
                .collect();
            if !words.is_empty() {
                inputs.push((site.port, words));
            }
        }
    }
    let mut rec_segs = Vec::with_capacity(chunks.len());
    let mut iteration = Vec::new();
    for chunk in &chunks {
        let code = mesh::place(&chunk.evs, &links0)?;
        if iteration.len() + code[0].len() > MAX_OPS {
            return Err(MapError::TooLong {
                ops: iteration.len() + code[0].len(),
            });
        }
        iteration.extend_from_slice(&code[0]);
        let mut seg = SegmentBuilder::new(topo.pes());
        for (lane, d) in used.iter().zip(&dirs) {
            for (s, site) in lane.sites.iter().enumerate() {
                let ops: Vec<Op> = code[s]
                    .iter()
                    .map(|&op| relabel(op, &dirs[0][s], &d[s]))
                    .collect();
                seg.place_all(site.pe, 0, &ops);
            }
        }
        rec_segs.push(seg.finish(chunk.repeat));
    }
    let repeat = u32::try_from(records).expect("checked by the caller");
    if rec_segs.len() == 1 && rec_segs[0].repeat == 1 {
        rec_segs[0].repeat = repeat;
        config.segments = rec_segs;
    } else {
        for _ in 0..records {
            config.segments.extend(rec_segs.iter().cloned());
        }
    }
    let regs: Vec<(usize, usize, usize)> = (0..k)
        .map(|s| {
            let r = &body.regs[s];
            let n = home.iter().filter(|h| h.0 == s).count();
            (n, r.consts().count(), r.peak())
        })
        .collect();
    Ok(Mapped {
        plan: Plan { config, inputs },
        lanes: used,
        iteration,
        vars,
        sent,
        records,
        consts: regs.iter().map(|r| r.1).max().unwrap_or(0),
        temps: regs.iter().map(|r| r.2).max().unwrap_or(0),
        home,
        regs,
    })
}
