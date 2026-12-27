use super::trace::{Replay, Trace, port};
use super::{Error, Timing, measure, verify};
use recant_mir::spatial::{ChannelOp, SpatialProgram, SpatialState};

pub(super) fn registers(op: ChannelOp) -> [Option<usize>; 2] {
    use ChannelOp::*;
    match op {
        Send { reg, .. }
        | Recv { reg, .. }
        | Unsend { reg, .. }
        | Unrecv { reg, .. }
        | AddImm { reg, .. }
        | RotlImm { reg, .. } => [Some(reg), None],
        XorReg { dst, src } => [Some(dst), Some(src)],
        SwapReg { a, b } => [Some(a), Some(b)],
        Commit { .. } => [None, None],
    }
}

#[doc = "Each movable transfer both reads and writes its register. Pops check
that it is zero and pushes clear it. Even a read-only XOR source conflicts."]
fn independent(moving: ChannelOp, other: ChannelOp) -> bool {
    if matches!(other, ChannelOp::Commit { .. }) {
        return false;
    }
    if let (Some((a, _)), Some((b, _))) = (port(moving), port(other))
        && a == b
    {
        return false;
    }
    let reg = registers(moving)[0];
    !registers(other).contains(&reg)
}

fn relocate<T>(items: &mut [T], from: usize, to: usize) {
    if from < to {
        items[from..=to].rotate_left(1);
    } else {
        items[to..=from].rotate_right(1);
    }
}

#[doc = "Try each transfer once in original instruction order. Probe all
positions reachable by adjacent independent swaps, including positions
past timing ties. Reject deadlocks and regressions on any timing metric."]
pub fn retime(program: &SpatialProgram, initial: &SpatialState) -> Result<SpatialProgram, Error> {
    let mut p = program.clone();
    let mut timing = measure(program, initial)?;
    for (index, body) in program.regions.iter().enumerate() {
        let mut order: Vec<_> = (0..body.ops.len()).collect();
        for (original, &op) in body.ops.iter().enumerate() {
            let Some((_, push)) = port(op) else { continue };
            if matches!(op, ChannelOp::Commit { .. }) {
                continue;
            }
            let from = order.iter().position(|&n| n == original).unwrap();
            let mut best = (timing, from);
            for earlier in [push, !push] {
                probe(&mut p, initial, index, from, earlier, &mut best)?;
            }
            timing = best.0;
            relocate(&mut p.regions[index].ops, from, best.1);
            relocate(&mut order, from, best.1);
        }
    }
    verify(program, &p, initial)?;
    Ok(p)
}

fn probe(
    p: &mut SpatialProgram,
    initial: &SpatialState,
    index: usize,
    from: usize,
    earlier: bool,
    best: &mut (Timing, usize),
) -> Result<(), Error> {
    let op = p.regions[index].ops[from];
    let mut pos = from;
    let delta = if earlier { -1 } else { 1 };
    while let Some(next) = pos.checked_add_signed(delta) {
        let ops = &mut p.regions[index].ops;
        if next >= ops.len() || !independent(op, ops[next]) {
            break;
        }
        ops.swap(pos, next);
        pos = next;
        let trace = Trace::new(p, initial);
        if let Replay::Live(timing) = trace.replay(&trace.capacities(p))?
            && timing.improves(best.0)
        {
            *best = (timing, pos);
        }
    }
    relocate(&mut p.regions[index].ops, pos, from);
    Ok(())
}
