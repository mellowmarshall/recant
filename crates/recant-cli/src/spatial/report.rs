use super::args::{Args, Direction};
use recant_engine::spatial_bridge::BridgeRunReport;
use recant_engine::spatial_fabric::SpatialRunStats;
use recant_mir::spatial::{Execution, SchedulePolicy};
use recant_mir::spatial_ast::{Declarations, LoweredSpatialProgram, Transfer};
use recant_syntax::render::string;

pub(super) fn topology(graph: &Declarations<'_>, json: bool) -> String {
    let mut regions = Vec::new();
    for region in &graph.regions {
        let name = region.name;
        let arch = region.arch;
        regions.push(if json {
            format!(r#"{{"name":{},"arch":"{arch}"}}"#, string(name))
        } else {
            format!("region {name} at {arch}")
        });
    }
    let mut channels = Vec::new();
    for channel in &graph.channels {
        let name = channel.name;
        let element = channel.element;
        let capacity = channel.capacity;
        let link = channel.link.name();
        let (src, dst) = (channel.src, channel.dst);
        let gates: Vec<_> = channel
            .sites
            .iter()
            .filter(|site| site.transfer == Transfer::Commit)
            .map(|site| site.procedure)
            .collect();
        channels.push(if json {
            format!(
                r#"{{"name":{},"element":"{element}","capacity":{capacity},"src":{},"dst":{},"link":"{link}","commit_gates":{}}}"#,
                string(name), string(src), string(dst), recant_syntax::laws::strings(&gates)
            )
        } else {
            format!("channel {name}: Stream<{element}, {capacity}> from {src} to {dst} via {link}  commit gates {gates:?}")
        });
    }
    if json {
        format!(
            "{{\"ok\":true,\"edition\":\"2028\",\"law\":\"L13\",\"regions\":[{}],\"channels\":[{}]}}\n",
            regions.join(","),
            channels.join(",")
        )
    } else {
        format!(
            "Edition 2028  L13 OK\n{}\n{}\n",
            regions.join("\n"),
            channels.join("\n")
        )
    }
}

pub(super) fn mir(
    net: &LoweredSpatialProgram,
    forward: &Execution,
    backward: Option<&Execution>,
    store: &[u32],
    json: bool,
) -> String {
    let topology = &net.program.topology;
    let mut islands = Vec::new();
    for (region, trace) in topology.regions.iter().zip(&net.program.regions) {
        let name = &region.name;
        let arch = region.arch.name();
        let ps = region.clock_period_ps;
        let ops = trace.ops.len();
        islands.push(if json {
            format!(
                r#"{{"name":{},"arch":"{arch}","clock_ps":{ps},"ops":{ops}}}"#,
                string(name)
            )
        } else {
            format!("island {name}  {arch}  {ps} ps  {ops} ops")
        });
    }
    let mut channels = Vec::new();
    for channel in &topology.channels {
        let name = &channel.name;
        let capacity = channel.capacity;
        let words = net.channel_layout[&channel.id].words;
        let link = channel.link.name();
        let bits = channel.word_bits;
        channels.push(if json {
            format!(r#"{{"name":{},"link":"{link}","word_bits":{bits},"capacity":{capacity},"words":{words}}}"#, string(name))
        } else {
            format!("channel {name}  {link}  {bits} bits  capacity {capacity}  {words} words")
        });
    }
    let schedules = SchedulePolicy::ALL.map(|p| format!("{p:?}"));
    let words = net.flat_words;
    let steps = forward.schedule.len();
    let inverse = backward.map_or(0, |run| run.schedule.len());
    let verified = backward.is_some();
    if json {
        let calls: Vec<_> = net.call_order.iter().map(|call| string(call)).collect();
        format!(
            concat!(
                "{{\"islands\":[{}],\"channels\":[{}],\"calls\":[{}],\"flat_words\":{},",
                "\"schedules\":{:?},\"forward_steps\":{},\"backward_steps\":{},",
                "\"roundtrip\":{},\"commit_horizon\":{},\"store\":{:?}}}\n"
            ),
            islands.join(","),
            channels.join(","),
            calls.join(","),
            words,
            schedules,
            steps,
            inverse,
            verified,
            !verified,
            store
        )
    } else {
        let status = if verified {
            "verified"
        } else {
            "blocked by commit horizon"
        };
        format!(
            "Spatial MIR  {words} store words\n{}\n{}\ncalls {}\nschedules {}\nforward {steps}  backward {inverse}  roundtrip {status}\nstore {store:?}\n",
            islands.join("\n"),
            channels.join("\n"),
            net.call_order.join(", "),
            schedules.join(", ")
        )
    }
}

fn telemetry(stats: &SpatialRunStats, json: bool) -> String {
    let cycles: Vec<_> = stats
        .islands
        .iter()
        .map(|i| {
            let t = i.ticks;
            t.active_ticks + t.send_stalls + t.recv_stalls
        })
        .collect();
    if json {
        format!(
            r#"{{"cycles":{cycles:?},"elapsed_ps":{},"compute_pj":{},"transport_pj":{},"conversion_pj":{},"energy_pj":{},"internal_burn":{}}}"#,
            stats.elapsed_ps,
            stats.compute_pj,
            stats.transport_pj,
            stats.conversion_pj,
            stats.total_pj,
            stats.internal_burn
        )
    } else {
        format!(
            "cycles {cycles:?}  elapsed {} ps  energy {} pJ  internal burn {}",
            stats.elapsed_ps, stats.total_pj, stats.internal_burn
        )
    }
}

pub(super) fn run(
    net: &LoweredSpatialProgram,
    args: &Args,
    timed: &BridgeRunReport,
    store: &[u32],
    output: &[u32],
    restored: Option<&[u32]>,
) -> String {
    let direction = match args.direction {
        Direction::Forward => "forward",
        Direction::Reverse => "reverse",
        Direction::Roundtrip => "roundtrip",
    };
    let mut channels = Vec::new();
    for (channel, stats) in net
        .program
        .topology
        .channels
        .iter()
        .zip(&timed.forward.links)
    {
        let name = &channel.name;
        let link = channel.link.name();
        let transfers = timed
            .transfers
            .get(&channel.id)
            .map_or(&[][..], Vec::as_slice);
        let resident = &timed.state.channels[&channel.id];
        let peak = stats.traffic.max_occupancy;
        channels.push(if args.json {
            format!(
                r#"{{"name":{},"link":"{link}","transfers":{transfers:?},"resident":{resident:?},"peak":{peak}}}"#,
                string(name)
            )
        } else {
            format!("channel {name}  {link}  transfers {transfers:?}  resident {resident:?}  peak {peak}")
        });
    }
    let measurements = telemetry(&timed.forward, args.json);
    if args.json {
        let inverse = restored.map_or(String::new(), |start| {
            format!(
                r#","restored":{start:?},"backward":{}"#,
                telemetry(&timed.backward, true)
            )
        });
        format!(
            "{{\"direction\":\"{direction}\",\"provenance\":\"[I] UNCALIBRATED\",\"store\":{store:?},\"output\":{output:?},\"channels\":[{}],\"timing\":{measurements}{inverse}}}\n",
            channels.join(",")
        )
    } else {
        let inverse = restored.map_or(String::new(), |start| {
            format!(
                "restored {start:?}\nbackward {}\n",
                telemetry(&timed.backward, false)
            )
        });
        format!(
            "GALS {direction}  [I] UNCALIBRATED\nstore {store:?}\noutput {output:?}\n{}\n{measurements}\n{inverse}",
            channels.join("\n")
        )
    }
}
