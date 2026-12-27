use super::model::{ClockArch, IslandNode, LinkKind, SpatialLinkChannel, SpatialSimTopology};

fn island(id: u32, arch: ClockArch, tier: u8, x_um: f64) -> IslandNode {
    IslandNode {
        id,
        name: format!("{}-{id}", arch.key()),
        tier,
        x_um,
        y_um: 0.0,
        area_mm2: 1.0,
        arch,
        frequency_hz: 1e9,
        capacitance_f: 1e-9,
        activity: 0.25,
        fixed_w: 0.0,
        leak_ref_w: 0.02,
        t_max_c: Some(105.0),
    }
}

fn link(id: u32, src: u32, dst: u32, kind: LinkKind, length_um: f64) -> SpatialLinkChannel {
    let bond = kind == LinkKind::HybridBond;
    let optical = kind == LinkKind::OpticalWdm;
    SpatialLinkChannel {
        id,
        name: format!("{}-{id}", kind.key()),
        src,
        dst,
        kind,
        length_um,
        lanes: if optical || kind == LinkKind::SerDes {
            4
        } else {
            32
        },
        word_bits: 32,
        words_per_sec: 1e9,
        bends: if optical { 6 } else { 0 },
        crossings: if optical { 4 } else { 0 },
        tsvs: if bond { 32 } else { 0 },
        cu_bumps: if bond { 64 } else { 0 },
    }
}

/// Two bottom-tier 2LAL islands on a synchronous bus.
pub fn planar_2lal_pair() -> SpatialSimTopology {
    SpatialSimTopology {
        islands: vec![
            island(10, ClockArch::TwoLal, 0, 0.0),
            island(20, ClockArch::TwoLal, 0, 1200.0),
        ],
        links: vec![link(1, 10, 20, LinkKind::SyncWire, 1200.0)],
        ..Default::default()
    }
}

/// Two adjacent stacks. Optical endpoints use both a native spine and a
/// vertical electrical bus. SerDes carries the return traffic at the base.
pub fn stacked_3d_hybrid_4island() -> SpatialSimTopology {
    use ClockArch::*;
    use LinkKind::*;
    SpatialSimTopology {
        islands: vec![
            island(10, S2Lal, 0, 0.0),
            island(20, OpticalMzi, 0, 1200.0),
            island(30, Rtwo, 1, 0.0),
            island(40, OpticalMzi, 1, 1200.0),
        ],
        links: vec![
            link(1, 10, 30, HybridBond, 50.0),
            link(2, 20, 40, HybridBond, 50.0),
            link(3, 30, 40, SyncWire, 1200.0),
            link(4, 40, 20, OpticalWdm, 2500.0),
            link(5, 20, 10, SerDes, 5000.0),
        ],
        ..Default::default()
    }
}

/// Native optical transport followed by a mixed-domain WDM hop.
pub fn photonic_wdm_spine() -> SpatialSimTopology {
    use ClockArch::*;
    SpatialSimTopology {
        islands: vec![
            island(10, OpticalMzi, 0, 0.0),
            island(20, OpticalMzi, 0, 5000.0),
            island(30, TwoLal, 0, 10000.0),
        ],
        links: vec![
            link(1, 10, 20, LinkKind::OpticalWdm, 6000.0),
            link(2, 20, 30, LinkKind::OpticalWdm, 8000.0),
        ],
        ..Default::default()
    }
}

/// Leakage feedback eliminates the equilibrium even below the cutoff.
pub fn high_power_runaway_probe() -> SpatialSimTopology {
    let mut probe = planar_2lal_pair();
    for node in &mut probe.islands {
        node.leak_ref_w = 1.2;
        node.t_max_c = None;
    }
    probe
}

/// Stable iteration order for the [I] UNCALIBRATED report.
pub fn canonical() -> [(&'static str, SpatialSimTopology); 4] {
    [
        ("planar_2lal_pair", planar_2lal_pair()),
        ("stacked_3d_hybrid_4island", stacked_3d_hybrid_4island()),
        ("photonic_wdm_spine", photonic_wdm_spine()),
        ("high_power_runaway_probe", high_power_runaway_probe()),
    ]
}
