use super::{DutySchedule, TransientConfig};
use crate::spatial_cosim::benchmarks::{
    photonic_wdm_spine, planar_2lal_pair, stacked_3d_hybrid_4island,
};
use crate::spatial_cosim::{ClockArch, SpatialSimTopology};

/// Two 2LAL islands leave retention at 0.5 ms and stay active through 60 ms.
pub fn planar_2lal_step() -> (SpatialSimTopology, TransientConfig) {
    let topology = planar_2lal_pair();
    let mut cfg = TransientConfig::new(&topology, 1e-4, 600);
    let pulse = DutySchedule::StepPulse {
        start_s: 5e-4,
        end_s: 0.1,
        active_scale: 1.0,
        idle_scale: 0.0,
    };
    cfg.island_duty.fill(pulse);
    cfg.link_duty.fill(pulse);
    (topology, cfg)
}

/// Two stacks with an upper-tier inference workload and all four media.
/// Sample 20 periods, including 12 active endpoints per 32-step period.
pub fn stacked_3d_burst_ai() -> (SpatialSimTopology, TransientConfig) {
    let mut topology = stacked_3d_hybrid_4island();
    topology.islands[2].fixed_w = 1.25;
    topology.islands[3].fixed_w = 0.8;
    let mut cfg = TransientConfig::new(&topology, 2.5e-4, 640);
    let burst = DutySchedule::PeriodicBurst {
        period_s: 0.008,
        duty: 0.375,
        active_scale: 1.0,
        idle_scale: 0.035,
    };
    cfg.island_duty[2..].fill(burst);
    cfg.link_duty.fill(burst);
    (topology, cfg)
}

/// A WDM spine with an intermittent mixed-domain receiver and continuous trim.
pub fn photonic_wdm_burst() -> (SpatialSimTopology, TransientConfig) {
    let mut topology = photonic_wdm_spine();
    topology.islands[1].fixed_w = 1.0;
    let mut cfg = TransientConfig::new(&topology, 1e-4, 800);
    let burst = DutySchedule::PeriodicBurst {
        period_s: 0.004,
        duty: 0.25,
        active_scale: 1.5,
        idle_scale: 0.0,
    };
    cfg.island_duty.fill(burst);
    cfg.link_duty.fill(burst);
    (topology, cfg)
}

/// A leaky upper tier exceeds a 125 °C cutoff. Retain the hybrid bond
/// so the onset can be compared under different via densities.
pub fn supercritical_runaway_onset() -> (SpatialSimTopology, TransientConfig) {
    let mut topology = stacked_3d_hybrid_4island();
    topology.islands.retain(|a| a.id == 10 || a.id == 30);
    topology.links.truncate(1);
    topology.islands[1].arch = ClockArch::S2Lal;
    topology.islands[1].name = "leaky upper tier".into();
    topology.islands[1].leak_ref_w = 1.4;
    topology.config.t_runaway_c = 125.0;
    let cfg = TransientConfig::new(&topology, 2e-6, 12000);
    (topology, cfg)
}

/// Fixed order for the [I] UNCALIBRATED analytical reports.
pub fn canonical() -> [(&'static str, SpatialSimTopology, TransientConfig); 4] {
    [
        ("planar_2lal_step", planar_2lal_step()),
        ("stacked_3d_burst_ai", stacked_3d_burst_ai()),
        ("photonic_wdm_burst", photonic_wdm_burst()),
        ("supercritical_runaway_onset", supercritical_runaway_onset()),
    ]
    .map(|(name, (topology, cfg))| (name, topology, cfg))
}
