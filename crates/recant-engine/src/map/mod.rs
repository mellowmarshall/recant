//! The automatic mapper (issue #32, slices 1 to 8): a checked R-MIR
//! module of procedures made of straight-line code, structured `if`s,
//! guarded or unguarded `call`/`uncall`s and counted fixed-bound loops
//! onto the edge PEs of the array, one record per iteration
//! (spec/engine/README.md, "Automatic mapper").
//!
//! [`map`] selects the program into the operations of one PE (`walk`
//! over the tree of `region` on the sites of `cluster`, `loops` for
//! counted fixed-bound loops and `local`/`for` zero-assertions, `select`
//! with the `CSWAP` and bit-test forms of `patterns`, each `if` arm as
//! the guarded code of `guard`, and the register plan of `regs`). One
//! record `RECV`s the received variables
//! in store order from the PE's first edge port, runs the program (with
//! repeated `Config::segments` for counted loops) and `SEND`s back, in
//! store order, every variable that was received or is not proved clean
//! by `clean` or final constant 0 ([`Mapped::sent`]); a variable not
//! received starts at 0. Every temporary is cleared by its own uncompute,
//! every sent variable leaves through the port and every variable not
//! sent is proved to end at its starting 0, so every register is 0 again
//! after each record and the next record starts clean. Each segment is
//! padded by `sched::pad` and closed with `NOP`s until every register it
//! writes is valid, so back-to-back repeats and segments never fault. The
//! same slots run on 1 to [`MAX_LANES`] edge PEs (lanes), each with its
//! own records.
//!
//! Slices 5 to 7: a program whose registers do not fit one PE
//! ([`MapError::Registers`]) runs on a cluster of `K` neighbouring edge
//! PEs per lane (`spread`, the same `walk` on `K` sites, placed by
//! `mesh`), with its `if`s, calls and counted loops: [`map`] tries
//! `K = 2` to [`AUTO_SITES`] (at most `MAX_LANES / lanes`) and takes the
//! first that fits every PE, else gives the one-PE refusal; [`map_on`]
//! maps on a given `K` up to [`MAX_SITES`].

mod branch;
mod clean;
mod cluster;
mod error;
mod guard;
mod loop_classify;
mod loops;
mod mem;
mod mesh;
mod patterns;
mod preserve;
mod region;
mod regs;
mod select;
mod spread;
mod state;
mod telemetry;
mod walk;

pub use error::{MapError, Unsupported};
pub use telemetry::{MapFailure, MapTelemetry, StageTelemetry, map_with_telemetry};

use crate::config::{Config, Segment, SegmentBuilder, Topology};
use crate::kernels::{Plan, Run};
use crate::op::{Dir, NREGS, Op, Reg};
use crate::sched::pad;
use crate::timing::{PORT_TICKS, TICKS_PER_CYCLE, latency};
use recant_mir::wf::Checked;

/// The most slots one padded iteration may have.
pub const MAX_OPS: usize = 4096;

/// The most lanes: the edge PEs of [`Topology::DEFAULT`].
pub const MAX_LANES: usize = 12;

/// The most PEs (sites) of one lane: the perimeter ring of
/// [`Topology::DEFAULT`].
pub const MAX_SITES: usize = 12;

/// The most sites [`map`] tries on its own: `suite::arith::isqrt` and
/// `icbrt` fit at 3, while the lifted `q16::wrap_angle` (198 variables)
/// needs 9 and stays refused ([`map_on`] maps it on a given `K`).
pub const AUTO_SITES: usize = 4;

/// One PE of a lane: the PE and the first edge port it streams through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Site {
    /// The PE.
    pub pe: usize,
    /// The direction of its first edge port.
    pub dir: Dir,
    /// The port.
    pub port: usize,
}

/// One lane: one edge PE, or a chain of neighbouring edge PEs (slices 5
/// and 6),
/// with its own records.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lane {
    /// The sites, in chain order (site 0 first).
    pub sites: Vec<Site>,
}

/// A mapped program: the plan and what it is made of.
#[derive(Clone, Debug)]
pub struct Mapped {
    /// The configuration and the input streams.
    pub plan: Plan,
    /// The lanes (one PE each: in PE order; clusters: along the ring).
    pub lanes: Vec<Lane>,
    /// The unique closed chunks of one record on lane 0's site 0, joined
    /// in order (the other lanes differ only in their port and link
    /// directions). For loop-free programs this is one padded iteration;
    /// for counted loops each repeated loop chunk appears once.
    pub iteration: Vec<Op>,
    /// Store variables (the whole store, sent or not).
    pub vars: usize,
    /// Promoted data-memory words (`0` for [`map`] and [`map_on`]).
    pub msize: usize,
    /// The flat cells (`0..vars + msize`) each iteration sends, in flat store
    /// order: every received one and every one not proved to end at 0.
    pub sent: Vec<usize>,
    /// Records per lane (`config.segments[0].repeat` for a single unrepeated
    /// segment, else `config.repeat`).
    pub records: usize,
    /// Constant registers (on a cluster: the most of one site).
    pub consts: usize,
    /// Peak temporary depth (on a cluster: the most of one site).
    pub temps: usize,
    /// The home (site, register) of each flat cell (`0..vars + msize`):
    /// `(0, r(v + 1))` on one PE.
    pub home: Vec<(usize, Reg)>,
    /// Per site: (homed cells, constants, peak temporaries).
    pub regs: Vec<(usize, usize, usize)>,
}

impl Mapped {
    /// The output records of each lane of a finished run: per lane, per
    /// record, the [`Mapped::sent`] variables in store order (each site's
    /// port carries its homed sent variables, merged back here).
    pub fn outputs(&self, run: &Run) -> Vec<Vec<Vec<u32>>> {
        self.lanes
            .iter()
            .map(|lane| {
                let per: Vec<(Vec<usize>, &[u32])> = (lane.sites.iter().enumerate())
                    .map(|(s, site)| {
                        let at: Vec<usize> = (0..self.sent.len())
                            .filter(|&j| self.home[self.sent[j]].0 == s)
                            .collect();
                        (at, run.engine.output(site.port))
                    })
                    .filter(|(at, _)| !at.is_empty())
                    .collect();
                let records = (per.iter())
                    .map(|(at, out)| out.len() / at.len())
                    .min()
                    .unwrap_or(self.records);
                (0..records)
                    .map(|r| {
                        let mut rec = vec![0; self.sent.len()];
                        for (at, out) in &per {
                            let words = &out[r * at.len()..(r + 1) * at.len()];
                            at.iter().zip(words).for_each(|(&j, &w)| rec[j] = w);
                        }
                        rec
                    })
                    .collect()
            })
            .collect()
    }
}

/// The edge PEs of `topo` with their first port, in PE order.
fn edge_lanes(topo: Topology) -> Vec<Lane> {
    (0..topo.pes())
        .filter_map(|pe| {
            topo.first_port(pe).map(|(dir, port)| Lane {
                sites: vec![Site { pe, dir, port }],
            })
        })
        .collect()
}

/// The variables an iteration sends: every received one and every one
/// not proved to end at its starting 0 (`kept`).
fn sent(recv: &[usize], kept: &[bool], vars: usize) -> Vec<usize> {
    (0..vars)
        .filter(|i| recv.binary_search(i).is_ok() || !kept[*i])
        .collect()
}

/// Map `c` onto `lanes.len()` lanes. `recv` lists the variables each
/// record gives, in store order; `lanes[l][r]` is record `r` of lane `l`
/// (one word per `recv` entry). Every lane needs the same, non-zero number
/// of records. A lane is one edge PE; if the program does not fit one
/// ([`MapError::Registers`]), a cluster of the fewest PEs
/// `2 ≤ K ≤ AUTO_SITES` that fits with `lanes.len() ≤ MAX_LANES / K`
/// (slices 5 and 6), else the one-PE refusal.
pub fn map(c: &Checked, recv: &[usize], lanes: &[Vec<Vec<u32>>]) -> Result<Mapped, MapError> {
    map_mem(c, 0, recv, lanes)
}

/// Map `c` as [`map`] does, on lanes of exactly `sites` PEs each: 1 is
/// [`map`]'s one-PE mapping; 2 to [`MAX_SITES`] a cluster, which maps
/// the same programs (slice 6: structured `if`s and calls too).
pub fn map_on(
    c: &Checked,
    recv: &[usize],
    lanes: &[Vec<Vec<u32>>],
    sites: usize,
) -> Result<Mapped, MapError> {
    map_mem_on(c, 0, recv, lanes, sites)
}

/// Map `c` with `msize` bounded register-promoted data-memory words
/// (`m[0..msize]` promoted to flat cells `vars .. vars + msize`, slice 9).
/// `recv` lists received flat cells in `0..vars + msize`, strictly increasing.
/// With `msize == 0`, behaves identically to [`map`].
pub fn map_mem(
    c: &Checked,
    msize: usize,
    recv: &[usize],
    lanes: &[Vec<Vec<u32>>],
) -> Result<Mapped, MapError> {
    auto_sites(lanes.len(), |k| map_mem_on(c, msize, recv, lanes, k))
}

fn auto_sites(
    lanes: usize,
    mut attempt: impl FnMut(usize) -> Result<Mapped, MapError>,
) -> Result<Mapped, MapError> {
    let one = attempt(1);
    let Err(refusal @ MapError::Registers { .. }) = one else {
        return one;
    };
    for k in 2..=AUTO_SITES.min(MAX_LANES / lanes.max(1)) {
        match attempt(k) {
            Ok(m) => return Ok(m),
            Err(MapError::Registers { .. } | MapError::TooLong { .. }) => {}
            Err(_) => break,
        }
    }
    Err(refusal)
}

/// Map `c` with `msize` promoted data-memory words onto lanes of exactly
/// `sites` PEs each (`1..=MAX_SITES`). With `msize == 0`, behaves identically
/// to [`map_on`].
pub fn map_mem_on(
    c: &Checked,
    msize: usize,
    recv: &[usize],
    lanes: &[Vec<Vec<u32>>],
    sites: usize,
) -> Result<Mapped, MapError> {
    if sites == 0 || sites > MAX_SITES {
        return Err(MapError::Shape(format!("1..={MAX_SITES} sites")));
    }
    if c.module()
        .any_expr(|e| e.any_bin(|op| op.is_shift() || op.is_partial()))
    {
        return Err(MapError::Unsupported(Unsupported::Arithmetic));
    }
    let total = shape(c, msize, recv, lanes, MAX_LANES / sites)?;
    if total > MAX_OPS {
        return Err(MapError::Shape(format!(
            "store + memory exceeds {MAX_OPS} cells ({total})"
        )));
    }
    match sites {
        1 => single(c, msize, recv, lanes),
        k => spread::cluster(c, msize, recv, lanes, k),
    }
}

/// Refuse a lane, record or received-cell shape outside the mapper's
/// (at most `limit` lanes), returning `vars + msize`.
fn shape(
    c: &Checked,
    msize: usize,
    recv: &[usize],
    lanes: &[Vec<Vec<u32>>],
    limit: usize,
) -> Result<usize, MapError> {
    let vars = c.module().vars.len();
    let shape = |m: &str| Err(MapError::Shape(m.into()));
    if lanes.is_empty() || lanes.len() > limit {
        return Err(MapError::Shape(format!("1..={limit} lanes")));
    }
    if vars == 0 {
        return shape("a store of at least one variable");
    }
    let Some(total) = vars.checked_add(msize) else {
        return shape("too many memory words");
    };
    let records = lanes[0].len();
    if records == 0 || lanes.iter().any(|l| l.len() != records) {
        return shape("the same non-zero record count on every lane");
    }
    if u32::try_from(records).is_err() {
        return shape("too many records");
    }
    if recv.windows(2).any(|w| w[0] >= w[1]) || recv.iter().any(|&i| i >= total) {
        return shape("received variables in store order");
    }
    if lanes.iter().flatten().any(|r| r.len() != recv.len()) {
        return shape("one word per received variable in every record");
    }
    Ok(total)
}

/// The variables a record sends: every received one and every one not
/// proved to end at its starting 0 (`steps` mirror or final constant 0).
fn sent_vars(recv: &[usize], body: &walk::Body, total: usize, msize: usize) -> Vec<usize> {
    let mut kept = clean::kept(&body.steps, total, msize > 0);
    for (v, k) in kept.iter_mut().enumerate() {
        if body.known[v] == Some(0) {
            *k = true;
        }
    }
    sent(recv, &kept, total)
}

/// Install one record's segments into `config` for `records` records: a
/// single unrepeated segment folds `records` into its own `repeat`
/// (keeping loop-free configs identical to format 1); a multi-segment or
/// loop-repeated record stores `rec_segs` once and sets `config.repeat` to
/// `records`.
pub(super) fn install_segments(config: &mut Config, mut rec_segs: Vec<Segment>, records: usize) {
    let repeat = u32::try_from(records).expect("checked shape");
    if rec_segs.is_empty() {
        config.segments = rec_segs;
        return;
    }
    if rec_segs.len() == 1 && rec_segs[0].repeat == 1 {
        rec_segs[0].repeat = repeat;
        config.segments = rec_segs;
    } else {
        config.repeat = repeat;
        config.segments = rec_segs;
    }
}

/// The one-PE mapping (slices 1 to 4, 7, 9; the shape is checked).
fn single(
    c: &Checked,
    msize: usize,
    recv: &[usize],
    lanes: &[Vec<Vec<u32>>],
) -> Result<Mapped, MapError> {
    let topo = Topology::DEFAULT;
    let vars = c.module().vars.len();
    let total = vars + msize;
    let records = lanes[0].len();
    let body = walk::body(c, msize, recv, &spread::homes(total, 1), 1)?;
    let regs = &body.regs[0];
    let sent = sent_vars(recv, &body, total, msize);
    let lanes_used: Vec<Lane> = edge_lanes(topo).into_iter().take(lanes.len()).collect();
    let port_dir = |op: Op, dir: Dir| match op {
        Op::Recv { d, .. } => Op::Recv { d, dir },
        Op::Send { s, .. } => Op::Send { dir, s },
        other => other,
    };
    let recv_evs: Vec<mesh::Ev> = recv
        .iter()
        .map(|&i| {
            mesh::Ev::Op(
                0,
                Op::Recv {
                    d: regs.var(i),
                    dir: Dir::N,
                },
            )
        })
        .collect();
    let sent_evs: Vec<mesh::Ev> = sent
        .iter()
        .map(|&i| {
            mesh::Ev::Op(
                0,
                Op::Send {
                    dir: Dir::N,
                    s: regs.var(i),
                },
            )
        })
        .collect();
    let chunks = cluster::wrap_chunks(&body.chunks, recv_evs, sent_evs);
    let mut config = Config::new(topo);
    for lane in &lanes_used {
        let pe = lane.sites[0].pe;
        config.consts.extend(regs.consts().map(|(r, k)| (pe, r, k)));
    }
    let mut rec_segs = Vec::with_capacity(chunks.len());
    let mut iteration = Vec::new();
    for chunk in &chunks {
        let mut seg = SegmentBuilder::new(topo.pes());
        for (li, lane) in lanes_used.iter().enumerate() {
            let site = lane.sites[0];
            let ops: Vec<Op> = chunk
                .evs
                .iter()
                .map(|&ev| match ev {
                    mesh::Ev::Op(_, op) => port_dir(op, site.dir),
                    mesh::Ev::Move { .. } => unreachable!("one PE moves no word"),
                })
                .collect();
            let closed = close(&ops)?;
            seg.place_all(site.pe, 0, &closed);
            if li == 0 {
                if iteration.len() + closed.len() > MAX_OPS {
                    return Err(MapError::TooLong {
                        ops: iteration.len() + closed.len(),
                    });
                }
                iteration.extend(closed);
            }
        }
        rec_segs.push(seg.finish(chunk.repeat));
    }
    install_segments(&mut config, rec_segs, records);
    let inputs = lanes_used
        .iter()
        .zip(lanes)
        .map(|(lane, recs)| (lane.sites[0].port, recs.concat()))
        .collect();
    let (consts, temps) = (regs.consts().count(), regs.peak());
    Ok(Mapped {
        plan: Plan { config, inputs },
        lanes: lanes_used,
        iteration,
        vars,
        msize,
        sent,
        records,
        consts,
        temps,
        home: (0..total).map(|i| (0, regs.var(i))).collect(),
        regs: vec![(total, consts, temps)],
    })
}

/// Pad one iteration and append `NOP`s until every register it writes is
/// valid at its end, so the next iteration may read any register in its
/// first slot.
fn close(ops: &[Op]) -> Result<Vec<Op>, MapError> {
    let mut ops = pad(ops);
    let mut ready = [0u64; NREGS];
    for (i, &op) in ops.iter().enumerate() {
        if op == Op::Nop {
            continue;
        }
        let port = if matches!(op, Op::Recv { .. }) {
            PORT_TICKS
        } else {
            0
        };
        for r in op.write_regs().into_iter().flatten() {
            ready[r.index()] = i as u64 * TICKS_PER_CYCLE + latency(op.class()) + port;
        }
    }
    let end = ready.iter().copied().max().unwrap_or(0);
    while (ops.len() as u64) * TICKS_PER_CYCLE < end {
        ops.push(Op::Nop);
    }
    if ops.len() > MAX_OPS {
        return Err(MapError::TooLong { ops: ops.len() });
    }
    Ok(ops)
}
