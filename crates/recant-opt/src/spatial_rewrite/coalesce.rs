use super::{Error, Objective, SpatialOptConfig, frame, simplify};
use crate::spatial_mir_opt::{OptimizedSpatialProgram, optimize_spatial_program};
use recant_mir::spatial::{
    ChannelId,
    ChannelOp::{self, *},
    ChannelSpec, LinkKind, SpatialProgram, cost, wf,
};
use std::collections::BTreeMap;

fn endpoint(ops: &[ChannelOp], ch: &ChannelSpec, sending: bool) -> Option<Vec<ChannelOp>> {
    let mut result = Vec::new();
    let mut pending = Vec::new();
    let count = usize::from(32 / ch.word_bits);
    let channel = ch.id;
    let mut frames = 0;
    for &op in ops {
        let reg = match op {
            Send { channel: c, reg } if c == channel && sending => reg,
            Recv { channel: c, reg } if c == channel && !sending => reg,
            Commit { channel: c } | Unsend { channel: c, .. } | Unrecv { channel: c, .. }
                if c == channel =>
            {
                return None;
            }
            _ if !pending.is_empty() => return None,
            _ => {
                result.push(op);
                continue;
            }
        };
        if pending.contains(&reg) {
            return None;
        }
        pending.push(reg);
        if pending.len() == count {
            let reg = pending[0];
            if sending {
                result.extend(frame::pack(&pending, ch.word_bits));
                result.push(Send { channel, reg });
            } else {
                result.push(Recv { channel, reg });
                result.extend(frame::unpack(&pending, ch.word_bits));
            }
            pending.clear();
            frames += 1;
        }
    }
    if frames == 0 || !pending.is_empty() {
        return None;
    }
    simplify(&mut result);
    Some(result)
}

pub(super) fn candidate(p: &SpatialProgram, i: usize) -> Option<SpatialProgram> {
    let ch = &p.topology.channels[i];
    if !matches!(ch.word_bits, 8 | 16) || ch.link == LinkKind::SyncWire {
        return None;
    }
    let mut trial = p.clone();
    for r in &mut trial.regions {
        if r.region == ch.src || r.region == ch.dst {
            r.ops = endpoint(&r.ops, ch, r.region == ch.src)?;
        }
    }
    trial.topology.channels[i].word_bits = 32;
    wf::check(&trial).ok()?;
    Some(trial)
}

fn link_score(p: &SpatialProgram, id: ChannelId, goal: Objective) -> Result<f64, Error> {
    let row = cost::report(p)?
        .links
        .into_iter()
        .find(|l| l.id == id)
        .ok_or(Error::Structure)?;
    Ok(match goal {
        Objective::MinEnergy => row.total_pj,
        Objective::MinEdp => row.total_pj * row.total_latency_ps as f64,
    })
}

/// Consider complete streams in declaration order. Keep the original slot
/// count until sizing, so grouping never relies on an assumed credit saving.
/// MIR currently prices bits, so equal payloads tie on link energy. EDP
/// can improve by avoiding flights, particularly where existing endpoint
/// codecs cancel. Require a strict win on the link and on the whole batch
/// both before and after placement, including all remaining local work.
pub(super) fn place(
    p: &mut SpatialProgram,
    config: &SpatialOptConfig,
    frames: &mut BTreeMap<ChannelId, u16>,
) -> Result<OptimizedSpatialProgram, Error> {
    let mut best = optimize_spatial_program(p, config.clone())?;
    for i in 0..p.topology.channels.len() {
        let ch = &p.topology.channels[i];
        if config
            .initial
            .as_ref()
            .is_some_and(|state| !state.channels[&ch.id].is_empty())
        {
            continue;
        }
        let Some(trial) = candidate(p, i) else {
            continue;
        };
        if link_score(&trial, ch.id, config.objective)? >= link_score(p, ch.id, config.objective)? {
            continue;
        }
        let Ok(placed) = optimize_spatial_program(&trial, config.clone()) else {
            continue;
        };
        if placed.baseline_cost < best.baseline_cost
            && placed.optimized_cost < best.optimized_cost
            && link_score(&placed.optimized, ch.id, config.objective)?
                < link_score(&best.optimized, ch.id, config.objective)?
        {
            frames.insert(ch.id, ch.word_bits);
            best = placed;
            *p = trial;
        }
    }
    Ok(best)
}
