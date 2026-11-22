//! Live cell-bench run call-site checks for `bank_margin`, `bank_split`,
//! `bank_step`, `bank_steady`, and `vdd_flavor_runs` (issues #502, #586):
//! stand-in caches and `/nonexistent-ngspice` or a `tran`-line spy script,
//! with zero real SPICE invocations.

use recant_spice::asap7::Flavor;
use recant_spice::bank_card_key::{
    bench_suffix, model_text, sample_bench, sample_card, sample_tools,
};
use recant_spice::bank_margin::{self as bm, EVEN, Error, RAMPS};
use recant_spice::bank_split::{self as bsp, Split as CellSplit};
use recant_spice::bank_steady;
use recant_spice::bank_step::{self, Step};
use recant_spice::clocks::{Shape, Timing};
use recant_spice::energy::Flow;
use recant_spice::harmonic::Bank;
use recant_spice::lal2::Family;
use recant_spice::s2lal::Cell;
use recant_spice::s2lal_bench::{self as sb, Outcome};
use recant_spice::s2lal_cache::Cache;
use recant_spice::vdd_flavor::Cond;
use recant_spice::vdd_flavor_runs::{self as vfr, Job};
use std::path::Path;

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

fn sample_cell_split() -> CellSplit {
    CellSplit {
        ticks: [1e-18; 8],
        roles: [3e-18, 3e-18, 2e-18],
        sources: [6e-18, 1e-18, 1e-18, 0.5e-18],
        delivered: 1e-16,
        loads: 0.5e-18,
    }
}

fn half_tmax(t: &Timing) -> f64 {
    0.5 * sb::tmax(t)
}

#[test]
fn cell_bench_call_sites_replay_matching_keys_and_refuse_moved_step_bench_card_osdi_or_flavor() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("call-sites-cell");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let card_a = sample_card(1.80);
    let tl_a = sample_tools(&dir, "a", &card_a, b"osdi v1");
    let tl_same = sample_tools(&dir.join("moved"), "a2", &card_a, b"osdi v1");
    let tl_osdi = sample_tools(&dir, "bo", &card_a, b"osdi v2");
    let tl_card = sample_tools(&dir, "bc", &sample_card(1.81), b"osdi v1");

    let b_vf = sample_bench(
        &dir,
        "vf",
        Flavor::Sram,
        ("TT", 25.0),
        (0.0003, -0.0081),
        &tl_a,
    );
    let b_same = sample_bench(
        &dir.join("moved"),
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
        "ht",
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
        "lv",
        Flavor::Lvt,
        ("TT", 25.0),
        (-0.0161, -0.0062),
        &tl_a,
    );
    let b_s2 = sample_bench(
        &dir,
        "s2",
        Flavor::Sram,
        ("TT", 25.0),
        (0.0003, -0.0081),
        &tl_a,
    )
    .of_family(Family::S2lal);

    let store = dir.join("store");
    std::fs::create_dir_all(&store).unwrap();
    let jobs = [(RAMPS[1], Some(Error::None))];
    let tr_w = Timing::new(0.60, RAMPS[1]);
    let hm_w = tr_w.with_shape(Shape::Harmonic(Bank::ideal(9)));
    let mk = &bm::bench_keys_on_at(&b_vf, (Flavor::Sram, 0.60), &jobs, sb::tmax).unwrap()[0];
    let fake_lvt = bm::card_key_at(
        Flavor::Sram,
        &hm_w,
        sb::tmax(&hm_w),
        &bench_suffix(&b_lvt),
        &model_text(b_lvt.tools()).unwrap(),
    );
    {
        let mut c = Cache::open(Some(store.join("margin.tsv"))).unwrap();
        c.outcome(mk, || Ok(sample_outcome())).unwrap();
        c.outcome(&fake_lvt, || Ok(sample_outcome())).unwrap();
    }
    assert_eq!(
        bm::measure_on(&b_vf, (Flavor::Sram, 0.60), &store, &jobs).unwrap()[0]
            .outcome
            .swing_error,
        0.001
    );
    assert!(bm::measure_on(&b_same, (Flavor::Sram, 0.60), &store, &jobs).is_ok());
    for wrong in [&b_load, &b_hot, &b_osdi, &b_card, &b_lvt, &b_s2] {
        assert!(bm::measure_on(wrong, (Flavor::Sram, 0.60), &store, &jobs).is_err());
    }
    assert!(bm::measure_on_at(&b_vf, (Flavor::Sram, 0.60), &store, &jobs, half_tmax).is_err());

    assert_ne!(
        bm::card_key_on(Flavor::Sram, &tr_w, "c"),
        bm::card_key_on(
            Flavor::Sram,
            &Timing {
                flat: 0.5 * tr_w.ramp,
                ..tr_w
            },
            "c"
        )
    );
    let (lvt_card, vf_card) = (
        model_text(b_lvt.tools()).unwrap(),
        model_text(b_vf.tools()).unwrap(),
    );
    let (lvt_bsfx, vf_bsfx) = (bench_suffix(&b_lvt), bench_suffix(&b_vf));
    let sk = bsp::split_key(&b_vf, Flavor::Sram, &hm_w, sb::tmax(&hm_w)).unwrap();
    let mxk = bsp::mixed_key(&b_vf, Flavor::Sram, (&tr_w, &hm_w), sb::tmax(&hm_w)).unwrap();
    let (tr_ck, hm_ck) = (
        bm::card_key_on(Flavor::Sram, &tr_w, &vf_card),
        bm::card_key_on(Flavor::Sram, &hm_w, &vf_card),
    );
    assert_eq!(mxk, format!("split rail {tr_ck} gates {hm_ck}{vf_bsfx}"));
    assert_eq!(
        bsp::mixed_key(&b_vf, Flavor::Sram, (&hm_w, &tr_w), sb::tmax(&hm_w)).unwrap(),
        format!("split rail {hm_ck} gates {tr_ck}{vf_bsfx}")
    );
    let fake_sk = format!(
        "split {}",
        bm::card_key_at(Flavor::Sram, &hm_w, sb::tmax(&hm_w), &lvt_bsfx, &lvt_card)
    );
    let (lvt_tr_ck, lvt_hm_ck) = (
        bm::card_key_on(Flavor::Sram, &tr_w, &lvt_card),
        bm::card_key_on(Flavor::Sram, &hm_w, &lvt_card),
    );
    let fake_mxk = format!("split rail {lvt_tr_ck} gates {lvt_hm_ck}{lvt_bsfx}");
    let step400 = Step::trap(400);
    let step_ok_k = format!(
        "split {} rail {hm_ck} gates {hm_ck}{vf_bsfx}",
        step400.key()
    );
    let fake_step_k = format!(
        "split {} rail {lvt_hm_ck} gates {lvt_hm_ck}{lvt_bsfx}",
        step400.key()
    );
    let steady_ok_k = format!(
        "cycles after 1 {} rail {hm_ck} gates {hm_ck}{vf_bsfx}",
        step400.key()
    );
    let fake_steady_k = format!(
        "cycles after 1 {} rail {lvt_hm_ck} gates {lvt_hm_ck}{lvt_bsfx}",
        step400.key()
    );
    let sp_val = sample_cell_split();
    let mut step_vec = sp_val.to_vec();
    step_vec.extend([0.001, -1.0, 1000.0]);
    {
        let mut c = Cache::open(Some(store.join("split.tsv"))).unwrap();
        for k in [&sk, &mxk, &fake_sk, &fake_mxk] {
            c.numbers(k, || Ok(sp_val.to_vec())).unwrap();
        }
        for k in [&step_ok_k, &fake_step_k] {
            c.numbers(k, || Ok(step_vec.clone())).unwrap();
        }
        let mut steady_vec = sp_val.to_vec();
        steady_vec.extend(sp_val.to_vec());
        steady_vec.extend([1.0, 0.001]);
        for k in [&steady_ok_k, &fake_steady_k] {
            c.numbers(k, || Ok(steady_vec.clone())).unwrap();
        }
    }
    assert!(bank_step::measure(&b_vf, Flavor::Sram, &store, (&hm_w, &hm_w), step400).is_ok());
    assert!(
        bank_steady::measure_cycles(&b_vf, Flavor::Sram, &store, (&hm_w, &hm_w), (step400, 1))
            .is_ok()
    );
    assert_eq!(
        bsp::measure(&b_vf, Flavor::Sram, &store, &hm_w).unwrap(),
        sp_val
    );
    assert_eq!(
        bsp::measure(&b_same, Flavor::Sram, &store, &hm_w).unwrap(),
        sp_val
    );
    assert_eq!(
        bsp::measure_mixed(&b_vf, Flavor::Sram, &store, (&tr_w, &hm_w)).unwrap(),
        sp_val
    );
    assert_eq!(
        bsp::measure_mixed(&b_same, Flavor::Sram, &store, (&tr_w, &hm_w)).unwrap(),
        sp_val
    );
    assert!(bank_step::measure(&b_same, Flavor::Sram, &store, (&hm_w, &hm_w), step400).is_ok());
    assert!(
        bank_steady::measure_cycles(&b_same, Flavor::Sram, &store, (&hm_w, &hm_w), (step400, 1))
            .is_ok()
    );
    for wrong in [&b_load, &b_hot, &b_osdi, &b_card, &b_lvt, &b_s2] {
        assert!(bsp::measure(wrong, Flavor::Sram, &store, &hm_w).is_err());
        assert!(bsp::measure_mixed(wrong, Flavor::Sram, &store, (&tr_w, &hm_w)).is_err());
        assert!(bank_step::measure(wrong, Flavor::Sram, &store, (&hm_w, &hm_w), step400).is_err());
        assert!(
            bank_steady::measure_cycles(wrong, Flavor::Sram, &store, (&hm_w, &hm_w), (step400, 1))
                .is_err()
        );
    }
    assert_ne!(sb::tmax_suffix(1e-12, 1e-12 * (1.0 + 1e-6)), "");
    assert_ne!(
        sb::flat_suffix(&Timing {
            flat: (0.25 + 1e-6) * tr_w.ramp,
            ..tr_w
        }),
        ""
    );
    for m in [0.5, 1.0 + 1e-6] {
        assert!(bsp::measure_at(&b_vf, Flavor::Sram, &store, &hm_w, m * sb::tmax(&hm_w)).is_err());
    }
    assert!(
        bsp::measure_mixed_at(
            &b_vf,
            Flavor::Sram,
            &store,
            (&tr_w, &hm_w),
            0.5 * sb::tmax(&hm_w)
        )
        .is_err()
    );

    let mut vfc = Cache::open(None).unwrap();
    let job_ok = Job {
        bench: &b_vf,
        cell: Cell::Buffer,
        flavor: Flavor::Sram,
        cond: Cond::TYPICAL,
        timing: hm_w,
        wire: None,
    };
    let vk = job_ok.key().unwrap();
    assert_eq!(
        vfr::key(Cell::Buffer, Flavor::Sram, Cond::TYPICAL, &hm_w),
        "vf buffer SRAM TT 25 0.6 1e-7 N=9"
    );
    assert_eq!(
        vfr::key(
            Cell::Buffer,
            Flavor::Sram,
            Cond::TYPICAL,
            &tr_w.with_shape(Shape::FlatTopSine)
        ),
        "vf buffer SRAM TT 25 0.6 1e-7 sine"
    );
    assert_eq!(
        vfr::key(
            Cell::Buffer,
            Flavor::Sram,
            Cond::TYPICAL,
            &tr_w.with_shape(Shape::Harmonic(Bank::lanczos(9)))
        ),
        "vf buffer SRAM TT 25 0.6 1e-7 N=9 Lanczos"
    );
    let rvk = vfr::job_key_at(&job_ok, sb::tmax(&hm_w)).unwrap();
    assert_eq!(vk, rvk, "Job::key() must match job_key_at at default step");
    assert!(
        vk.contains(" bench ") && vk.contains(" card "),
        "Job::key() must include bench and card suffixes on non-kept benches: {vk}"
    );
    assert!(
        Job {
            bench: &b_card,
            ..job_ok
        }
        .key()
        .unwrap()
            != vk
    );
    assert!(
        Job {
            bench: &b_hot,
            ..job_ok
        }
        .key()
        .is_err()
    );
    vfc.outcome(&rvk, || Ok(sample_outcome())).unwrap();
    vfc.numbers(&format!("window {rvk}"), || Ok(vec![0.01]))
        .unwrap();
    vfc.numbers(&format!("rule {rvk}"), || Ok(vec![0.02]))
        .unwrap();
    assert_eq!(
        vfr::run_jobs(&mut vfc, &[job_ok], &|_| ()).unwrap()[0].window,
        Some(0.01)
    );
    assert_eq!(
        vfr::run_jobs(
            &mut vfc,
            &[Job {
                bench: &b_same,
                ..job_ok
            }],
            &|_| ()
        )
        .unwrap()[0]
            .window,
        Some(0.01)
    );
    for miss_b in [&b_load, &b_osdi, &b_card] {
        assert!(
            vfr::run_jobs(
                &mut vfc,
                &[Job {
                    bench: miss_b,
                    ..job_ok
                }],
                &|_| ()
            )
            .unwrap()[0]
                .error
                .is_some()
        );
    }
    assert!(
        vfr::run_jobs_at(&mut vfc, &[job_ok], half_tmax, &|_| ()).unwrap()[0]
            .error
            .is_some()
    );

    let (e1, e2) = (
        tr_w.with_shape(Error::Phase(3, 2.0).shape()),
        tr_w.with_shape(Error::Phase(3, -2.0).shape()),
    );
    let (ev1, ev2) = (
        tr_w.with_shape(Shape::Even(Bank::ideal(9), EVEN)),
        tr_w.with_shape(Shape::Even(Bank::ideal(9), EVEN.scale(2.0))),
    );
    assert_ne!(
        vfr::key(Cell::Buffer, Flavor::Sram, Cond::TYPICAL, &e1),
        vfr::key(Cell::Buffer, Flavor::Sram, Cond::TYPICAL, &e2)
    );
    assert_ne!(
        vfr::key(Cell::Buffer, Flavor::Sram, Cond::TYPICAL, &ev1),
        vfr::key(Cell::Buffer, Flavor::Sram, Cond::TYPICAL, &ev2)
    );
    assert_ne!(
        vfr::key(Cell::Buffer, Flavor::Sram, Cond::TYPICAL, &tr_w),
        vfr::key(
            Cell::Buffer,
            Flavor::Sram,
            Cond::TYPICAL,
            &Timing {
                flat: 0.5 * tr_w.ramp,
                ..tr_w
            }
        )
    );
    for bad_job in [
        Job {
            flavor: Flavor::Lvt,
            ..job_ok
        },
        Job {
            cond: Cond {
                corner: "SS",
                temp: 25.0,
            },
            ..job_ok
        },
        Job {
            cond: Cond {
                corner: "TT",
                temp: 125.0,
            },
            ..job_ok
        },
        Job {
            bench: &b_s2,
            ..job_ok
        },
    ] {
        assert!(vfr::run_jobs(&mut vfc, &[bad_job], &|_| ()).is_err());
    }
}

#[test]
fn custom_steps_reach_the_transient_deck_in_margin_split_and_vf() {
    use std::os::unix::fs::PermissionsExt as _;
    const MARKER: &str = "step-spy-child";
    let tdir = recant_spice::asap7::tools_dir();
    if !tdir.join(MARKER).exists() {
        let dir =
            Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("step-spy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(MARKER), "").unwrap();
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "bank_call_site_keys::custom_steps_reach_the_transient_deck_in_margin_split_and_vf",
            ])
            .env("RECANT_TOOLS", &dir)
            .output()
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success() && stdout.contains("1 passed"),
            "child failed:\n{stdout}{}",
            String::from_utf8_lossy(&out.stderr)
        );
        return;
    }
    const WANT: f64 = 1.25e-11;
    let dir = tdir;
    let tlog = dir.join("tran.log");
    let spy = dir.join("spy-ngspice.sh");
    std::fs::write(
        &spy,
        format!(
            "#!/bin/sh\ngrep '^tran ' \"$3\" | tee -a {}\nexit 1\n",
            tlog.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&spy, std::fs::Permissions::from_mode(0o755)).unwrap();

    let tl = sample_tools(&dir, "sp", &sample_card(1.80), b"osdi");
    let mut b = sample_bench(
        &dir,
        "sb",
        Flavor::Sram,
        ("TT", 25.0),
        (0.0003, -0.0081),
        &tl,
    );
    b.tg.tools.tools.ngspice = spy;

    let store = dir.join("store");
    let tr_w = Timing::new(0.60, RAMPS[1]);
    let hm_w = tr_w.with_shape(Shape::Harmonic(Bank::ideal(9)));

    let e1 = bm::measure_on_at(
        &b,
        (Flavor::Sram, 0.60),
        &store,
        &[(RAMPS[1], None)],
        |_| WANT,
    )
    .unwrap_err();
    assert!(e1.contains("tran 1.25e-11 "), "{e1}");
    let e2 = bsp::measure_at(&b, Flavor::Sram, &store, &hm_w, WANT).unwrap_err();
    assert!(e2.contains("tran 1.25e-11 "), "{e2}");
    let e3 = bsp::measure_mixed_at(&b, Flavor::Sram, &store, (&tr_w, &hm_w), WANT).unwrap_err();
    assert!(e3.contains("tran 1.25e-11 "), "{e3}");

    let mut vfc = Cache::open(None).unwrap();
    let j = Job {
        bench: &b,
        cell: Cell::Buffer,
        flavor: Flavor::Sram,
        cond: Cond::TYPICAL,
        timing: hm_w,
        wire: None,
    };
    let e4 = vfr::run_jobs_at(&mut vfc, &[j], |_| WANT, &|_| ()).unwrap()[0]
        .error
        .clone()
        .unwrap();
    assert!(!e4.is_empty());
    let seen: Vec<_> = std::fs::read_to_string(&tlog)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(seen.len(), 4, "{seen:?}");
    for line in &seen {
        assert!(
            line.starts_with("tran 1.25e-11 ") && line.ends_with(" 0 1.25e-11"),
            "{line}"
        );
    }
    recant_spice::ngspice::assert_budget_kept();
}
