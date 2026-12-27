//! Gate, clock and interconnect checks against the independent L13 machine.

#[path = "../examples/spatial_cluster/networks.rs"]
mod networks;
#[path = "spatial_cluster/verilog.rs"]
mod verilog;

use recant_mir::spatial::{ChannelOp::*, *};
use recant_netlist::spatial_cluster::{SpatialClusterError as Error, *};

#[test]
fn all_edges_and_bus_widths_match_mir_and_restore_exactly() {
    for n in [1, 2, 4] {
        for (name, p, initial) in networks::cases(n) {
            let cluster = compile(name, &p).unwrap();
            let mut sim = ClusterSim::new(&cluster, &initial).unwrap();
            let result = sim.run(false).unwrap();
            assert_eq!(sim.cycles(), cluster.forward_cycles());
            assert_eq!(result, verify_schedule_invariance(&p, &initial).unwrap());
            assert!(result.state.channels.values().all(|q| q.is_empty()));
            if name == "commit" {
                assert_eq!(sim.locked(), Some(ChannelId(0)));
                assert_eq!(sim.run(true), Err(Error::Locked(ChannelId(0))));
                assert_eq!(sim.state().unwrap(), result.state);
            } else {
                let inverse = sim.run(true).unwrap();
                assert_eq!(inverse.state, initial);
                assert_eq!(
                    inverse.transfers,
                    exec_backward(&p, &result.state, SchedulePolicy::RoundRobin)
                        .unwrap()
                        .transfers
                );
                assert!(sim.restored(&initial).unwrap());
            }
        }
    }
}

#[test]
fn every_bit_short_and_spacer_stops_before_retirement() {
    let (name, p, initial) = networks::cases(4).remove(2);
    let cluster = compile(name, &p).unwrap();
    for bit in 0..32 {
        for v in [false, true] {
            for site in [
                FaultSite::Island(RegionId(0), 1, bit),
                FaultSite::Bridge(ChannelId(0), 0, bit),
            ] {
                let mut sim = ClusterSim::new(&cluster, &initial).unwrap();
                if matches!(site, FaultSite::Bridge(..)) {
                    assert_eq!(sim.inject(site, v, v), Err(Error::Inactive));
                    assert!(sim.tick(false).unwrap());
                }
                let cycles = sim.cycles();
                sim.inject(site, v, v).unwrap();
                assert_eq!(sim.tick(false), Err(Error::Rail(site, v, v)));
                assert_eq!(sim.cycles(), cycles);
            }
        }
    }
}

#[test]
fn rejects_bad_sources_and_state_without_truncation() {
    assert!(matches!(
        compile("empty", &SpatialProgram::default()),
        Err(Error::Empty)
    ));
    let (name, p, mut initial) = networks::cases(2).remove(4);
    assert!(matches!(compile("bad-port", &p), Err(Error::Name)));
    assert!(matches!(
        compile(name, &p.invert().unwrap()),
        Err(Error::ReverseOp)
    ));
    let mut bad = p.clone();
    bad.regions[0].ops[0] = XorReg { dst: 0, src: 0 };
    assert!(matches!(
        compile(name, &bad),
        Err(Error::Mir(SpatialError::AliasedXor(..)))
    ));
    for (width, n) in [(33, 1), (32, 17)] {
        let mut bad = p.clone();
        bad.topology.channels[0].word_bits = width;
        bad.topology.channels[0].capacity = n;
        assert!(matches!(compile(name, &bad), Err(Error::Bridge(_))));
    }
    let c = compile(name, &p).unwrap();
    initial.registers.get_mut(&RegionId(0)).unwrap()[0] = 256;
    let mut sim = ClusterSim::new(&c, &initial).unwrap();
    assert_eq!(
        sim.run(false),
        Err(Error::Mir(SpatialError::WordTooWide(ChannelId(0), 256)))
    );
    assert!(sim.restored(&initial).unwrap());
    initial.registers.get_mut(&RegionId(0)).unwrap()[0] = 255;
    initial.registers.get_mut(&RegionId(1)).unwrap()[2] = 1;
    let mut sim = ClusterSim::new(&c, &initial).unwrap();
    assert_eq!(
        sim.run(false),
        Err(Error::Mir(SpatialError::NonZeroTarget(RegionId(1), 2)))
    );
    initial.channels.clear();
    assert!(matches!(
        ClusterSim::new(&c, &initial),
        Err(Error::Mir(SpatialError::StateShape))
    ));
}

#[test]
fn structural_contracts_cover_every_module_and_subcircuit() {
    for n in [1, 2, 4] {
        for (name, p, _) in networks::cases(n) {
            let c = compile(name, &p).unwrap();
            let v = c.verilog().unwrap();
            let sp = c.spice().unwrap();
            assert_eq!(v, c.verilog().unwrap());
            assert_eq!(sp, c.spice().unwrap());
            c.lint_verilog(&v).unwrap();
            c.lint_spice(&sp).unwrap();
            for ch in &p.topology.channels {
                assert!(sp.contains(&format!("X_link_c{} vss", ch.id.0)));
                assert!(sp.contains(&format!("R_{}_0_t ", ch.link.name())));
                assert!(v.contains(&format!(
                    "recant_spsc_bridge_c{} fifo_c{}",
                    ch.id.0, ch.id.0
                )));
            }
        }
    }
}

#[test]
fn corrupt_connections_drivers_models_and_boundaries_fail_closed() {
    let (name, p, _) = networks::cases(2).remove(4);
    let c = compile(name, &p).unwrap();
    let v = c.verilog().unwrap();
    for (a, b) in [
        (".d_t(c0_d_t)", ".d_t(missing)"),
        ("wire [7:0] c0_d_t;", "wire [6:0] c0_d_t;"),
        (".q_c(c0_q_f)", ".q_c(c0_q_t)"),
        ("output [7:0] c0_send_t", "input [7:0] c0_send_t"),
        (
            "assign c0_d_t =",
            "assign c0_d_t = c0_q_t;\n  assign c0_d_t =",
        ),
        (".d_t(c0_d_t)", ".d_t(c0_d_f)"),
        (
            "assign can_send = count < 2;",
            "assign can_send = count > 2;",
        ),
        ("endmodule", ""),
    ] {
        let bad = v.replacen(a, b, 1);
        assert_ne!(v, bad, "{a}");
        assert!(c.lint_verilog(&bad).is_err(), "{a}");
    }
    let sp = c.spice().unwrap();
    for (a, b) in [
        ("X_link_c0 vss", "X_link_c0 absent"),
        ("c0_d_0_t c0_d_0_f c0_rc_0_t", "c0_d_0_t c0_d_0_f c0_d_0_t"),
        ("X_link_c0 vss", "X_link_c0"),
        (".ends cluster_hold", ""),
        ("2e-15", "0"),
        ("1e12", "-1"),
        ("2e-15", "NaN"),
        ("2e-15", "inf"),
        ("R_tx_0_t in_0_t", "R_tx_0_t missing_t"),
    ] {
        let bad = sp.replacen(a, b, 1);
        assert_ne!(sp, bad, "{a}");
        assert!(c.lint_spice(&bad).is_err(), "{a}");
    }
}

#[test]
fn cyclic_single_bit_links_and_idle_regions_compile_without_phantom_pins() {
    let (_, mut p, _) = networks::cases(1).remove(1);
    let a = RegionId(0);
    let b = RegionId(1);
    let x = ChannelId(0);
    let y = ChannelId(1);
    p.topology.channels.truncate(2);
    p.topology.channels[1].src = b;
    p.topology.channels[1].dst = a;
    for ch in &mut p.topology.channels {
        ch.word_bits = 1;
    }
    p.regions[0].ops = vec![Send { channel: x, reg: 1 }, Recv { channel: y, reg: 1 }];
    p.regions[1].ops = vec![Recv { channel: x, reg: 2 }, Send { channel: y, reg: 2 }];
    p.regions[2].ops.clear();
    p.topology.regions[2].local_words = 0;
    p.regions.reverse();
    let mut initial = SpatialState::zeroed(&p.topology).unwrap();
    initial.registers.get_mut(&a).unwrap()[1] = 1;
    let cluster = compile("cycle", &p).unwrap();
    let mut sim = ClusterSim::new(&cluster, &initial).unwrap();
    assert_eq!(
        sim.run(false).unwrap(),
        verify_schedule_invariance(&p, &initial).unwrap()
    );
    sim.run(true).unwrap();
    assert!(sim.restored(&initial).unwrap());
    cluster.lint_verilog(&cluster.verilog().unwrap()).unwrap();
    cluster.lint_spice(&cluster.spice().unwrap()).unwrap();
    p.topology.regions[0].local_words = usize::MAX;
    assert!(matches!(compile("oversize", &p), Err(Error::Limit)));
}

#[test]
fn deterministic_vectors_cover_carry_wrap_and_nontrivial_inverses() {
    let (_, p, mut initial) = networks::cases(3).remove(0);
    let cluster = compile("vectors", &p).unwrap();
    let mut seed = 0xacdc_4141_u32;
    for _ in 0..64 {
        for reg in &mut initial.registers.get_mut(&RegionId(0)).unwrap()[..2] {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            *reg = seed;
        }
        let mut sim = ClusterSim::new(&cluster, &initial).unwrap();
        assert_eq!(
            sim.run(false).unwrap(),
            exec_forward(&p, &initial, SchedulePolicy::RoundRobin).unwrap()
        );
        sim.run(true).unwrap();
        assert!(sim.restored(&initial).unwrap());
    }
}
