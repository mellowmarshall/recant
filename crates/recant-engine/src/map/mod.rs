//! The automatic mapper (issue #32, slices 1 to 4): a checked R-MIR
//! module of procedures made of straight-line code and structured `if`s
//! onto the edge PEs of the array, one record per iteration
//! (spec/engine/README.md, "Automatic mapper").
//!
//! [`map`] selects the program into the operations of one PE (`walk`
//! over the tree of `region`, `select` with the `CSWAP` and bit-test
//! forms of `patterns`, each `if` arm as the guarded code of `guard`,
//! and the register plan of `regs`). One iteration `RECV`s the received variables
//! in store order from the PE's first edge port, runs the program and
//! `SEND`s back, in store order, every variable that was received or is
//! not proved clean by `clean` ([`Mapped::sent`]); a variable not
//! received starts at 0. Every temporary is cleared by its own uncompute,
//! every sent variable leaves through the port and every variable not
//! sent is proved to end at its starting 0, so every register is 0 again
//! after each iteration and the next record starts clean. The iteration
//! is padded by `sched::pad` and closed with `NOP`s until every register
//! it writes is valid, so back-to-back iterations (the segment's
//! `repeat`, one per record) never fault. The same slots
//! run on 1 to [`MAX_LANES`] edge PEs (lanes), each with its own records.

mod clean;
mod error;
mod guard;
mod patterns;
mod region;
mod regs;
mod select;
mod walk;

pub use error::{MapError, Unsupported};

use crate::config::{Config, SegmentBuilder, Topology};
use crate::kernels::{Plan, Run};
use crate::op::{Dir, NREGS, Op};
use crate::sched::pad;
use crate::timing::{PORT_TICKS, TICKS_PER_CYCLE, latency};
use recant_mir::wf::Checked;

/// The most slots one padded iteration may have.
pub const MAX_OPS: usize = 4096;

/// The most lanes: the edge PEs of [`Topology::DEFAULT`].
pub const MAX_LANES: usize = 12;

/// One lane: an edge PE and the port it streams through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lane {
    /// The PE.
    pub pe: usize,
    /// The direction of its first edge port.
    pub dir: Dir,
    /// The port.
    pub port: usize,
}

/// A mapped program: the plan and what it is made of.
#[derive(Clone, Debug)]
pub struct Mapped {
    /// The configuration and the input streams.
    pub plan: Plan,
    /// The lanes, in PE order.
    pub lanes: Vec<Lane>,
    /// One padded iteration of lane 0 (the other lanes differ only in
    /// their port direction).
    pub iteration: Vec<Op>,
    /// Store variables (the whole store, sent or not).
    pub vars: usize,
    /// The variables each iteration sends, in store order: every received
    /// one and every one not proved to end at 0.
    pub sent: Vec<usize>,
    /// Records per lane (the segment's `repeat`).
    pub records: usize,
    /// Constant registers.
    pub consts: usize,
    /// Peak temporary depth.
    pub temps: usize,
}

impl Mapped {
    /// The output records of each lane of a finished run: per lane, per
    /// record, the [`Mapped::sent`] variables in store order.
    pub fn outputs(&self, run: &Run) -> Vec<Vec<Vec<u32>>> {
        self.lanes
            .iter()
            .map(|l| {
                if self.sent.is_empty() {
                    return vec![Vec::new(); self.records];
                }
                run.engine
                    .output(l.port)
                    .chunks(self.sent.len())
                    .map(<[u32]>::to_vec)
                    .collect()
            })
            .collect()
    }
}

/// The edge PEs of `topo` with their first port, in PE order.
fn edge_lanes(topo: Topology) -> Vec<Lane> {
    (0..topo.pes())
        .filter_map(|pe| {
            topo.first_port(pe)
                .map(|(dir, port)| Lane { pe, dir, port })
        })
        .collect()
}

/// Map `c` onto `lanes.len()` edge PEs. `recv` lists the variables each
/// record gives, in store order; `lanes[l][r]` is record `r` of lane `l`
/// (one word per `recv` entry). Every lane needs the same, non-zero number
/// of records.
pub fn map(c: &Checked, recv: &[usize], lanes: &[Vec<Vec<u32>>]) -> Result<Mapped, MapError> {
    let topo = Topology::DEFAULT;
    let vars = c.module().vars.len();
    let shape = |m: &str| Err(MapError::Shape(m.into()));
    let sites = edge_lanes(topo);
    let limit = MAX_LANES.min(sites.len());
    if lanes.is_empty() || lanes.len() > limit {
        return Err(MapError::Shape(format!("1..={limit} lanes")));
    }
    if vars == 0 {
        return shape("a store of at least one variable");
    }
    let records = lanes[0].len();
    if records == 0 || lanes.iter().any(|l| l.len() != records) {
        return shape("the same non-zero record count on every lane");
    }
    let Ok(repeat) = u32::try_from(records) else {
        return shape("too many records");
    };
    if recv.windows(2).any(|w| w[0] >= w[1]) || recv.iter().any(|&i| i >= vars) {
        return shape("received variables in store order");
    }
    if lanes.iter().flatten().any(|r| r.len() != recv.len()) {
        return shape("one word per received variable in every record");
    }
    let body = walk::body(c)?;
    let kept = clean::kept(&body.steps, vars);
    let sent: Vec<usize> = (0..vars)
        .filter(|i| recv.binary_search(i).is_ok() || !kept[*i])
        .collect();
    let lanes_used = &sites[..lanes.len()];
    let mut seg = SegmentBuilder::new(topo.pes());
    let mut config = Config::new(topo);
    let mut iteration = Vec::new();
    for (li, lane) in lanes_used.iter().enumerate() {
        let mut ops: Vec<Op> = recv
            .iter()
            .map(|&i| Op::Recv {
                d: body.regs.var(i),
                dir: lane.dir,
            })
            .collect();
        ops.extend_from_slice(&body.ops);
        ops.extend(sent.iter().map(|&i| Op::Send {
            dir: lane.dir,
            s: body.regs.var(i),
        }));
        let ops = close(&ops)?;
        seg.place_all(lane.pe, 0, &ops);
        config
            .consts
            .extend(body.regs.consts().map(|(r, k)| (lane.pe, r, k)));
        if li == 0 {
            iteration = ops;
        }
    }
    config.segments.push(seg.finish(repeat));
    let inputs = lanes_used
        .iter()
        .zip(lanes)
        .map(|(lane, recs)| (lane.port, recs.concat()))
        .collect();
    Ok(Mapped {
        plan: Plan { config, inputs },
        lanes: lanes_used.to_vec(),
        iteration,
        vars,
        sent,
        records,
        consts: body.regs.consts().count(),
        temps: body.regs.peak(),
    })
}

/// Pad one iteration and append `NOP`s until every register it writes is
/// valid at its end, so the next iteration may read any register in its
/// first slot.
fn close(ops: &[Op]) -> Result<Vec<Op>, MapError> {
    let mut ops = pad(ops);
    let mut ready = [0u64; NREGS];
    for (i, &op) in ops.iter().enumerate() {
        let port = if matches!(op, Op::Recv { .. }) {
            PORT_TICKS
        } else {
            0
        };
        for r in op.writes() {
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
