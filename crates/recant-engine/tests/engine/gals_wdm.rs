use recant_engine::array::{Fault, FaultKind};
use recant_engine::config::{Config, Segment, Topology};
use recant_engine::gals_exec::{Connection, Dir::*, GalsError, GalsExecutor, IslandClock};
use recant_engine::gals_wdm::InterconnectSpec::{self, *};
use recant_engine::kernels::Plan;
use recant_engine::op::{Dir::N, Op, Reg};
use recant_meter::{Unit, measure};

const WORDS: [u32; 4] = [0xba5e, 0, u32::MAX, 13];

fn clock(period_ps: u64, phase_ps: u64) -> IslandClock {
    IslandClock {
        period_ps,
        phase_ps,
    }
}

fn serdes(depth: usize, flight: u64) -> InterconnectSpec {
    RtwoGalsSerDes {
        fifo_depth_words: depth,
        flight_time_ps: flight,
        serdes_pj_per_bit: 0.125,
    }
}

fn optical(lanes: usize) -> InterconnectSpec {
    WdmMicrocombLink {
        wavelength_lanes: lanes,
        flight_time_ps: 30,
        laser_comb_pj_per_bit: 0.125,
        eoe_tx_rx_pj_per_bit: 0.375,
        fifo_depth_words: 4,
    }
}

fn link(from: usize, to: usize, spec: InterconnectSpec) -> Connection {
    Connection {
        from: (from, 0),
        to: (to, 0),
        spec,
    }
}

fn plan(ops: Vec<Op>) -> Plan {
    let mut config = Config::new(Topology { rows: 1, cols: 1 });
    config.segments.push(Segment {
        repeat: 1,
        slots: ops.into_iter().map(|op| vec![op]).collect(),
    });
    Plan {
        config,
        inputs: vec![],
    }
}

fn recv(d: u8) -> Op {
    Op::Recv {
        dir: N,
        d: Reg::r(d),
    }
}

fn send(s: u8) -> Op {
    Op::Send {
        dir: N,
        s: Reg::r(s),
    }
}

fn stream() -> Vec<(IslandClock, Plan)> {
    let mut source = plan((1..=4).map(send).collect());
    source.config.live = (1..=4).zip(WORDS).map(|(r, w)| (0, Reg::r(r), w)).collect();
    vec![
        (clock(10, 0), source),
        (clock(10, 0), plan((1..=4).map(recv).collect())),
    ]
}

fn pair(spec: InterconnectSpec) -> GalsExecutor {
    GalsExecutor::new(stream(), &[link(0, 1, spec)]).unwrap()
}

#[test]
fn full_fifo_blocks_without_overwrite() {
    let mut m = pair(serdes(1, 20));
    let start = m.state();
    assert!(!m.advance(Forward, 5).unwrap());
    let state = m.state();
    assert_eq!(state.islands[0].cycle, 1);
    assert_eq!(state.islands[1].cycle, 0);
    assert_eq!(state.channels[0].len(), 1);
    assert_eq!(state.channels[0][0].word, WORDS[0]);
    assert_eq!(m.stats().islands[0].send_stalls, 2);
    m.run(Forward, 100).unwrap();
    assert_eq!(m.stats().links[0].max_occupancy, 1);
    assert_eq!(m.stats().links[0].energy_pj, 16.0);
    assert_eq!(&m.state().islands[1].regs[0][1..5], &WORDS);
    m.run(Backward, 100).unwrap();
    assert_eq!(m.state(), start);
}

#[test]
fn flight_gate_includes_exact_arrival_edge() {
    let mut m = pair(serdes(4, 20));
    assert!(!m.advance(Forward, 4).unwrap());
    let paused = m.state();
    assert_eq!(paused.islands[1].cycle, 0);
    assert_eq!(paused.channels[0][0].remaining_ps, 10);
    assert_eq!(m.stats().islands[1].recv_stalls, 2);
    m.advance(Forward, 2).unwrap();
    assert_eq!(m.state().islands[1].regs[0][1], WORDS[0]);
    assert_eq!(m.state().islands[1].cycle, 1);
    m.run(Forward, 6).unwrap();
    assert_eq!(m.stats().elapsed_ps, 60);
    assert_eq!(m.stats().links[0].flight_cycles, 8);
    assert_eq!(m.stats().links[0].flight_ps, 80);
}

#[test]
fn reverse_pending_and_consumed_words_in_causal_order() {
    for prefix in 0..=12 {
        let mut m = pair(serdes(4, 20));
        let start = m.state();
        m.advance(Forward, prefix).unwrap();
        let consumed = m.state().islands[1].cycle;
        m.run(Backward, 100).unwrap();
        assert_eq!(m.stats().links[0].words, consumed);
        assert_eq!(m.state(), start, "prefix {prefix}");
    }
}

#[test]
fn optical_lanes_limit_flight_and_charge_both_converters() {
    for lanes in [1, 2, 8, 16, 32] {
        let mut m = pair(optical(lanes));
        m.run(Forward, 100).unwrap();
        let stats = m.stats();
        let l = &stats.links[0];
        assert_eq!(l.words, 4);
        assert_eq!(l.energy_pj, 4.0 * 32.0 * (0.125 + 0.375));
        assert_eq!(l.peak_busy_lanes, lanes.min(3));
        assert_eq!(l.peak_lane_utilization, lanes.min(3) as f64 / lanes as f64);
        assert_eq!(stats.islands[0].send_stalls > 0, lanes < 3);
        assert_eq!(&m.state().islands[1].regs[0][1..5], &WORDS);
    }
}

#[test]
fn deadlock_identifies_live_waiters_only() {
    let mut plans = stream();
    plans[0].1 = plan(vec![recv(1)]);
    plans.push((clock(3, 1), plan(vec![Op::Nop])));
    let links = [link(0, 1, optical(2)), link(1, 0, serdes(1, 20))];
    let mut m = GalsExecutor::new(plans, &links).unwrap();
    let initial = m.state();
    assert_eq!(
        m.run(Forward, 50),
        Err(GalsError::Deadlock {
            islands: vec![0, 1]
        })
    );
    m.run(Backward, 10).unwrap();
    assert_eq!(m.state(), initial);

    let mut plans = stream();
    plans[1].1 = plan(vec![Op::Nop]);
    let mut m = GalsExecutor::new(plans, &[link(0, 1, serdes(1, 40))]).unwrap();
    assert_eq!(m.run(Forward, 4), Err(GalsError::StepLimitExceeded));
    assert_eq!(
        m.run(Forward, 10),
        Err(GalsError::Deadlock { islands: vec![0] })
    );
    assert_eq!(m.state().channels[0][0].remaining_ps, 0);
}

#[test]
fn cap_charges_stalls_and_resumes_deterministically() {
    let mut m = pair(serdes(1, 30));
    let initial = m.state();
    assert_eq!(m.run(Forward, 0), Err(GalsError::StepLimitExceeded));
    assert_eq!(m.state(), initial);
    let (result, work) = measure(|| m.run(Forward, 7));
    assert_eq!(result, Err(GalsError::StepLimitExceeded));
    assert_eq!(work.get(Unit::Core), 7);
    m.run(Forward, 100).unwrap();
    let mut other = pair(serdes(1, 30));
    other.run(Forward, 100).unwrap();
    assert_eq!(m.stats(), other.stats());
    assert_eq!(m.state(), other.state());
    let (result, work) = measure(|| m.run(Backward, 5));
    assert_eq!(result, Err(GalsError::StepLimitExceeded));
    assert_eq!(work.get(Unit::Core), 5);
    m.run(Backward, 100).unwrap();
    assert_eq!(m.state(), initial);
}

#[test]
fn three_clocks_and_two_links_move_actual_words() {
    let mut plans = stream();
    plans[1].0 = clock(7, 5);
    plans.insert(1, (clock(13, 2), plan([recv(1), send(1)].repeat(4))));
    let links = [link(0, 1, optical(1)), link(1, 2, serdes(2, 50))];
    let mut m = GalsExecutor::new(plans, &links).unwrap();
    let start = m.state();
    m.run(Forward, 500).unwrap();
    assert_eq!(&m.state().islands[2].regs[0][1..5], &WORDS);
    assert_eq!(m.stats().islands[1].active_ticks, 8);
    assert!(m.stats().links.iter().all(|l| l.words == 4));
    m.run(Backward, 500).unwrap();
    assert_eq!(m.state(), start);
}

#[test]
fn array_fault_leaves_bound_port_and_token_unchanged() {
    let mut plans = stream();
    plans[1].1.config.live.push((0, Reg::r(1), 42));
    let mut m = GalsExecutor::new(plans, &[link(0, 1, serdes(1, 10))]).unwrap();
    let start = m.state();
    m.advance(Forward, 3).unwrap();
    let before = m.state();
    assert!(matches!(
        m.run(Forward, 10),
        Err(GalsError::Fault(Fault {
            kind: FaultKind::NotZero,
            ..
        }))
    ));
    assert_eq!(m.state(), before);
    m.run(Backward, 100).unwrap();
    assert_eq!(m.state(), start);
}

#[test]
fn rejects_invalid_clocks_specs_and_shared_endpoints() {
    for c in [clock(0, 0), clock(1, 1), clock(1, 2)] {
        let mut plans = stream();
        plans[1].0 = c;
        assert!(GalsExecutor::new(plans, &[]).is_err());
    }
    let a = clock(10, 0);
    assert!(SynchronousWire.validate(a, clock(10, 1)).is_err());
    assert!(SynchronousWire.validate(a, clock(5, 0)).is_err());
    for spec in [optical(0), serdes(0, 1), serdes(1, 0)] {
        assert!(spec.validate(a, a).is_err());
    }
    for value in [
        0.0,
        -0.1,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::MAX,
    ] {
        let bad = |laser, eoe| WdmMicrocombLink {
            wavelength_lanes: 8,
            flight_time_ps: 10,
            fifo_depth_words: 2,
            laser_comb_pj_per_bit: laser,
            eoe_tx_rx_pj_per_bit: eoe,
        };
        for spec in [
            bad(value, 1.0),
            bad(1.0, value),
            RtwoGalsSerDes {
                flight_time_ps: 10,
                fifo_depth_words: 2,
                serdes_pj_per_bit: value,
            },
        ] {
            assert!(spec.validate(a, a).is_err());
        }
    }
    let c = link(0, 1, optical(2));
    for extra in [
        Connection { to: (1, 1), ..c },
        Connection { from: (0, 1), ..c },
        link(0, 2, optical(2)),
        link(0, 0, optical(2)),
        Connection {
            to: (1, 4),
            from: (0, 1),
            ..c
        },
    ] {
        assert!(GalsExecutor::new(stream(), &[c, extra]).is_err());
    }
    let mut plans = stream();
    plans[1].1.inputs.push((0, vec![42]));
    assert!(GalsExecutor::new(plans, &[c]).is_err());
}

#[test]
fn both_ports_of_an_island_commit_together() {
    let mut sink = Config::new(Topology { rows: 1, cols: 2 });
    sink.segments.push(Segment {
        repeat: 1,
        slots: vec![vec![recv(1), recv(1)]],
    });
    let source = |word| {
        let mut p = plan(vec![send(1)]);
        p.config.live.push((0, Reg::r(1), word));
        (clock(5, 0), p)
    };
    let plans = vec![
        source(12),
        source(34),
        (
            clock(5, 0),
            Plan {
                config: sink,
                inputs: vec![],
            },
        ),
    ];
    let links = [
        link(0, 2, serdes(1, 5)),
        Connection {
            to: (2, 1),
            ..link(1, 2, serdes(1, 20))
        },
    ];
    let mut m = GalsExecutor::new(plans, &links).unwrap();
    let start = m.state();
    m.advance(Forward, 6).unwrap();
    let paused = m.state();
    assert_eq!(paused.islands[2], start.islands[2]);
    assert_eq!(paused.channels[0][0].remaining_ps, 0);
    assert_eq!(paused.channels[1][0].remaining_ps, 5);
    m.run(Forward, 1).unwrap();
    let end = m.state();
    assert_eq!(end.islands[2].regs[0][1], 12);
    assert_eq!(end.islands[2].regs[1][1], 34);
    assert!(end.channels.iter().all(Vec::is_empty));
    m.run(Backward, 100).unwrap();
    assert_eq!(m.state(), start);
}
