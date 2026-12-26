//! Check committed launches independently of the static optimizer.

use recant_engine::config::{Config, Segment, Topology};
use recant_engine::gals_exec::{Dir::*, GalsError, IslandClock};
use recant_engine::hetero_bridge::{
    Bridge,
    BridgeKind::*,
    IslandSpec,
    IslandTech::{self, *},
    Transceiver,
};
use recant_engine::hetero_exec::HeteroExecutor;
use recant_engine::kernels::Plan;
use recant_engine::op::{Dir::N, Op, Reg};

const WORDS: [u32; 4] = [0, u32::MAX, 0x8080_0001, 17];
const LINK: Bridge = Bridge {
    from: (0, 0),
    to: (1, 0),
    depth: 2,
    wavelength_lanes: 1,
    flight_ps: 30,
    pj_per_word: 0.125,
};

fn pair(from: IslandTech, to: IslandTech) -> Vec<(IslandSpec, Plan)> {
    let side = |tx: bool, mut spec: IslandSpec| {
        let mut config = Config::new(Topology { rows: 1, cols: 1 });
        spec.clock = IslandClock {
            period_ps: if tx { 10 } else { 17 },
            phase_ps: if tx { 0 } else { 5 },
        };
        let mut slots = vec![vec![Op::Nop]];
        for (r, word) in (1..=4).map(Reg::r).zip(WORDS) {
            let op = if tx {
                config.live.push((0, r, word));
                Op::Send { dir: N, s: r }
            } else {
                Op::Recv { dir: N, d: r }
            };
            slots.push(vec![op]);
        }
        config.segments.push(Segment { repeat: 1, slots });
        (
            spec,
            Plan {
                config,
                inputs: vec![],
            },
        )
    };
    vec![
        side(true, from.island("writer")),
        side(false, to.island("reader")),
    ]
}

#[test]
fn endpoints_and_direction_price_exactly_one_conversion() {
    for (a, b, forward, backward) in [
        (Adiabatic2Lal, AdiabaticS2Lal, Electrical, Electrical),
        (AdiabaticS2Lal, Adiabatic2Lal, Electrical, Electrical),
        (PhotonicMzi, PhotonicMzi, DirectOptical, DirectOptical),
        (Adiabatic2Lal, PhotonicMzi, ElectroOptical, OptoElectrical),
        (PhotonicMzi, AdiabaticS2Lal, OptoElectrical, ElectroOptical),
    ] {
        let specs = pair(a, b);
        let compute = 4.0 * (specs[0].0.pj_per_op + specs[1].0.pj_per_op);
        let mut m = HeteroExecutor::new(specs, &[LINK], Transceiver::default()).unwrap();
        let start = m.state();
        for (dir, kind) in [(Forward, forward), (Backward, backward)] {
            m.run(dir, 500).unwrap();
            let run = m.stats();
            let link = &run.bridges[0];
            assert_eq!(link.kind, kind);
            assert_eq!(link.bridge.from.0, usize::from(dir == Backward));
            assert_eq!(link.traffic.words, 4);
            assert_eq!(
                link.traffic.peak_busy_lanes,
                usize::from(kind != Electrical)
            );
            let (eo, oe, ps, pj) = match kind {
                Electrical | DirectOptical => (0, 0, 30, 0.0),
                ElectroOptical => (4, 0, 130, 1.0),
                OptoElectrical => (0, 4, 180, 3.0),
            };
            assert_eq!((link.eo_events, link.oe_events), (eo, oe));
            assert_eq!(run.eo_events, u128::from(eo));
            assert_eq!(run.oe_events, u128::from(oe));
            assert_eq!(link.traffic.flight_ps, 4 * ps);
            assert_eq!(link.transport_pj, 0.5);
            assert_eq!(link.conversion_pj, pj);
            assert_eq!(link.traffic.energy_pj, 0.5 + pj);
            assert_eq!(run.total_pj, compute + 0.5 + pj);
            assert_eq!(
                run.elapsed_ps,
                run.islands.iter().map(|i| i.elapsed_ps).max().unwrap()
            );
            for i in &run.islands {
                assert_eq!(i.issued_ops, 4);
                assert_eq!(i.ticks.active_ticks, 5);
                assert_eq!(i.compute_pj, 4.0 * i.spec.pj_per_op);
                let t = i.ticks;
                assert_eq!(
                    i.elapsed_ps,
                    u128::from(i.spec.clock.phase_ps)
                        + u128::from(5 + t.send_stalls + t.recv_stalls)
                            * u128::from(i.spec.clock.period_ps)
                );
            }
            if dir == Forward {
                assert_eq!(&m.state().islands[1].regs[0][1..5], &WORDS);
                assert!(m.state().channels[0].is_empty());
                assert!(run.islands[1].ticks.recv_stalls > 0);
                if kind != Electrical {
                    assert!(run.islands[0].ticks.send_stalls > 0);
                }
            } else {
                assert_eq!(m.state(), start);
            }
        }
    }
}

#[test]
fn partially_delivered_traffic_is_invertible_and_metered() {
    for prefix in 0..=100 {
        let mut m = HeteroExecutor::new(
            pair(Adiabatic2Lal, PhotonicMzi),
            &[LINK],
            Transceiver::default(),
        )
        .unwrap();
        let start = m.state();
        let (result, work) = recant_meter::measure(|| m.advance(Forward, prefix));
        let done = result.unwrap();
        if !done {
            assert_eq!(work.get(recant_meter::Unit::Core), prefix);
        }
        let paused = m.state();
        let received = paused.islands[1].cycle.saturating_sub(1);
        let sent = paused.islands[0].cycle.saturating_sub(1);
        assert_eq!(sent - received, paused.channels[0].len() as u64);
        assert_eq!(m.stats().eo_events, u128::from(sent));
        if prefix == 3 {
            assert_eq!(paused.channels[0][0].word, 0);
            assert_eq!(paused.channels[0][0].remaining_ps, 130);
        }
        m.run(Backward, 500).unwrap();
        assert_eq!(m.stats().oe_events, u128::from(received));
        assert_eq!(m.stats().eo_events, 0);
        assert_eq!(m.state(), start);
    }
}

#[test]
fn invalid_topology_is_rejected_before_the_first_tick() {
    let plans = || pair(Adiabatic2Lal, PhotonicMzi);
    let tx = Transceiver::default();
    let reject = |p, links: &[Bridge], t| {
        assert!(matches!(
            HeteroExecutor::new(p, links, t),
            Err(GalsError::Invalid(_))
        ));
    };
    for link in [
        Bridge { depth: 0, ..LINK },
        Bridge {
            wavelength_lanes: 0,
            ..LINK
        },
        Bridge {
            flight_ps: 0,
            ..LINK
        },
        Bridge {
            flight_ps: u64::MAX - 100,
            ..LINK
        },
        Bridge { to: (3, 0), ..LINK },
        Bridge {
            from: (7, 0),
            ..LINK
        },
        Bridge {
            from: (0, 4),
            ..LINK
        },
        Bridge { to: (1, 2), ..LINK },
        Bridge {
            to: LINK.from,
            from: LINK.to,
            ..LINK
        },
        Bridge {
            to: LINK.from,
            ..LINK
        },
    ] {
        reject(plans(), &[link], tx);
    }
    reject(plans(), &[LINK, LINK], tx);
    for x in [
        0.0,
        -1.0,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::MAX,
    ] {
        let mut p = plans();
        p[0].0.pj_per_op = x;
        reject(p, &[LINK], tx);
        reject(
            plans(),
            &[Bridge {
                pj_per_word: x,
                ..LINK
            }],
            tx,
        );
        for eo in [true, false] {
            let mut bad = tx;
            let c = if eo { &mut bad.eo } else { &mut bad.oe };
            c.pj_per_word = x;
            reject(plans(), &[LINK], bad);
        }
    }
    let mut bad = tx;
    bad.oe.latency_ps = 0;
    reject(plans(), &[LINK], bad);
    for i in 0..8 {
        let mut p = plans();
        match i {
            0 => p[1].0.name = "writer".into(),
            1 => p[0].0.name.clear(),
            2 => p[0].0.clock.period_ps = 0,
            3 => p[0].0.clock.phase_ps = 10,
            4 => p[1].1.inputs.push((0, vec![42])),
            5 => p[0].1.config.segments[0].slots.push(vec![Op::Unsend {
                dir: N,
                s: Reg::r(1),
            }]),
            6 => p[1].1.config.segments[0].slots.push(vec![Op::Unrecv {
                dir: N,
                d: Reg::r(1),
            }]),
            _ => p[0].1.config.segments[0].slots.truncate(1),
        }
        reject(p, &[LINK], tx);
    }
}
