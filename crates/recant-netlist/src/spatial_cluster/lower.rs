use super::*;
use crate::adiabatic::{AdiabaticFamily, MAX_WIRES};
use crate::adiabatic_lower::lower_netlist;
use crate::bits::{Word, rotl};
use crate::gates::{Bit, Graph};
use crate::netlist::Netlist;
use crate::spatial_bridge::{BridgeDomain, BridgeLinkKind};
use recant_mir::spatial::{ChannelOp, ChannelOp::*, LinkKind, SpatialProgram, wf};
use std::collections::BTreeSet;

/// Compile a closed forward program from empty FIFOs. Each MIR register
/// remains 32 bits, including on narrower links. The SPSC library supports
/// 1..=32 data bits and 1..=16 slots. Expansion is bounded by MAX_WIRES.
pub fn compile(name: &str, program: &SpatialProgram) -> Result<SpatialCluster> {
    wf::check(program).map_err(Error::Mir)?;
    if !crate::verilog::is_verilog_ident(name) {
        return Err(Error::Name);
    }
    let mut remaining = MAX_WIRES;
    let mut charge = |n: usize| -> Result<()> {
        remaining = remaining.checked_sub(n).ok_or(Error::Limit)?;
        Ok(())
    };
    let mut islands = BTreeMap::new();
    for r in &program.topology.regions {
        charge(r.local_words.saturating_mul(32).saturating_add(1))?;
        islands.insert(r.id, r.clone());
    }
    let mut commits = BTreeSet::new();
    for body in &program.regions {
        charge(body.ops.len())?;
        for op in &body.ops {
            match op {
                Commit { channel } => {
                    commits.insert(*channel);
                }
                Unsend { .. } | Unrecv { .. } => return Err(Error::ReverseOp),
                _ => {}
            }
        }
    }
    let mut links = BTreeMap::new();
    for ch in &program.topology.channels {
        let spec = BridgeSpec {
            name: format!("c{}", ch.id.0),
            word_bits: usize::from(ch.word_bits),
            capacity: ch.capacity,
            link: match ch.link {
                LinkKind::SyncWire => BridgeLinkKind::SyncWire,
                LinkKind::HybridBond => BridgeLinkKind::HybridBond,
                LinkKind::SerDes => BridgeLinkKind::SerDes,
                LinkKind::OpticalWdm => BridgeLinkKind::OpticalWdm,
            },
            src_domain: BridgeDomain::Lal2,
            dst_domain: BridgeDomain::Lal2,
            allow_commit_horizon: commits.contains(&ch.id),
        };
        spec.validate().map_err(Error::Bridge)?;
        charge(spec.word_bits * spec.capacity)?;
        links.insert(
            ch.id,
            Link {
                channel: ch.clone(),
                spec,
            },
        );
    }
    let mut steps = Vec::new();
    let mut slots = BTreeMap::<(ChannelId, bool), usize>::new();
    for (owner, op) in order(program, &links)? {
        let slot = match op {
            Send { channel, .. } | Recv { channel, .. } | Commit { channel } => {
                let cursor = slots
                    .entry((channel, matches!(op, Send { .. })))
                    .or_default();
                let slot = *cursor;
                *cursor = (slot + 1) % links[&channel].spec.capacity;
                slot
            }
            _ => 0,
        };
        let mut lower = |op, prefix| -> Result<Action> {
            let action = action(op, slot, &format!("step_{prefix}{}", steps.len()))?;
            if let Action::Compute { net, .. } = &action {
                charge(net.wires.len())?;
            }
            Ok(action)
        };
        let forward = lower(op, 'f')?;
        let backward = if matches!(op, Commit { .. }) {
            None
        } else {
            Some(lower(op.invert().map_err(Error::Mir)?, 'b')?)
        };
        steps.push(Step {
            owner,
            forward,
            backward,
        });
    }
    if steps.is_empty() {
        return Err(Error::Empty);
    }
    Ok(SpatialCluster {
        name: name.into(),
        islands,
        links,
        steps,
    })
}

/// Mirror MIR's round-robin ready set using only credits, never data or an
/// interpreter result. Only the two endpoints can change readiness on a move.
fn order(
    p: &SpatialProgram,
    links: &BTreeMap<ChannelId, Link>,
) -> Result<Vec<(RegionId, ChannelOp)>> {
    let mut pcs = vec![0; p.regions.len()];
    let mut ready = BTreeSet::new();
    let mut ranks = BTreeMap::new();
    let mut counts = BTreeMap::new();
    let mut total = 0;
    for (i, body) in p.regions.iter().enumerate() {
        ranks.insert(body.region, i);
        total += body.ops.len();
    }
    for &key in links.keys() {
        counts.insert(key, 0usize);
    }
    let mut cursor = 0;
    let mut result = Vec::new();
    let mut changed = (0..p.regions.len()).collect::<Vec<_>>();
    while result.len() < total {
        for i in changed.drain(..) {
            let enabled = match p.regions[i].ops.get(pcs[i]) {
                Some(Send { channel, .. }) => counts[channel] < links[channel].spec.capacity,
                Some(Recv { channel, .. } | Commit { channel }) => counts[channel] > 0,
                Some(_) => true,
                None => false,
            };
            if enabled {
                ready.insert(i);
            } else {
                ready.remove(&i);
            }
        }
        let &i = ready
            .range(cursor..)
            .next()
            .or_else(|| ready.first())
            .ok_or(Error::Mir(SpatialError::Deadlock))?;
        let body = &p.regions[i];
        let op = body.ops[pcs[i]];
        result.push((body.region, op));
        pcs[i] += 1;
        cursor = i + 1;
        changed.push(i);
        if let Send { channel, .. } | Recv { channel, .. } | Commit { channel } = op {
            let ch = &links[&channel].channel;
            let count = counts.entry(channel).or_default();
            if matches!(op, Send { .. }) {
                *count += 1;
                changed.push(ranks[&ch.dst]);
            } else {
                *count -= 1;
                changed.push(ranks[&ch.src]);
            }
        }
    }
    Ok(result)
}

fn action(op: ChannelOp, slot: usize, name: &str) -> Result<Action> {
    let transfer = |channel, reg, port| Action::Move {
        channel,
        slot,
        reg,
        port,
    };
    let regs = match op {
        Send { channel, reg } => return Ok(transfer(channel, Some(reg), Port::Send)),
        Recv { channel, reg } => return Ok(transfer(channel, Some(reg), Port::Recv)),
        Unsend { channel, reg } => return Ok(transfer(channel, Some(reg), Port::Unsend)),
        Unrecv { channel, reg } => return Ok(transfer(channel, Some(reg), Port::Unrecv)),
        Commit { channel } => return Ok(transfer(channel, None, Port::Commit)),
        AddImm { reg, .. } | RotlImm { reg, .. } => vec![reg],
        XorReg { dst, src } => vec![dst, src],
        SwapReg { a, b } if a == b => vec![a],
        SwapReg { a, b } => vec![a, b],
    };
    let mut graph = Graph::default();
    let start: Vec<Word> = (0..regs.len())
        .map(|i| (0..32).map(|bit| graph.input(i, bit)).collect())
        .collect();
    let mut mid = start.clone();
    match op {
        AddImm { imm, .. } => {
            let rhs: Word = (0..32).map(|bit| Bit::Const(imm >> bit & 1 != 0)).collect();
            mid[0] = crate::prefix::add(&mut graph, &start[0], &rhs, false);
        }
        XorReg { .. } => {
            mid[0] = (0..32)
                .map(|i| graph.xor(start[0][i], start[1][i]))
                .collect();
        }
        SwapReg { .. } => mid.reverse(),
        RotlImm { bits, .. } => mid[0] = rotl(&start[0], bits as usize),
        _ => unreachable!(),
    }
    let logic = Netlist {
        graph,
        vars: regs.iter().map(|r| format!("w{r}")).collect(),
        width: 32,
        start,
        mid,
        end: Vec::new(),
    };
    let net = lower_netlist(&logic, AdiabaticFamily::Lal2, name).map_err(Error::Gate)?;
    Ok(Action::Compute {
        regs,
        net: Box::new(net),
    })
}
