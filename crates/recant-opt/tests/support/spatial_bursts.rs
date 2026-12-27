use recant_mir::spatial::{ChannelId, ChannelOp::*, ChannelSpec, SpatialProgram, SpatialState};
use recant_opt::spatial_mir_opt::suite;

pub fn simultaneous_bursts() -> (SpatialProgram, SpatialState) {
    let [linear, ..] = suite::cases().unwrap();
    let mut p = linear.program;
    let link = p.topology.channels.pop().unwrap();
    for region in &mut p.regions {
        region.ops.clear();
    }
    for round in 0..16 {
        let pair = [ChannelId(2 * round), ChannelId(2 * round + 1)];
        for i in 0..2 {
            let channel = pair[i];
            p.topology.channels.push(ChannelSpec {
                id: channel,
                name: format!("burst_{}", channel.0),
                src: p.regions[i].region,
                dst: p.regions[1 - i].region,
                capacity: 2,
                ..link.clone()
            });
            let ops = &mut p.regions[i].ops;
            ops.extend((0..2).map(|reg| Send { channel, reg }));
            let channel = pair[1 - i];
            ops.extend((0..2).map(|reg| Recv { channel, reg }));
        }
    }
    let mut initial = SpatialState::zeroed(&p.topology).unwrap();
    initial.registers = linear.initial.registers;
    (p, initial)
}
