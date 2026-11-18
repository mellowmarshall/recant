//! Regression tests for #606 store-key hygiene:
//! - SRAM (`KEPT[0]`) vs LVT (`KEPT[1]`) card separation in `feol_spec`, `keyed`,
//!   `at`, `suffix_for`, and `steady_key` (no cross-card replay);
//! - Single evaluation of `tmax_of` per job in `bank_margin::{bench_keys_on_at, measure_on_at}`
//!   and `vdd_flavor_runs::run_jobs_at`;
//! - Non-finite temperature rejection (`NaN`, `±inf`) in `vdd_flavor_runs::check_job`
//!   and non-finite `flat`/`ramp` rejection + `0.25` pin in `s2lal_bench::flat_suffix`;
//! - `bank_clampgen_bench::{real_c_key, measure}` flavor check and `bench_suffix`;
//! - `KEPT_VF` / `vf_suffix_of` exact version-1 keys and non-kept suffixes.

use recant_spice::asap7::Flavor;
use recant_spice::bank_card_key::{
    self as ck, KEPT, KEPT_BENCHES, KEPT_VF, sample_bench, sample_card, sample_tools,
};
use recant_spice::bank_clampgen_bench as cg;
use recant_spice::bank_margin::{self as bm, RAMPS};
use recant_spice::bank_step::Step;
use recant_spice::bank_trap_feol::{feol_spec_with, portable_deck};
use recant_spice::clocks::{Shape, Timing};
use recant_spice::energy::Flow;
use recant_spice::harmonic::Bank;
use recant_spice::lal2::Family;
use recant_spice::lal2_chain_jobs::fingerprint;
use recant_spice::s2lal::Cell;
use recant_spice::s2lal_bench::{self as sb, Outcome};
use recant_spice::s2lal_cache::Cache;
use recant_spice::s2lal_load::Fanout;
use recant_spice::steady_key;
use recant_spice::vdd_flavor::Cond;
use recant_spice::vdd_flavor_runs::{self as vfr, Job};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

fn sample_outcome() -> Outcome {
    Outcome {
        ops: 2,
        phases: vec![Flow::default(); 8],
        data: Flow::default(),
        supply: Flow::default(),
        clamps: Flow::default(),
        swing_error: 0.001,
        worst: "q0h".into(),
        track: Some((0.01, "q0h at 3e-7 s".into())),
        devices: None,
        loads: 0.0,
        transistors: 12,
        points: 100,
    }
}

#[test]
fn sram_and_lvt_kept_cards_never_collide_in_feol_trap_margin_or_steady_keys() {
    let sram_card = "* sram kept stand-in
";
    let lvt_card = "* lvt kept stand-in
";
    let sram_kept = [("sram", fingerprint(sram_card))];
    let raw = ".include /host/m.lib
pre_osdi /host/b.osdi
Vdd vdd 0 0.7";

    // FEOL: SRAM kept card keeps portable_deck alone; LVT card appends model text.
    assert_eq!(
        feol_spec_with(raw, sram_card, &sram_kept),
        portable_deck(raw)
    );
    assert_eq!(
        feol_spec_with(raw, lvt_card, &sram_kept),
        format!("{}\n{lvt_card}", portable_deck(raw))
    );
    assert_ne!(
        feol_spec_with(raw, sram_card, &sram_kept),
        feol_spec_with(raw, lvt_card, &sram_kept)
    );

    // Bank/trap `at_with` at TT 25 C keeps only KEPT[0], never KEPT[1].
    assert_eq!(
        ck::at_with(sram_card.into(), Cond::TYPICAL, &sram_kept),
        None
    );
    assert_eq!(
        ck::at_with(lvt_card.into(), Cond::TYPICAL, &sram_kept).as_deref(),
        Some(lvt_card)
    );

    // `kept_for` maps SRAM -> KEPT[0], LVT -> KEPT[1], SLVT/RVT -> empty.
    assert_eq!(ck::kept_for(Flavor::Sram), &KEPT[0..1]);
    assert_eq!(ck::kept_for(Flavor::Lvt), &KEPT[1..2]);
    assert!(ck::kept_for(Flavor::Slvt).is_empty());
    assert!(ck::kept_for(Flavor::Rvt).is_empty());

    // `steady_key` uses flavor-matched suffix and `sb::flat_suffix`.
    let t = Timing::new(0.60, RAMPS[1]);
    let t_nan = Timing {
        flat: f64::NAN,
        ..t
    };
    let sk_ok = steady_key::key(
        "SRAM 25 C bench 1",
        (Cell::Buffer, true),
        (&t, &t),
        Step::trap(3200),
        sram_card,
    );
    let sk_nan = steady_key::key(
        "SRAM 25 C bench 1",
        (Cell::Buffer, true),
        (&t_nan, &t),
        Step::trap(3200),
        sram_card,
    );
    assert!(!sk_ok.contains(" flat "));
    assert!(sk_nan.contains(" flat NaN"), "{sk_nan}");
    let sk_unknown = steady_key::key(
        "OTHER 25 C bench 1",
        (Cell::Buffer, true),
        (&t, &t),
        Step::trap(3200),
        sram_card,
    );
    assert!(sk_unknown.contains(" card "));
}

#[test]
fn stateful_tmax_callback_runs_once_per_job_and_matches_between_key_and_deck() {
    use std::os::unix::fs::PermissionsExt as _;
    const MARKER: &str = "single-eval-spy-606";
    if std::env::var_os("RECANT_606_SPY").is_none() {
        let exe = std::env::current_exe().unwrap();
        let tdir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("spy-606");
        let _ = std::fs::remove_dir_all(&tdir);
        std::fs::create_dir_all(&tdir).unwrap();
        let out = std::process::Command::new(exe)
            .args([
                "--exact",
                "stateful_tmax_callback_runs_once_per_job_and_matches_between_key_and_deck",
                "--nocapture",
            ])
            .env("RECANT_606_SPY", MARKER)
            .env("RECANT_TOOLS", &tdir)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "child failed:\n{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        return;
    }

    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("spy-606");
    let tlog = dir.join("tran.log");
    let spy = dir.join("spy.sh");
    std::fs::write(
        &spy,
        format!(
            "#!/bin/sh\ngrep '^tran ' \"$3\" | tee -a {}\nexit 1\n",
            tlog.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&spy, std::fs::Permissions::from_mode(0o755)).unwrap();

    let tl = sample_tools(&dir, "tl", &sample_card(1.80), b"osdi");
    let mut b = sample_bench(
        &dir,
        "b",
        Flavor::Sram,
        ("TT", 25.0),
        (0.0003, -0.0081),
        &tl,
    );
    b.tg.tools.tools.ngspice = spy;

    // 1. Margin: callback returns 1.25e-11 on call 0, 9.99e-11 on call 1+.
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    fn next_step(_: &Timing) -> f64 {
        if CALLS.fetch_add(1, Ordering::SeqCst) == 0 {
            1.25e-11
        } else {
            9.99e-11
        }
    }
    CALLS.store(0, Ordering::SeqCst);
    let store = dir.join("mstore");
    let err = bm::measure_on_at(
        &b,
        (Flavor::Sram, 0.60),
        &store,
        &[(RAMPS[1], None)],
        next_step,
    )
    .unwrap_err();
    assert_eq!(
        CALLS.load(Ordering::SeqCst),
        1,
        "tmax_of must run once per job"
    );
    assert!(err.contains("tran 1.25e-11 "), "{err}");

    // Seed warm cache at 1.25e-11: first stateful call hits (1 call), second misses (2nd call -> 9.99e-11).
    let k1 = bm::bench_keys_on_at(&b, (Flavor::Sram, 0.60), &[(RAMPS[1], None)], |_| 1.25e-11)
        .unwrap()[0]
        .clone();
    {
        let mut mc = Cache::open(Some(store.join("margin.tsv"))).unwrap();
        mc.outcome(&k1, || Ok(sample_outcome())).unwrap();
    }
    let mut seq = 0usize;
    let pts = bm::measure_on_at(
        &b,
        (Flavor::Sram, 0.60),
        &store,
        &[(RAMPS[1], None)],
        |_| {
            seq += 1;
            if seq == 1 { 1.25e-11 } else { 9.99e-11 }
        },
    )
    .unwrap();
    assert_eq!(seq, 1);
    assert_eq!(pts[0].outcome.ops, 2);

    // 2. vdd_flavor_runs: closure runs once per job and passes exact step to deck.
    let mut vf_calls = 0usize;
    let mut vfc = Cache::open(None).unwrap();
    let j = Job {
        bench: &b,
        cell: Cell::Buffer,
        flavor: Flavor::Sram,
        cond: Cond::TYPICAL,
        timing: Timing::new(0.60, RAMPS[1]).with_shape(Shape::Harmonic(Bank::ideal(9))),
        wire: None,
    };
    let runs = vfr::run_jobs_at(
        &mut vfc,
        &[j],
        |_| {
            vf_calls += 1;
            if vf_calls == 1 { 1.25e-11 } else { 9.99e-11 }
        },
        &|_| (),
    )
    .unwrap();
    assert_eq!(vf_calls, 1);
    assert!(runs[0].error.is_some());
    let seen: Vec<_> = std::fs::read_to_string(&tlog)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(seen.len(), 2, "{seen:?}");
    for line in &seen {
        assert!(
            line.starts_with("tran 1.25e-11 ") && line.ends_with(" 0 1.25e-11"),
            "{line}"
        );
    }
}

#[test]
fn non_finite_temperatures_and_flat_times_are_rejected_and_flat_fraction_is_pinned() {
    assert_eq!(sb::STORED_FLAT_FRACTION, 0.25);
    let t = Timing::new(0.60, RAMPS[1]);
    assert_eq!(sb::flat_suffix(&t), "");
    for bad_flat in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.26 * t.ramp] {
        assert_ne!(
            sb::flat_suffix(&Timing {
                flat: bad_flat,
                ..t
            }),
            ""
        );
    }
    for bad_ramp in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        for flat in [0.25 * bad_ramp, 1e-8] {
            assert_ne!(
                sb::flat_suffix(&Timing {
                    ramp: bad_ramp,
                    flat,
                    ..t
                }),
                ""
            );
        }
    }

    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("nan-temp-606");
    let _ = std::fs::remove_dir_all(&dir);
    let tl = sample_tools(&dir, "tl", &sample_card(1.80), b"osdi");
    let b_ok = sample_bench(
        &dir,
        "ok",
        Flavor::Sram,
        ("TT", 25.0),
        (0.0003, -0.0081),
        &tl,
    );
    let mut vfc = Cache::open(None).unwrap();
    let base_job = Job {
        bench: &b_ok,
        cell: Cell::Buffer,
        flavor: Flavor::Sram,
        cond: Cond::TYPICAL,
        timing: t,
        wire: None,
    };
    let rvk = vfr::job_key_at(&base_job, sb::tmax(&t)).unwrap();
    vfc.outcome(&rvk, || Ok(sample_outcome())).unwrap();
    vfc.numbers(&format!("window {rvk}"), || Ok(vec![0.01]))
        .unwrap();

    for bad_temp in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let b_bad = sample_bench(
            &dir,
            "bad",
            Flavor::Sram,
            ("TT", bad_temp),
            (0.0003, -0.0081),
            &tl,
        );
        let j_bench_bad = Job {
            bench: &b_bad,
            ..base_job
        };
        assert!(vfr::check_job(&j_bench_bad).is_err());
        assert!(vfr::run_jobs(&mut vfc, &[j_bench_bad], &|_| ()).is_err());

        let j_cond_bad = Job {
            cond: Cond {
                corner: "TT",
                temp: bad_temp,
            },
            ..base_job
        };
        assert!(vfr::check_job(&j_cond_bad).is_err());
        assert!(vfr::run_jobs(&mut vfc, &[j_cond_bad], &|_| ()).is_err());

        let j_both_nan = Job {
            bench: &b_bad,
            cond: Cond {
                corner: "TT",
                temp: bad_temp,
            },
            ..base_job
        };
        assert!(vfr::check_job(&j_both_nan).is_err());
    }
    let j_near = Job {
        cond: Cond {
            corner: "TT",
            temp: 25.0 + 1e-6,
        },
        ..base_job
    };
    assert!(vfr::check_job(&j_near).is_err());
    for bad_step in [0.0, -1e-12, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(
            !sb::tmax_suffix(1e-12, bad_step).is_empty()
                && !sb::tmax_suffix(bad_step, 1e-12).is_empty()
        );
        assert!(vfr::job_key_at(&base_job, bad_step).is_err());
        assert!(
            bm::bench_keys_on_at(&b_ok, (Flavor::Sram, 0.60), &[(RAMPS[1], None)], |_| {
                bad_step
            })
            .is_err()
        );
    }
    let mut pre_calls = 0usize;
    let mut bad_second = base_job;
    bad_second.cond.temp = f64::NAN;
    assert!(
        vfr::run_jobs_at(
            &mut vfc,
            &[base_job, bad_second],
            |_| {
                pre_calls += 1;
                1e-12
            },
            &|_| (),
        )
        .is_err()
    );
    assert_eq!(
        pre_calls, 0,
        "invalid batch must fail before invoking tmax_of"
    );
}

#[test]
fn clampgen_measure_checks_flavor_and_carries_bench_and_card_suffixes() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("clampgen-606");
    let _ = std::fs::remove_dir_all(&dir);
    let tl_a = sample_tools(&dir, "a", &sample_card(1.80), b"osdi 1");
    let tl_same = sample_tools(&dir.join("m"), "a2", &sample_card(1.80), b"osdi 1");
    let tl_osdi = sample_tools(&dir, "bo", &sample_card(1.80), b"osdi 2");
    let tl_card = sample_tools(&dir, "bc", &sample_card(1.81), b"osdi 1");

    let b_vf = sample_bench(
        &dir,
        "vf",
        Flavor::Sram,
        ("TT", 25.0),
        (0.0003, -0.0081),
        &tl_a,
    );
    let b_same = sample_bench(
        &dir,
        "vfs",
        Flavor::Sram,
        ("TT", 25.0),
        (0.0003, -0.0081),
        &tl_same,
    );
    let b_load = sample_bench(
        &dir,
        "ld",
        Flavor::Sram,
        ("TT", 25.0),
        (-0.0161, -0.0062),
        &tl_a,
    );
    let b_hot = sample_bench(
        &dir,
        "hot",
        Flavor::Sram,
        ("TT", 125.0),
        (0.0003, -0.0081),
        &tl_a,
    );
    let b_osdi = sample_bench(
        &dir,
        "bo",
        Flavor::Sram,
        ("TT", 25.0),
        (0.0003, -0.0081),
        &tl_osdi,
    );
    let b_card = sample_bench(
        &dir,
        "bc",
        Flavor::Sram,
        ("TT", 25.0),
        (0.0003, -0.0081),
        &tl_card,
    );
    let b_lvt = sample_bench(
        &dir,
        "lvt",
        Flavor::Lvt,
        ("TT", 25.0),
        (-0.0156, 0.0080),
        &tl_a,
    );
    let mut b_s2 = sample_bench(
        &dir,
        "s2",
        Flavor::Sram,
        ("TT", 25.0),
        (0.0003, -0.0081),
        &tl_a,
    );
    b_s2.setup.family = Family::S2lal;

    let t = Timing::new(0.60, RAMPS[1]).with_shape(Shape::Harmonic(Bank::ideal(9)));
    let step = Step::trap(3200);
    let store = dir.join("store");
    std::fs::create_dir_all(&store).unwrap();

    // Wrong flavor or non-2LAL family fails before opening cache or creating dir.
    let no_dir = dir.join("never-created");
    assert!(cg::measure(&b_vf, Flavor::Lvt, &no_dir, &t, (step, 0)).is_err());
    assert!(cg::measure(&b_lvt, Flavor::Sram, &no_dir, &t, (step, 0)).is_err());
    assert!(cg::measure(&b_s2, Flavor::Sram, &no_dir, &t, (step, 0)).is_err());
    assert!(!no_dir.exists());

    // Seed clampgen.tsv under `b_vf` key (`after = 0` and `after = 1` differ).
    let k0 = cg::real_c_key(&b_vf, Flavor::Sram, &t, (step, 0)).unwrap();
    let k1 = cg::real_c_key(&b_vf, Flavor::Sram, &t, (step, 1)).unwrap();
    assert_ne!(k0, k1);
    assert!(!k0.contains(" after ") && k1.contains(" after 1 "));
    {
        let mut c = Cache::open(Some(store.join("clampgen.tsv"))).unwrap();
        c.numbers(&k0, || Ok(vec![1e-18; 21])).unwrap();
    }
    assert!(cg::measure(&b_vf, Flavor::Sram, &store, &t, (step, 0)).is_ok());
    assert!(cg::measure(&b_same, Flavor::Sram, &store, &t, (step, 0)).is_ok());
    for wrong in [&b_load, &b_hot, &b_osdi, &b_card] {
        assert!(cg::measure(wrong, Flavor::Sram, &store, &t, (step, 0)).is_err());
    }
    assert!(cg::measure(&b_vf, Flavor::Sram, &store, &t, (step, 1)).is_err());
    let _ = KEPT_BENCHES;
}

#[test]
fn kept_vf_table_covers_all_12_corners_and_flags_moved_bench_or_card() {
    assert_eq!(KEPT_VF.len(), 12);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("vf-sfx-606");
    let tl = sample_tools(&dir, "tl", &sample_card(1.80), b"osdi");
    let b = sample_bench(
        &dir,
        "b",
        Flavor::Sram,
        ("TT", 125.0),
        (0.0003, -0.0081),
        &tl,
    );
    // Temperature is normalized in vf_bench_fingerprint (`25.0`), so TT 125 C matches TT 25 C bench_fp.
    let b_25 = sample_bench(
        &dir,
        "b25",
        Flavor::Sram,
        ("TT", 25.0),
        (0.0003, -0.0081),
        &tl,
    );
    assert_eq!(
        ck::vf_bench_fingerprint(&b.setup, b.tg.shift),
        ck::vf_bench_fingerprint(&b_25.setup, b_25.tg.shift)
    );
    let mut b_buf = sample_bench(
        &dir,
        "bb",
        Flavor::Sram,
        ("TT", 25.0),
        (0.0003, -0.0081),
        &tl,
    );
    b_buf.setup.fanout = Fanout::Own;
    assert_eq!(
        ck::vf_bench_fingerprint(&b_buf.setup, b_buf.tg.shift),
        ck::vf_bench_fingerprint(&b_25.setup, b_25.tg.shift)
    );
    // Non-kept card + non-kept bench produces both `bench` and `card` suffixes.
    let sfx = ck::vf_suffix(&b_25, Flavor::Sram, "TT", &sample_card(1.80));
    assert!(sfx.contains(" bench ") && sfx.contains(" card "), "{sfx}");
    // Unknown corner produces both suffixes.
    let sfx_u = ck::vf_suffix(&b_25, Flavor::Sram, "FS", &sample_card(1.80));
    assert!(
        sfx_u.contains(" bench ") && sfx_u.contains(" card "),
        "{sfx_u}"
    );
}
