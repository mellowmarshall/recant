use super::*;
use crate::energy::Flow;

fn dev(model: &str) -> crate::devices::Device {
    crate::devices::Device {
        model: model.into(),
        l: 2.1e-8,
        nfin: 1,
    }
}

#[test]
fn a_mixed_deck_takes_the_rails_from_one_wave_and_the_gates_from_the_other() {
    use crate::clocks::Shape;
    use crate::harmonic::Bank;
    let s = crate::s2lal_bench::Setup {
        pair: crate::devices::Pair {
            nmos: dev("nmos_sram"),
            pmos: dev("pmos_sram"),
        },
        temp: 25.0,
        gate_cap: 1e-16,
        fanout: Fanout::Buffer,
        family: crate::lal2::Family::Lal2,
    };
    let h = Timing::new(0.7, 1e-8).with_shape(Shape::Harmonic(Bank::ideal(9)));
    let tr = Timing::new(0.7, 1e-8);
    let mixed = mixed_deck(&s, &tr, &h);
    let plain = sb::deck_with(&s, CELL, &h, true, false, &h.knots(4), &|i, x| {
        h.hat_at(i, x)
    });
    let clocks = |t: &str| t.lines().filter(|l| is_clock_line(l)).count();
    assert_eq!((clocks(&mixed.text), clocks(&plain.text)), (TICKS, TICKS));
    let gates = |t: &str| {
        t.lines()
            .filter(|l| l.starts_with("Va") || l.starts_with("Vcl"))
            .map(String::from)
            .collect::<Vec<_>>()
    };
    assert_eq!(gates(&mixed.text), gates(&plain.text));
    assert!(!gates(&mixed.text).is_empty());
    let rail = |t: &str| {
        t.lines()
            .find(|l| l.starts_with("Vph1 "))
            .unwrap()
            .to_string()
    };
    assert_ne!(rail(&mixed.text), rail(&plain.text));
    assert!(is_clock_line("Vph3 ph3 0 PWL(0 0)") && !is_clock_line("Vcl3 cl3 0 PWL(0 0)"));
}

fn nodes(d: &str, g: &str, s: &str, b: &str) -> [String; 4] {
    [d, g, s, b].map(String::from)
}

#[test]
fn a_mixed_run_takes_the_finer_step_of_its_two_waves() {
    use crate::clocks::Shape;
    use crate::harmonic::Bank;
    let h = Timing::new(0.7, 1e-8).with_shape(Shape::Harmonic(Bank::ideal(9)));
    let tr = Timing::new(0.7, 1e-8);
    assert!(sb::tmax(&h) < sb::tmax(&tr));
    assert_eq!(step_timing(&tr, &h), &h);
    assert_eq!(step_timing(&h, &tr), &h);
    assert_eq!(step_timing(&h, &h), &h);
}

#[test]
fn a_device_role_is_its_gate_then_its_bulk() {
    assert_eq!(role(&nodes("q0h", "a0h", "p1", "0")), 0);
    assert_eq!(role(&nodes("q0h", "a1h", "p1", "vdd")), 1);
    assert_eq!(role(&nodes("q0h", "cl0", "0", "0")), 2);
}

#[test]
fn a_split_round_trips_and_sums_by_kind() {
    let s = Split {
        ticks: [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0],
        roles: [10.0, 20.0, 6.0],
        sources: [30.0, 4.0, 1.5, 1.0],
        delivered: 99.0,
        loads: 0.5,
    };
    assert_eq!(Split::from_slice(&s.to_vec()).unwrap(), s);
    assert!(Split::from_slice(&[0.0; 16]).is_err());
    assert_eq!(s.kinds(), [8.0, 8.0, 20.0]);
    assert_eq!(s.devices(), 36.0);
    assert_eq!(s.net(), 36.5);
    assert!(s.conserved(0.0));
    assert!(!Split { loads: 0.0, ..s }.conserved(0.01));
    let off = Split {
        sources: [30.0, 4.0, 1.5, 1.4],
        ..s
    };
    assert!(off.conserved(0.011) && !off.conserved(0.01));
}

#[test]
fn the_split_integrates_each_tick_of_each_cycle_per_op() {
    let t = Timing::new(0.7, 1.0);
    let n = 400;
    let tstop = 4.0 * t.cycle();
    let time: Vec<f64> = (0..=n).map(|k| tstop * k as f64 / n as f64).collect();
    let mut tab = Table::new();
    tab.insert("time".into(), time.clone());
    tab.insert("v(x)".into(), vec![1.0; n + 1]);
    tab.insert("i(vm0d)".into(), vec![1.0; n + 1]);
    tab.insert("v(cl1)".into(), vec![0.0; n + 1]);
    tab.insert("i(vm0g)".into(), vec![0.0; n + 1]);
    let o = Outcome {
        ops: 2,
        phases: vec![Flow::default(); TICKS],
        data: Flow::default(),
        supply: Flow::default(),
        clamps: Flow::default(),
        swing_error: 0.0,
        worst: String::new(),
        track: None,
        devices: None,
        loads: 0.0,
        transistors: 1,
        points: n + 1,
    };
    assert_eq!(
        split_of(
            &tab,
            &[],
            &t,
            (2.0 * t.cycle(), 2),
            &Outcome {
                loads: 3.0,
                ..o.clone()
            }
        )
        .unwrap()
        .loads,
        1.5
    );
    let devs = [nodes("x", "cl1", "0", "0")];
    let s = split_of(&tab, &devs, &t, (2.0 * t.cycle(), 2), &o).unwrap();
    for e in s.ticks {
        assert!((e - t.tick()).abs() < 1e-9, "{e}");
    }
    assert!((s.roles[2] - t.cycle()).abs() < 1e-9 && s.roles[0] == 0.0);
    let tick1 = |x: f64| {
        let u = x.rem_euclid(t.cycle()) / t.tick();
        if (1.0..2.0).contains(&u) { 1.0 } else { 0.0 }
    };
    tab.insert("i(vm0d)".into(), time.iter().map(|&x| tick1(x)).collect());
    let s = split_of(&tab, &devs, &t, (2.0 * t.cycle(), 2), &o).unwrap();
    let step = tstop / n as f64;
    assert!((s.ticks[1] - t.tick()).abs() <= step, "{:?}", s.ticks);
    for (j, e) in s.ticks.iter().enumerate().filter(|x| x.0 != 1) {
        assert!(e.abs() <= step, "tick {j}: {e}");
    }
}
