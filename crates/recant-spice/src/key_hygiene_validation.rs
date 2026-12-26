use super::*;
use crate::clocks::TICKS;
use crate::harmonic::{Even, MAX_HARMONIC};

#[test]
fn harmonic_jobs_reject_invalid_orders_and_nonfinite_coefficients() {
    let dir = ScratchDir::new("harmonics");
    let b = bench(dir.path(), F);
    let t = Timing::new(0.6, 1.0e-8);
    let bank = Bank::ideal(MAX_HARMONIC);
    let even = Even {
        amp: [0.01; 3],
        phase: [0.1; 3],
    };
    let shapes = |bank| {
        [
            Shape::Harmonic(bank),
            Shape::Even(bank, even),
            Shape::Evens(bank, [even; TICKS]),
        ]
    };
    let key = |shape| job(&b, t.with_shape(shape)).key();
    for valid in [Bank::ideal(1), Bank::lanczos(MAX_HARMONIC)] {
        for shape in shapes(valid) {
            key(shape).unwrap();
        }
    }
    for n in [0, 2, MAX_HARMONIC + 2] {
        for shape in shapes(Bank {
            n,
            ..bank.with_phase(1, 0.5)
        }) {
            assert!(key(shape).is_err());
        }
    }
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        for invalid in [
            bank.with_phase(3, value),
            bank.with_amplitude(MAX_HARMONIC, value),
        ] {
            for shape in shapes(invalid) {
                assert!(key(shape).is_err());
            }
        }
        let mut amp = even;
        amp.amp[2] = value;
        let mut phase = even;
        phase.phase[1] = value;
        for e in [amp, phase] {
            let mut rails = [even; TICKS];
            rails[TICKS - 1] = e;
            assert!(key(Shape::Even(bank, e)).is_err());
            assert!(key(Shape::Evens(bank, rails)).is_err());
        }
    }
    let store = dir.path().join("margin");
    for error in [Error::Phase(3, f64::NAN), Error::Amp(3, f64::INFINITY)] {
        assert!(bm::measure_on(&b, (F, t.vdd), &store, &[(t.ramp, Some(error))]).is_err());
        assert!(!store.exists());
    }
}

#[test]
fn bank_and_cell_keys_reject_invalid_temperature_and_gate_capacitance() {
    let dir = ScratchDir::new("setup");
    let mut b = bench(dir.path(), F);
    let t = Timing::new(0.6, 1.0e-8);
    let d = sb::deck(&b.setup, Cell::Buffer, &t, false, false);
    let check = |b: &Bench, valid| {
        let keys = bm::bench_keys_on(b, (F, t.vdd), &[(t.ramp, None)]);
        assert_eq!(keys.is_ok(), valid);
        assert_eq!(bsp::split_key(b, F, &t, sb::tmax(&t)).is_ok(), valid);
        assert_eq!(
            clampgen_bench::real_c_key(b, F, &t, (Step::trap(400), 0)).is_ok(),
            valid
        );
        assert_eq!(lal2_sweep::key(b, Cell::Buffer, &t).is_ok(), valid);
        assert_eq!(
            sck::cell_deck_key("cell", b.tools(), &b.setup, &t, &d).is_ok(),
            valid
        );
    };
    b.setup.temp = -40.0;
    check(&b, true);
    for temp in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        b.setup.temp = temp;
        check(&b, false);
    }
    b.setup.temp = C.temp;
    for cap in [0.0, -1e-16, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        b.setup.gate_cap = cap;
        check(&b, false);
    }
}

fn frozen_shift_cache(root: &Path) -> Cache {
    shift_inputs(root);
    std::fs::write(crate::asap7::liberty_path(root, F, C.corner), "cell").unwrap();
    std::fs::write(root.join(format!("asap7-lib/pex_{}.sp", F.suffix())), "pex").unwrap();
    std::fs::write(
        root.join("src/asap7-models/7nm_TT_160803.pm"),
        bck::sample_card(1.80),
    )
    .unwrap();
    std::fs::write(root.join("src/va/bsimcmg.osdi"), b"osdi").unwrap();
    let mut cache = Cache::default();
    cache.freeze();
    let missing = vf::bench(root, &mut cache, F, C).unwrap_err();
    assert!(missing.starts_with("vf shift ") && missing.ends_with("not in the frozen cache"));
    cache
}

#[test]
fn chain_batch_rejects_late_invalid_jobs_before_shift_lookup() {
    let dir = ScratchDir::new("chain-batch");
    let mut cache = frozen_shift_cache(dir.path());
    let chain = crate::lal2_prefix::chain(&[[false; 7]; 5]);
    let t = Timing::new(0.6, 1.0e-8);
    let j = lal2_chain_jobs::Job {
        key: "same".into(),
        chain: &chain,
        cond: C,
        t,
        wiring: None,
    };
    let mut reject = |bad, reason: &str| {
        let jobs = [j.clone(), bad];
        let err = lal2_chain_jobs::run_jobs(dir.path(), &mut cache, F, &jobs, &|_| ()).unwrap_err();
        assert!(err.starts_with(reason), "{err}");
    };
    let mut bad = j.clone();
    bad.t.flat = f64::NAN;
    reject(bad, "invalid clock timing");
    let mut bad = j.clone();
    bad.cond.temp = f64::INFINITY;
    reject(bad, "invalid condition");
    let mut bad = j.clone();
    bad.t.ramp = f64::from_bits(1);
    reject(bad, "invalid simulator step");
    let mut broken = chain.clone();
    broken.signals.clear();
    reject(
        lal2_chain_jobs::Job {
            chain: &broken,
            ..j.clone()
        },
        "0 waves",
    );
    assert!(cache.is_empty());
}

#[test]
fn ring_batch_rejects_late_invalid_jobs_before_shift_lookup() {
    let dir = ScratchDir::new("ring-batch");
    let mut cache = frozen_shift_cache(dir.path());
    let t = Timing::new(0.6, 1.0e-8);
    let mut reject = |bad, reason: &str| {
        let jobs = [(C, t, 8, 2, false), bad];
        let err = ring_run::run_jobs(dir.path(), &mut cache, F, &jobs, &|_| ()).unwrap_err();
        assert!(err.starts_with(reason), "{err}");
    };
    for (stages, hold) in [(0, 2), (8, 0), (8, usize::MAX)] {
        reject((C, t, stages, hold, false), "invalid ring");
    }
    let bad = Timing { vdd: 0.0, ..t };
    reject((C, bad, 8, 2, false), "invalid clock timing");
    let tiny = Timing::new(t.vdd, f64::from_bits(1));
    reject((C, tiny, 8, 2, false), "invalid simulator step");
    let bad = Cond {
        temp: f64::NAN,
        ..C
    };
    reject((bad, t, 8, 2, false), "invalid condition");
    assert!(cache.is_empty());
}

#[test]
fn checked_jobs_reject_bad_flavors_conditions_and_steps_before_cache_access() {
    let dir = ScratchDir::new("invalid");
    let mut b = bench(dir.path(), F);
    let t = Timing::new(0.60, RAMPS[1]);
    let store = dir.path().join("empty");
    let bad = Flavor::Lvt;
    let calls = [(t.ramp, None)];
    assert!(bm::measure_on(&b, (bad, t.vdd), &store, &calls).is_err());
    assert!(bsp::split_key(&b, bad, &t, sb::tmax(&t)).is_err());
    assert!(bsp::measure(&b, bad, &store, &t).is_err());
    assert!(bsp::mixed_key(&b, bad, (&t, &t), sb::tmax(&t)).is_err());
    assert!(clampgen_bench::measure(&b, bad, &store, &t, (Step::trap(400), 0)).is_err());
    assert!(clampgen_bench::real_c_key(&b, F, &t, (Step::gear(0), 0)).is_err());
    let j = job(&b, t);
    let wrong = Cond { corner: "SS", ..C };
    for invalid in [
        Job { flavor: bad, ..j },
        Job { cond: wrong, ..j },
        Job {
            cond: Cond {
                temp: C.temp.next_up(),
                ..C
            },
            ..j
        },
        Job {
            timing: Timing {
                flat: f64::NAN,
                ..t
            },
            ..j
        },
        Job {
            timing: Timing { ramp: 0.0, ..t },
            ..j
        },
    ] {
        assert!(vfr::check_job(&invalid).is_err());
        assert!(invalid.key().is_err());
    }
    for step in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(bsp::split_key(&b, F, &t, step).is_err());
        assert!(bsp::mixed_key(&b, F, (&t, &t), step).is_err());
        assert!(vfr::job_key_at(&j, step).is_err());
        assert!(bm::bench_keys_on_at(&b, (F, t.vdd), &calls, |_| step).is_err());
        assert!(lal2_chain_jobs::transient_key("base", "body", "model", step).is_err());
    }
    for (f, c) in [
        (bad, C),
        (F, wrong),
        (
            F,
            Cond {
                temp: f64::NAN,
                ..C
            },
        ),
    ] {
        assert!(vf::vt_key(&b, f, c).is_err());
        assert!(vf::tg_key(&b, f, c, t.vdd).is_err());
        assert!(vf::chain_key(&b, f, c, CH, &t).is_err());
        assert!(ring_run::job_key(&b, f, &(c, t, 8, 2, false)).is_err());
    }
    assert!(vf::chain_key(&b, F, C, Chain { depth: 0, ..CH }, &t).is_err());
    assert!(ring_run::job_key(&b, F, &(C, t, 0, 2, false)).is_err());
    assert!(vf::tg_key(&b, F, C, f64::NAN).is_err());
    b.tg.cell.nmos.model = bad.models().0;
    b.tg.tg.pmos.model = bad.models().1;
    assert!(vf::vt_key(&b, F, C).is_err());
    assert!(vf::tg_key(&b, F, C, t.vdd).is_err());
    b.setup.pair.pmos.model = bad.models().1;
    assert!(lal2_sweep::key(&b, Cell::Buffer, &t).is_err());
    b.setup.family = Family::S2lal;
    assert!(s2lal_sweep::key(&b, Cell::Buffer, Fanout::Buffer, &t, false, false).is_err());
    assert!(!store.exists());
}
