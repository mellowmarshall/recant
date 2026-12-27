#[path = "../spatial_cluster/networks.rs"]
mod networks;

use recant_emu::spatial_cluster::{ChannelId, IslandAction::*, SpatialClusterSpec};

pub fn burst() -> SpatialClusterSpec {
    let mut spec = networks::linear();
    let link = &mut spec.channels[0];
    link.capacity = 3;
    let channel = link.id;
    let source = &mut spec.islands[0];
    source.initial_regs[1..=4].copy_from_slice(&[11, 0, 13, 17]);
    source.actions = (1..=4).map(|reg| Send { channel, reg }).collect();
    let sink = &mut spec.islands[1];
    sink.actions = (1..=4).map(|reg| Recv { channel, reg }).collect();
    spec
}

pub fn horizon() -> SpatialClusterSpec {
    let mut spec = networks::linear();
    let sink = &mut spec.islands[1];
    sink.allows_horizon = true;
    sink.actions[0] = Commit {
        channel: ChannelId(1),
    };
    sink.initial_regs[1] = 12;
    spec
}

pub fn canonical() -> [(&'static str, SpatialClusterSpec); 5] {
    [
        ("linear", networks::linear()),
        ("diamond", networks::diamond()),
        ("heterogeneous", networks::pipeline()),
        ("multi-rate burst", burst()),
        ("commit horizon", horizon()),
    ]
}
