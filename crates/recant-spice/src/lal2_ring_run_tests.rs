use super::*;

#[test]
fn numbers_round_trip_and_rule() {
    let o = RingOutcome {
        cycles: 100,
        clocks: Flow {
            delivered: 5e-15,
            returned: 4e-15,
        },
        clamps: Flow {
            delivered: 2e-16,
            returned: 1e-16,
        },
        supply: Flow::default(),
        write: Flow {
            delivered: 1e-20,
            returned: 0.0,
        },
        swing: [0.01, 0.001],
        track: [0.02, 0.11],
        rule: [0.001, 0.0],
        start: 0.001,
        points: 1234,
    };
    assert_eq!(RingOutcome::from_numbers(&o.to_numbers()), Some(o));
    assert!(RingOutcome::from_numbers(&[1.0]).is_none());
    let e = (1e-15 + 1e-16 + 1e-20) / 200.0;
    assert!((o.per_bit_cycle() - e).abs() < 1e-30);
    assert!((o.used(0) - 1.0 / 3.0).abs() < 1e-12 && o.used(1) > 1.0 && !o.holds());
    let t = Timing::new(0.55, 1e-7);
    assert_eq!(
        key(Flavor::Sram, Cond::TYPICAL, &t, 8, 100, false),
        "ring SRAM TT 25 0.55 1e-7 8 100"
    );
    let j = jobs(0.55, 1e-7, 6);
    assert_eq!(j.len(), Cond::all().len() + 2 * SETTLE_CONDS.len());
    assert!(j.iter().all(|x| x.2 == ring::STAGES));
}

#[test]
fn checks_catch_a_lost_bit_at_cycle_1_stage_5() {
    let t = Timing::new(0.55, 1e-7);
    let cycles = 3;
    let end = cycles as f64 * t.cycle();
    let n = cycles * TICKS * 40;
    let time: Vec<f64> = (0..=n).map(|k| k as f64 * end / n as f64).collect();
    let mut tab = Table::new();
    for (k, j, l, node) in ring::signal_wires(ring::STAGES) {
        let v: Vec<f64> = time
            .iter()
            .map(|&x| {
                let lost = k == 0 && j == 5 && (l == 1) == VALUES[0];
                let in_cycle_1 = (t.cycle()..2.0 * t.cycle()).contains(&x);
                if lost && in_cycle_1 {
                    0.0
                } else {
                    ring::expected(&t, j, VALUES[k], l, cycles, x)
                }
            })
            .collect();
        tab.insert(format!("v({node})"), v);
    }
    tab.insert("time".into(), time);
    let (swing, track, start) = checks(&tab, &t, ring::STAGES, cycles).unwrap();
    assert!(swing[0] > 0.9 && track[0] > 0.9, "{swing:?} {track:?}");
    assert!(swing[1] < 1e-9 && track[1] < 1e-9 && start < 1e-9);
    let o = RingOutcome {
        cycles: 2,
        clocks: Flow::default(),
        clamps: Flow::default(),
        supply: Flow::default(),
        write: Flow::default(),
        swing: [0.0; 2],
        track: [0.0; 2],
        rule: [0.0; 2],
        start: 0.5,
        points: 1,
    };
    assert!(!o.holds() && RingOutcome { start: 0.0, ..o }.holds());
    let late = RingOutcome {
        start: 0.0,
        rule: [0.0, 0.5],
        ..o
    };
    assert!(!late.holds() && late.used(1) > 1.0);
}
