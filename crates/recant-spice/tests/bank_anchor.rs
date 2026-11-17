//! Goal 1 of issue #524: measure odd-user needs, even-user needs, and
//! 8-phase block `G` per harmonic error (steady window `after_waves = 1`)
//! on both picks (`10 MHz SRAM 0.70 V` and `1 MHz SRAM 0.60 V`).

use recant_spice::asap7;
use recant_spice::bank_anchor::{ShareStats, share_stats};
use recant_spice::bank_cosim::{self as bc};
use recant_spice::bank_cosim_jobs::Ctx;
use recant_spice::bank_margin::{Error, RAMPS};
use recant_spice::bank_margins as ms;
use recant_spice::bank_relock::{Law, READING_ERROR};
use recant_spice::bank_relock_model as model;
use recant_spice::bank_settle::{GUARDED, SETTLE, Schedule, WEIGHTS};
use recant_spice::bank_slow::{SLOW, Slow};
use recant_spice::bank_slow_run::{self as sr, CASES, Case, Plant};
use recant_spice::bank_step::Step;
use recant_spice::steady_margins as sm;
use std::path::Path;
use std::sync::Mutex;

const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");
const SLOW_STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-slow");
const MARGIN_STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/steady-margins");

const SEEDS: usize = 3;
const CYCLES: usize = 4096;
const LOOP: Slow = Slow {
    m: 32,
    step: 0.05,
    p: 1.5,
    ..SLOW
};

fn law(e: f64) -> Law {
    Law {
        scaled: true,
        ff: Some(e),
        turn: true,
        env: true,
    }
}

fn seed(c: &Case, s: &Slow, law: &Law, n: usize) -> u64 {
    format!("{} {s:?} {law:?} seed {n}", c.name)
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
        })
}

type Run = (Case, Slow, f64, usize, usize, Schedule);

fn unheld_runs() -> Vec<Run> {
    let mut g = Vec::new();
    for k in 0..SEEDS {
        for e in [READING_ERROR, -READING_ERROR] {
            g.push((CASES[2], LOOP, e, CYCLES, k, Schedule::None));
        }
        g.push((CASES[0], LOOP, READING_ERROR, CYCLES, k, Schedule::None));
        g.push((CASES[1], LOOP, READING_ERROR, CYCLES, k, Schedule::None));
    }
    for k in 0..SEEDS {
        g.push((CASES[1], LOOP, -READING_ERROR, CYCLES, k, Schedule::None));
    }
    g
}

fn guarded_runs() -> Vec<Run> {
    unheld_runs()
        .into_iter()
        .map(|(c, s, e, _, k, _)| {
            (
                c,
                s,
                e,
                3 * CYCLES / 2,
                k + 4 * SEEDS,
                Schedule::Guarded(GUARDED, WEIGHTS),
            )
        })
        .collect()
}

fn weighted_runs() -> Vec<Run> {
    let graded = Schedule::Graded(SETTLE, WEIGHTS);
    let mut g: Vec<Run> = unheld_runs()
        .into_iter()
        .filter(|r| r.0.drift_ppm == 0.0 || (r.0.drift_ppm < -200.0 && r.2 < 0.0))
        .map(|(c, s, e, _, k, _)| (c, s, e, 3 * CYCLES / 2, k + 2 * SEEDS, graded))
        .collect();
    g.extend(
        unheld_runs()
            .into_iter()
            .filter(|r| r.0.drift_ppm < -100.0 && !(r.0.drift_ppm < -200.0 && r.2 < 0.0))
            .map(|(c, s, e, _, k, _)| (c, s, e, 3 * CYCLES / 2, k + 3 * SEEDS, graded)),
    );
    g
}

fn eval_stored(runs: &[Run], dev: &ms::Device) -> Vec<ShareStats> {
    let cx = Ctx::new(&asap7::tools_dir(), COSIM.as_ref(), 0).unwrap();
    let d = &cx.design;
    let p = Plant {
        tools: cx.bench.tools(),
        temp: cx.bench.setup.temp,
        design: d,
        timing: &cx.timing,
        ph: bc::PHASE,
        tau: cx.stage.tau,
    };
    let next = Mutex::new(0usize);
    let done: Mutex<Vec<Option<ShareStats>>> = Mutex::new(runs.iter().map(|_| None).collect());
    std::thread::scope(|s| {
        for _ in 0..4 {
            let (p, next, done) = (&p, &next, &done);
            s.spawn(recant_meter::carry(move || {
                loop {
                    let i = {
                        let mut n = next.lock().unwrap();
                        *n += 1;
                        *n - 1
                    };
                    let Some((c, sl, e, n, k, h)) = runs.get(i) else {
                        break;
                    };
                    let l = law(*e);
                    let r = sr::run_held(
                        p,
                        c,
                        (sl, &l, h),
                        (*n, seed(c, sl, &l, *k)),
                        SLOW_STORE.as_ref(),
                    )
                    .expect("a stored run");
                    done.lock().unwrap()[i] = Some(share_stats(d, &r.cycles, dev, 1024));
                }
            }));
        }
    });
    done.into_inner()
        .unwrap()
        .into_iter()
        .map(|x| x.unwrap())
        .collect()
}

fn summarize(label: &str, runs: &[Run], st: &[ShareStats]) {
    let mut maxs: Vec<f64> = st.iter().map(|s| s.max_share).collect();
    let mut p99s: Vec<f64> = st.iter().map(|s| s.p99_share).collect();
    let mut meds: Vec<f64> = st.iter().map(|s| s.median_share).collect();
    maxs.sort_by(f64::total_cmp);
    p99s.sort_by(f64::total_cmp);
    meds.sort_by(f64::total_cmp);
    let mut ph_max = [0.0f64; 4];
    for s in st {
        for (pm, &v) in ph_max.iter_mut().zip(&s.per_h_max) {
            *pm = pm.max(v);
        }
    }
    eprintln!(
        "### {label} ({} runs): zero-exit max_share min/med/max = {:.4} / {:.4} / {:.4}; p99 max = {:.4}; med_cycle max = {:.4}; per-h peak (3,5,7,9) = [{:.4}, {:.4}, {:.4}, {:.4}]",
        st.len(),
        maxs[0],
        maxs[maxs.len() / 2],
        *maxs.last().unwrap(),
        *p99s.last().unwrap(),
        *meds.last().unwrap(),
        ph_max[0],
        ph_max[1],
        ph_max[2],
        ph_max[3],
    );
    for (r, s) in runs.iter().zip(st) {
        eprintln!(
            "  {} ff={:+.2} k={}: within={} max={:.4} p99={:.4} med={:.4} per_h=[{:.3},{:.3},{:.3},{:.3}] ok1_fails={}",
            r.0.name,
            r.2,
            r.4,
            s.within_dev,
            s.max_share,
            s.p99_share,
            s.median_share,
            s.per_h_max[0],
            s.per_h_max[1],
            s.per_h_max[2],
            s.per_h_max[3],
            s.band_1st_fails
        );
    }
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (reads stored 10 MHz bank-slow runs + envelope model)"]
fn goal1_odd_user_needs() {
    for (name, runs) in [
        ("10 MHz unheld (seeds 0..2, SRAM_070)", unheld_runs()),
        (
            "10 MHz weighted #453/#465 (seeds 6..11, SRAM_070)",
            weighted_runs(),
        ),
        (
            "10 MHz guarded #474 (seeds 12..14, SRAM_070)",
            guarded_runs(),
        ),
    ] {
        let st = eval_stored(&runs, &ms::SRAM_070);
        summarize(name, &runs, &st);
    }
    let st_d = eval_stored(&guarded_runs(), &ms::READING_D[0]);
    summarize(
        "10 MHz guarded #474 (seeds 12..14, READING_D[0])",
        &guarded_runs(),
        &st_d,
    );

    for (pick, dev) in [(0, ms::SRAM_070), (1, ms::SRAM_060)] {
        let cx = Ctx::new(&asap7::tools_dir(), COSIM.as_ref(), pick).unwrap();
        let cases = [
            (CASES[2], READING_ERROR),
            (CASES[2], -READING_ERROR),
            (CASES[1], READING_ERROR),
            (CASES[1], -READING_ERROR),
            (CASES[0], READING_ERROR),
        ];
        for (h_label, hold) in [
            ("unheld", Schedule::None),
            ("guarded", Schedule::Guarded(GUARDED, WEIGHTS)),
        ] {
            let mut maxs = Vec::new();
            let mut p99s = Vec::new();
            let mut ph = [0.0f64; 4];
            for (c, e) in cases {
                let l = law(e);
                for k in 0..15 {
                    let cy = model::run(
                        &cx.design,
                        cx.stage.tau,
                        &c,
                        (&LOOP, &l, &hold),
                        (6144, seed(&c, &LOOP, &l, k)),
                    );
                    let s = share_stats(&cx.design, &cy, &dev, 1024);
                    maxs.push(s.max_share);
                    p99s.push(s.p99_share);
                    for (pm, &v) in ph.iter_mut().zip(&s.per_h_max) {
                        *pm = pm.max(v);
                    }
                }
            }
            maxs.sort_by(f64::total_cmp);
            p99s.sort_by(f64::total_cmp);
            eprintln!(
                "### [model] {} {h_label} (5x15=75 runs): max_share med={:.4} p90={:.4} max={:.4}; p99 max={:.4}; per_h=[{:.3},{:.3},{:.3},{:.3}]",
                cx.design.pick.name,
                maxs[maxs.len() / 2],
                maxs[(maxs.len() * 9) / 10],
                *maxs.last().unwrap(),
                *p99s.last().unwrap(),
                ph[0],
                ph[1],
                ph[2],
                ph[3]
            );
        }
    }
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (continuous joint worst(share) on SRAM_070/060)"]
fn goal1_joint_curve_sparse() {
    let tools = asap7::tools_dir();
    let sram = recant_spice::bank_step::pick_bench(&tools, Path::new(COSIM)).unwrap();
    let fine = Step::trap(3200);
    let pats: Vec<(u8, u8)> = vec![
        (0, 0),
        (15, 15),
        (3, 9),
        (3, 15),
        (0, 15),
        (15, 0),
        (5, 10),
        (10, 5),
        (3, 8),
        (3, 11),
        (12, 9),
        (1, 9),
        (2, 9),
        (7, 9),
        (0, 9),
        (15, 9),
    ];
    for (label, vdd, ramp) in [
        ("10 MHz SRAM 0.70 V", 0.70, RAMPS[0]),
        ("1 MHz SRAM 0.60 V", 0.60, RAMPS[1]),
    ] {
        let dev = ms::of(asap7::Flavor::Sram, vdd).unwrap();
        eprintln!("### {label} continuous worst(share) over 16 sign patterns at tick/3200:");
        for share in [0.10, 0.15, 0.17, 0.18, 0.19, 0.20, 0.22] {
            let mut jobs = vec![
                (ramp, None),
                (ramp, Some(Error::None)),
                (ramp, Some(Error::Phase(3, 2.0))),
            ];
            for &(pf, af) in &pats {
                jobs.push((
                    ramp,
                    Some(Error::Joint {
                        set: dev.set,
                        phase: share,
                        amp: share,
                        pflip: pf,
                        aflip: af,
                    }),
                ));
            }
            let res =
                sm::measure(&sram, (vdd, true), Path::new(MARGIN_STORE), &jobs, fine).unwrap();
            let pts = sm::points(&res);
            let two = ms::rise_of(&pts, ramp, Error::Phase(3, 2.0)).unwrap();
            let (w, pat) = pats
                .iter()
                .map(|&(pf, af)| {
                    let e = Error::Joint {
                        set: dev.set,
                        phase: share,
                        amp: share,
                        pflip: pf,
                        aflip: af,
                    };
                    (ms::rise_of(&pts, ramp, e).unwrap() / two, (pf, af))
                })
                .max_by(|a, b| a.0.total_cmp(&b.0))
                .unwrap();
            eprintln!(
                "  share {share:.2}: worst {w:.4}× ({:+.4} pt), even_rem = {:+.4}×, pat={pat:?}",
                100.0 * w * two,
                1.0 - w
            );
        }
    }
}
