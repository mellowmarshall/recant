//! Bind the original ONNX tensor bursts, reversible MIR programs and FFT
//! butterfly arrays to fresh, bounded executors for each measurement.

use super::{Activity, Depth, extract};
use crate::gals_exec::Dir;
use crate::hetero_kernels;
use crate::kernels::word16;
use crate::spatial_bridge::{
    cases::{self, BridgeCase},
    execute_and_verify_mir_parity,
};
use crate::spatial_fabric::{SpatialFabricError, SpatialLinkKind, profiles};
use recant_mir::spatial::{
    ChannelId, ChannelOp::*, LinkKind, RegionId, RegionProgram, RegionSpec, SpatialProgram,
    SpatialState,
};
use recant_mir::target::TargetArch;
use recant_workloads::{
    fft::Cq15,
    spatial_pipelines::{Policy, Schedule, fft8_q15},
};

fn placement(count: usize, bond: bool) -> Vec<u8> {
    (0..count).map(|i| u8::from(bond && i % 2 == 1)).collect()
}

/// ONNX skip and controller edges form odd cycles. Route same-tier edges
/// through independent one-register relays on the opposite die. Both hops
/// run on the timed fabric and enter the power and thermal ledgers.
fn route_bonds(p: &mut SpatialProgram, initial: &mut SpatialState, tiers: &mut Vec<u8>) {
    let t = &mut p.topology;
    for i in 0..t.channels.len() {
        let mut second = t.channels[i].clone();
        let tier = tiers[second.src.0 as usize];
        let dst = second.dst.0 as usize;
        if tiers[dst] != tier {
            continue;
        }
        let relay = RegionId(t.regions.len() as u32);
        let first = second.id;
        let last = ChannelId(t.channels.len() as u32);
        t.channels[i].dst = relay;
        second.id = last;
        second.src = relay;
        second.name.push_str("_relay");
        let mut ops = Vec::new();
        for op in &mut p.regions[dst].ops {
            if let Recv { channel, .. } = op
                && *channel == first
            {
                *channel = last;
                ops.extend([
                    Recv {
                        channel: first,
                        reg: 0,
                    },
                    Send {
                        channel: last,
                        reg: 0,
                    },
                ]);
            }
        }
        t.regions.push(RegionSpec {
            id: relay,
            name: format!("relay{i}"),
            arch: TargetArch::Adiabatic2Lal,
            clock_period_ps: t.regions[dst].clock_period_ps,
            local_words: 1,
        });
        p.regions.push(RegionProgram {
            region: relay,
            allows_horizon: false,
            ops,
        });
        t.channels.push(second);
        initial.registers.insert(relay, vec![0]);
        initial.channels.insert(last, Default::default());
        tiers.push(1 - tier);
    }
}

/// The original output port commits its tensor. Capture the same words in
/// zero registers instead, so the timed inverse covers the whole inference.
pub(super) fn onnx(case: &BridgeCase, depth: Depth) -> Result<Activity, String> {
    let mut p = case.program.clone();
    let mut initial = case.run.restored.clone();
    let output = p.regions.last_mut().ok_or("missing inference sink")?;
    let regs = initial
        .registers
        .get_mut(&output.region)
        .ok_or("missing output registers")?;
    output.allows_horizon = false;
    for (reg, op) in output.ops.iter_mut().enumerate() {
        let Commit { channel } = *op else {
            return Err("expected terminal ONNX commit".into());
        };
        *op = Recv { channel, reg };
    }
    let sink = output.region;
    regs.resize(output.ops.len(), 0);
    p.topology.regions[sink.0 as usize].local_words = regs.len();
    for ch in &mut p.topology.channels {
        ch.capacity = depth.capacity(ch.capacity);
    }
    let bond = p.topology.channels[0].link == LinkKind::HybridBond;
    let mut tiers = placement(p.regions.len(), bond);
    if bond {
        route_bonds(&mut p, &mut initial, &mut tiers);
    }
    let run = execute_and_verify_mir_parity(&p, &initial).map_err(|e| e.to_string())?;
    if run.post_commit_refusal.is_some()
        || case.run.committed.len() != 1
        || case.run.committed.values().next() != run.state.registers.get(&sink)
        || case
            .run
            .transfers
            .iter()
            .any(|(id, words)| run.transfers.get(id) != Some(words))
    {
        return Err("ONNX tensor parity or reversible output mismatch".into());
    }
    let widths: Vec<_> = p.topology.channels.iter().map(|c| c.word_bits).collect();
    Ok(extract(run.forward, &tiers, &widths)?)
}

/// Stream eight independent records of the heterogeneous pipeline. Each
/// owns disjoint register pairs, so the inverse can recover every input.
fn stream(p: &mut SpatialProgram, initial: &mut SpatialState) -> Result<(), String> {
    for region in &mut p.topology.regions {
        let regs = initial
            .registers
            .get_mut(&region.id)
            .ok_or("missing registers")?;
        *regs = regs.repeat(8);
        if region.id == RegionId(0) {
            for (index, pair) in regs.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                pair[0] ^= index as u32;
                pair[1] ^= (index as u32) << 16;
            }
        }
        region.local_words = regs.len();
    }
    for body in &mut p.regions {
        let original = body.ops.clone();
        for offset in (2..16).step_by(2) {
            for &op in &original {
                let mut next = op;
                match &mut next {
                    Send { reg, .. }
                    | Recv { reg, .. }
                    | AddImm { reg, .. }
                    | RotlImm { reg, .. } => *reg += offset,
                    XorReg { dst, src } => {
                        *dst += offset;
                        *src += offset;
                    }
                    _ => return Err("unexpected heterogeneous operation".into()),
                }
                body.ops.push(next);
            }
        }
    }
    Ok(())
}

pub(super) fn mir(link: LinkKind, depth: Depth, commit: bool) -> Result<(Activity, u64), String> {
    let capacity = depth.capacity(8);
    let (mut p, mut initial) = if commit {
        cases::linear(link, capacity, true)
    } else {
        cases::heterogeneous()
    }
    .map_err(|e| e.to_string())?;
    if !commit {
        stream(&mut p, &mut initial)?;
        for ch in &mut p.topology.channels {
            ch.link = link;
            ch.capacity = capacity;
        }
    }
    let run = execute_and_verify_mir_parity(&p, &initial).map_err(|e| e.to_string())?;
    let expected = commit.then_some(SpatialFabricError::HorizonNotReversible {
        horizon_events: 8,
        committed_words: 8,
    });
    if run.post_commit_refusal != expected
        || run.pre_commit.is_some() != commit
        || run.horizon.committed_words != if commit { 8 } else { 0 }
    {
        return Err("incorrect commit horizon refusal or checkpoint".into());
    }
    let tiers = placement(p.regions.len(), link == LinkKind::HybridBond);
    let widths: Vec<_> = p.topology.channels.iter().map(|c| c.word_bits).collect();
    Ok((
        extract(run.forward, &tiers, &widths)?,
        run.horizon.committed_words,
    ))
}

pub(super) fn fft(fabric: SpatialLinkKind, depth: Depth) -> Result<Activity, String> {
    let input = std::array::from_fn(|i| Cq15 {
        re: (i as i16 - 3) * 1000,
        im: if i % 2 == 0 { 500 } else { -500 } * i as i16,
    });
    let work = hetero_kernels::fft8(input)?;
    let capacity = depth.capacity(work.input[0].len());
    let golden = fft8_q15(
        &input,
        Schedule {
            policy: Policy::RoundRobin,
            capacity,
        },
    )
    .map_err(|e| format!("spatial FFT: {e:?}"))?;
    let (mut exec, techs, channels) =
        profiles::build_workload_fabric(&work, fabric, capacity, None, false)?;
    let initial = exec.state();
    exec.run(Dir::Forward, 500_000).map_err(|e| e.to_string())?;
    let output = profiles::check_forward_state(&work, &initial, &exec.state())?;
    if output.into_iter().ne(golden
        .output
        .iter()
        .flat_map(|z| [word16(z.re), word16(z.im)]))
    {
        return Err("spatial FFT parity".into());
    }
    let forward = exec.stats();
    let (eo, oe) = profiles::expected_boundary_counts(fabric, &techs, 16);
    profiles::check_energy_and_eoe(work.name, &forward, 64, eo, oe)?;
    exec.run(Dir::Backward, 500_000)
        .map_err(|e| e.to_string())?;
    profiles::check_energy_and_eoe(work.name, &exec.stats(), 64, oe, eo)?;
    if exec.state() != initial {
        return Err("spatial FFT inverse".into());
    }
    let tiers = placement(techs.len(), fabric == SpatialLinkKind::HybridBond);
    Ok(extract(forward, &tiers, &vec![32; channels])?)
}
