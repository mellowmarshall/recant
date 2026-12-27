use super::*;
use crate::adiabatic_sim::DualRailVal;
use recant_mir::spatial::{ChannelOp::*, *};
use recant_mir::target::TargetArch;

const SRC: RegionId = RegionId(42);
const DST: RegionId = RegionId(7);
const CH: ChannelId = ChannelId(88);

fn burst(commit: bool) -> (SpatialProgram, SpatialState) {
    let regions = [DST, SRC]
        .map(|id| RegionSpec {
            id,
            name: format!("x{}|<β>\n\\\"\u{1}", id.0),
            arch: TargetArch::Adiabatic2Lal,
            clock_period_ps: 100,
            local_words: 3,
        })
        .to_vec();
    let channels = vec![ChannelSpec {
        id: CH,
        name: "link".into(),
        word_bits: 32,
        capacity: 2,
        src: SRC,
        dst: DST,
        link: LinkKind::HybridBond,
    }];
    let mut src = vec![
        AddImm {
            reg: 1,
            imm: 0xbac0_ffee,
        },
        SwapReg { a: 0, b: 1 },
        XorReg { dst: 2, src: 0 },
        RotlImm { reg: 1, bits: 7 },
    ];
    src.extend((0..3).map(|reg| Send { channel: CH, reg }));
    let mut dst = vec![RotlImm { reg: 0, bits: 0 }; 6];
    dst.extend((0..3).map(|reg| {
        if commit && reg == 1 {
            Commit { channel: CH }
        } else {
            Recv { channel: CH, reg }
        }
    }));
    let p = SpatialProgram {
        topology: SpatialTopology { regions, channels },
        regions: vec![
            RegionProgram {
                region: SRC,
                allows_horizon: false,
                ops: src,
            },
            RegionProgram {
                region: DST,
                allows_horizon: commit,
                ops: dst,
            },
        ],
    };
    let mut initial = SpatialState::zeroed(&p.topology).unwrap();
    initial
        .registers
        .insert(SRC, vec![0x8123_4567, 0xffff_ffff, 0x11ff_4433]);
    (p, initial)
}

#[test]
fn stage_boundaries_credit_stalls_and_inverse_prefixes() {
    let (p, initial) = burst(false);
    let cluster = compile("burst", &p).unwrap();
    let oracle = exec_forward(&p, &initial, SchedulePolicy::RoundRobin).unwrap();
    let mut sim = ClusterSim::new(&cluster, &initial).unwrap();
    assert_eq!(sim.run(false).unwrap(), oracle);
    assert_eq!(sim.rings[&CH].head, 1);
    assert_eq!(sim.rings[&CH].tail, 1);
    let mut peak = 0;
    for prefix in 1..=cluster.forward_cycles() {
        let mut sim = ClusterSim::new(&cluster, &initial).unwrap();
        for _ in 0..prefix {
            assert!(sim.tick(false).unwrap());
            peak = peak.max(sim.rings[&CH].count);
        }
        let before = sim.pc;
        let busy = sim.stage != 0;
        if busy {
            while sim.stage != 0 {
                assert!(sim.tick(true).unwrap());
            }
            assert_eq!(sim.pc, before + 1);
        }
        sim.run(true).unwrap();
        assert!(sim.restored(&initial).unwrap());
    }
    assert_eq!(peak, 2);
}

#[test]
fn ring_violations_are_visible_even_on_idle_edges() {
    let (p, initial) = burst(false);
    let cluster = compile("burst", &p).unwrap();
    let mut sim = ClusterSim::new(&cluster, &initial).unwrap();
    sim.rings.get_mut(&CH).unwrap().slots[0][5] = DualRailVal::from_bool(false);
    assert_eq!(
        sim.tick(true),
        Err(Error::Rail(FaultSite::Bridge(CH, 0, 5), false, true))
    );
    let mut sim = ClusterSim::new(&cluster, &initial).unwrap();
    while sim.rings[&CH].count < 2 {
        assert!(sim.tick(false).unwrap());
    }
    let ring = &sim.rings[&CH];
    assert_eq!((ring.head, ring.tail), (0, 0));
    for (slot, word) in [0xbac0_ffed_u32, 0x8123_4567_u32.rotate_left(7)]
        .into_iter()
        .enumerate()
    {
        for (bit, pair) in ring.slots[slot].iter().enumerate() {
            assert_eq!(*pair, DualRailVal::from_bool(word >> bit & 1 != 0));
        }
    }
    let site = FaultSite::Bridge(CH, 1, 31);
    sim.inject(site, false, false).unwrap();
    assert_eq!(sim.tick(false), Err(Error::Rail(site, false, false)));
}

#[test]
fn horizon_locks_on_delivery_and_keeps_running_forward() {
    let (p, initial) = burst(true);
    let cluster = compile("delivery", &p).unwrap();
    let mut sim = ClusterSim::new(&cluster, &initial).unwrap();
    while sim.locked().is_none() {
        assert!(sim.tick(false).unwrap());
    }
    assert_eq!(sim.locked(), Some(CH));
    assert!(sim.pc < cluster.steps.len());
    assert_eq!(sim.tick(true), Err(Error::Locked(CH)));
    let end = sim.run(false).unwrap();
    assert_eq!(
        end.state,
        verify_schedule_invariance(&p, &initial).unwrap().state
    );
    let v = cluster.verilog().unwrap();
    assert!(v.contains("locked <= rst ? 0 : locked || commit_now"));
    assert!(v.contains("back ? (!locked && pc != 0)"));
    assert!(v.contains(".commit_en(c88_commit)"));
    assert!(v.contains(".d_c(c88_d_f)"));
    assert!(v.contains(".q_c(c88_q_f)"));
    let sp = cluster.spice().unwrap();
    assert!(sp.contains("V=(V(locked,vss)>0.5) ? 0 : V(req_b0,vss)"));
    assert!(sp.contains("R_hybrid_bond_0_t"));
    assert!(sp.contains("c88_d_0_t c88_d_0_f c88_rc_0_t c88_rc_0_f"));
    cluster.lint_verilog(&v).unwrap();
    cluster.lint_spice(&sp).unwrap();
}

#[test]
fn cost_for_a_single_move_matches_the_cell_library_and_rc_path() {
    let (mut p, _) = burst(false);
    for region in &mut p.topology.regions {
        region.local_words = 1;
    }
    p.regions[0].ops = vec![Send {
        channel: CH,
        reg: 0,
    }];
    p.regions[1].ops = vec![Recv {
        channel: CH,
        reg: 0,
    }];
    p.topology.channels[0].word_bits = 8;
    let cluster = compile("counts", &p).unwrap();
    let report = cluster.report().unwrap();
    let r = report.total();
    let stored = 64 + 16;
    let muxes = 4 * 32 + 2 * 8 + 16;
    assert_eq!(r.latches, stored);
    assert_eq!(r.gates, stored + muxes);
    assert_eq!(r.wires, 2 * (stored + muxes));
    assert_eq!(r.phases, [stored + muxes - 16, 8, 0, 8]);
    assert_eq!(r.transistors, stored * 8 + muxes * 44);
    assert!((r.switching_j - 0.5 * r.transistors as f64 * 1e-15).abs() < 1e-25);
    assert!((r.link_j - 8.0 * (2e-15 + 2.0 * 2e-15)).abs() < 1e-26);
    let json = report.json();
    assert!(json.contains(r#"x42|<β>\n\\\"\u0001"#));
    assert!(json.contains("[I] UNCALIBRATED"));
    assert!(
        report
            .markdown()
            .contains("x42&#124;&#60;β&#62;&#10;&#92;&#34;&#1;")
    );
    assert_eq!(cluster.report().unwrap().json(), json);
}

#[test]
fn structural_errors_are_localized_before_connectivity_comparison() {
    let (p, _) = burst(false);
    let cluster = compile("corrupt", &p).unwrap();
    let rtl = cluster.verilog().unwrap();
    let narrow = rtl.replacen("wire [31:0] c88_d_t;", "wire [30:0] c88_d_t;", 1);
    assert_eq!(
        cluster.lint_verilog(&narrow),
        Err(Error::Structure(".d_t(c88_d_t)".into()))
    );
    let short = rtl.replacen(".q_c(c88_q_f)", ".q_c(c88_q_t)", 1);
    assert_eq!(
        cluster.lint_verilog(&short),
        Err(Error::Structure(
            "unknown or multiply driven c88_q_t".into()
        ))
    );
    for value in ["0", "-2", "NaN", "inf"] {
        let deck = format!(".subckt load a vss\nC_a a vss {value}\n.ends load\n");
        assert!(spice_lint::check(&deck).is_err());
    }
    assert!(spice_lint::check(".subckt load a vss\nC_a a vss 1e-15\n.ends load\n").is_ok());
}
