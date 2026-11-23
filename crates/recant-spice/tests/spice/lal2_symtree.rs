//! Issue #752, Gate 1 of Criterion 3: the shared-tree symmetric gates
//! ([`recant_spice::lal2_symtree`], `SymTree`) against the plain slice and
//! #370's dummies (`Dummy370`) on the ideal-clock block of the bank's
//! target wave at `10 MHz SRAM 0.70 V`, and #752's channel-0 guard on #524's
//! envelope-model runs. Run on the SPICE host with
//! `cargo test --release -p recant-spice --test spice lal2_symtree -- --ignored --nocapture`.
//!
//! The ngspice runs are stored under `RECANT_SYMTREE_STORE` (default
//! [`STORE`]), keyed by the deck at its condition
//! ([`bank_cosim_jobs::cond_deck`]), so a second read replays every analysis
//! without ngspice. With `RECANT_SYMTREE_OUT` set to a directory, the
//! summaries and the per-cycle harmonic currents `I_k(cycle)` of every rail
//! are written there as TSV for the Gate 0 replay.
//!
//! **Definitions.** Per rail `φ` and harmonic `k = 0 ..= 9`, `I_k(c)` is the
//! complex harmonic current of cycle `c` ([`bc::block_cycles`]);
//! `sd1(φ, k)` is the RMS distance of `I_k(c)` from its mean over the
//! cycles and `sd16(φ, k)` the same over the means of consecutive
//! 16-cycle windows. `α(φ, k) = sd16_plain / sd16_mode`. `C_blk[φ]` is the
//! mean per-cycle load ([`per_cycle_c`]) and `C_T` their sum; `E_slice` is
//! the net energy per cycle from the eight rails (delivered − recovered) and
//! `D_slice` the delivered energy per cycle; `tap balance` is
//! `(rail sources − unit and load taps) / rail sources` over the window.

use recant_spice::asap7;
use recant_spice::bank::{Cx, ORDER};
use recant_spice::bank_cosim::{self as bc, BlockCycle, Pattern};
use recant_spice::bank_cosim_jobs::{self as jobs, Ctx};
use recant_spice::bank_cosim_run::per_cycle_c;
use recant_spice::bank_cosim_wire as wire;
use recant_spice::clocks::TICKS;
use recant_spice::lal2_chain_jobs::wiring;
use recant_spice::lal2_chain_run::{self as cr, Outcome};
use recant_spice::lal2_prefix as px;
use recant_spice::lal2_wire::Quantile;
use recant_spice::s2lal_checks;
use recant_spice::s2lal_tran::{NGSPICE_THREADS, Run, steered_threads};
use recant_spice::vdd_flavor::{CHAIN_CONDS, Cond};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The default run store.
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/symtree-752");

/// Measured waves of the A/B balance runs.
const WAVES: usize = 256;

/// Measured waves of the corner runs.
const CORNER_WAVES: usize = 16;

/// The window of `sd16`, cycles.
const WINDOW: usize = 16;

/// The cells of a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Plain,
    SymTree,
    Dummy370,
}

impl Mode {
    const ALL: [Mode; 3] = [Mode::Plain, Mode::SymTree, Mode::Dummy370];

    fn name(self) -> &'static str {
        match self {
            Mode::Plain => "plain",
            Mode::SymTree => "symtree",
            Mode::Dummy370 => "dummy370",
        }
    }
}

/// One measured block run.
struct Measured {
    outcome: Outcome,
    fets: usize,
    /// Per rail (phase order), per cycle from cycle 1.
    rails: Vec<Vec<BlockCycle>>,
}

fn store() -> PathBuf {
    std::env::var_os("RECANT_SYMTREE_STORE").map_or_else(|| PathBuf::from(STORE), PathBuf::from)
}

fn out_dir() -> Option<PathBuf> {
    std::env::var_os("RECANT_SYMTREE_OUT").map(PathBuf::from)
}

fn workers() -> usize {
    std::env::var("RECANT_SYMTREE_WORKERS")
        .ok()
        .and_then(|x| x.parse().ok())
        .unwrap_or(3)
}

/// The `10 MHz SRAM 0.70 V` context at `cond` on the wire `q`.
fn ctx(cond: Cond, q: Quantile) -> Ctx {
    let mut cx = Ctx::new_at(&asap7::tools_dir(), &store(), 0, cond).expect("the bench");
    cx.wiring = wiring(q).expect("the wire");
    cx
}

/// `Pattern::Random` over `waves` measured waves and one after, the cells of
/// `mode`, on the ideal target wave of `cx`: the stored run or a new one.
fn measure(cx: &Ctx, mode: Mode, waves: usize) -> Result<Measured, String> {
    let t = &cx.timing;
    let mut chain = px::chain(&Pattern::Random.waves(waves + 1));
    chain.symtree = mode == Mode::SymTree;
    chain.balanced = mode == Mode::Dummy370;
    chain.check()?;
    let (b, pair) = (&cx.bench, &cx.bench.setup.pair);
    let body = jobs::block_body((&chain, pair, Some(&cx.wiring)), (t, None), None);
    let key = wire::key(
        "symtree752",
        mode.name(),
        &jobs::cond_deck(b.tools(), cx.cond, &body)?,
    );
    let dir = store();
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join(format!("{key}.bin"));
    let names = cr::unit_names(&chain);
    let built = chain.build(pair, Some(&cx.wiring));
    let (outcome, tab) = match wire::load(&path, &names) {
        Some(x) => x,
        None => {
            let n = chain.waves();
            let v = cr::vectors(&chain, t, &built.taps);
            let title = format!("issue 752 block, {}", mode.name());
            let r = Run {
                title: &title,
                temp: b.setup.temp,
                vdd: t.vdd,
                tstop: n as f64 * t.cycle(),
                tmax: jobs::block_tmax(t, None),
                saved: Some(&[]),
            };
            let tab = steered_threads(b.tools(), &r, NGSPICE_THREADS, &body, ("", ""), &v)?.0;
            s2lal_checks::rails(&tab, t, n)?;
            let o = cr::check(&tab, t, &chain, &built)?;
            let cols: Vec<String> = std::iter::once("time".to_string())
                .chain((0..TICKS).flat_map(|p| [format!("v(ph{p})"), format!("i(vph{p})")]))
                .collect();
            wire::save(&path, &wire::encode(&o, &tab, &cols)?)?;
            (o, tab)
        }
    };
    let rails = (0..TICKS)
        .map(|ph| bc::block_cycles(&tab, t, ph, waves + 1))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Measured {
        outcome,
        fets: built.netlist.transistors(),
        rails,
    })
}

/// Run `jobs` on [`workers`] threads, results in order.
fn par<T: Send, F: Fn() -> T + Sync>(jobs: &[F]) -> Vec<T> {
    let next = AtomicUsize::new(0);
    let out: Mutex<Vec<(usize, T)>> = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..workers().max(1) {
            s.spawn(recant_meter::carry(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(j) = jobs.get(i) else {
                        break;
                    };
                    let r = j();
                    out.lock().unwrap().push((i, r));
                }
            }));
        }
    });
    let mut v = out.into_inner().unwrap();
    v.sort_by_key(|x| x.0);
    v.into_iter().map(|x| x.1).collect()
}

/// The RMS distance of `x` from its mean.
fn spread(x: &[Cx]) -> f64 {
    let n = x.len() as f64;
    let m = x.iter().fold(Cx::default(), |a, y| a + *y).scale(1.0 / n);
    (x.iter().map(|y| (*y - m).abs().powi(2)).sum::<f64>() / n).sqrt()
}

/// `(sd1, sd16)` of harmonic `k` of the cycles `c` (see the module notes).
fn sd(c: &[BlockCycle], k: usize) -> (f64, f64) {
    let x: Vec<Cx> = c.iter().map(|y| y.i[k]).collect();
    let means: Vec<Cx> = x
        .as_chunks::<WINDOW>()
        .0
        .iter()
        .map(|w| {
            w.iter()
                .fold(Cx::default(), |a, y| a + *y)
                .scale(1.0 / WINDOW as f64)
        })
        .collect();
    (
        spread(&x),
        if means.len() > 1 { spread(&means) } else { 0.0 },
    )
}

/// `C_blk` per rail, `C_T`, `E_slice`, `D_slice` and the tap balance.
fn loads(cx: &Ctx, m: &Measured) -> (Vec<f64>, f64, f64, f64, f64) {
    let c: Vec<f64> = m
        .rails
        .iter()
        .map(|r| {
            let v = per_cycle_c(&cx.design, r);
            v.iter().sum::<f64>() / v.len() as f64
        })
        .collect();
    let per = |f: &dyn Fn(&BlockCycle) -> f64| -> f64 {
        m.rails
            .iter()
            .map(|r| r.iter().map(f).sum::<f64>() / r.len() as f64)
            .sum()
    };
    let e = per(&|x| x.delivered - x.recovered);
    let d = per(&|x| x.delivered);
    let o = &m.outcome;
    let src = (o.clocks + o.clamps + o.gated).net();
    let taps = o.units.iter().map(|u| u.1.energy).sum::<f64>() + o.loads;
    (c.clone(), c.iter().sum(), e, d, (src - taps) / src)
}

fn write(name: &str, text: &str) {
    if let Some(dir) = out_dir() {
        std::fs::create_dir_all(&dir).expect("the output directory");
        let p = dir.join(name);
        std::fs::write(&p, text).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        eprintln!("wrote {}", p.display());
    }
}

#[test]
fn sd16_follows_its_definition() {
    // by hand: I_1 alternates 1 and 3 every cycle over 32 cycles: per cycle
    // RMS 1, both 16-cycle window means 2, so sd16 0; then a step at cycle
    // 16 (1 then 3): window means 1 and 3, sd16 1
    let c = |v: &dyn Fn(usize) -> f64| -> Vec<BlockCycle> {
        (0..32)
            .map(|i| BlockCycle {
                i: vec![Cx::default(), Cx::new(v(i), 0.0)],
                delivered: 0.0,
                recovered: 0.0,
            })
            .collect()
    };
    let alt = c(&|i| if i % 2 == 0 { 1.0 } else { 3.0 });
    assert_eq!(sd(&alt, 1), (1.0, 0.0));
    let step = c(&|i| if i < 16 { 1.0 } else { 3.0 });
    assert_eq!(sd(&step, 1), (1.0, 1.0));
    assert_eq!(sd(&step, 0), (0.0, 0.0));
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools: 256-wave ideal-clock block runs (plain, SymTree, #370)"]
fn gate1_symtree_256w_ab_balance() {
    let cx = ctx(Cond::TYPICAL, Quantile::Median);
    let runs: Vec<Box<dyn Fn() -> Result<Measured, String> + Sync>> = Mode::ALL
        .iter()
        .map(|&m| {
            let cx = &cx;
            Box::new(move || measure(cx, m, WAVES)) as Box<dyn Fn() -> _ + Sync>
        })
        .collect();
    let got: Vec<Measured> = par(&runs)
        .into_iter()
        .map(|r| r.expect("a block run"))
        .collect();
    let mut summary =
        String::from("mode\tfets\tfunctional\tused\ttap_balance\tC_T\tE_slice\tD_slice");
    summary += &(0..TICKS)
        .map(|p| format!("\tC_blk{p}"))
        .collect::<String>();
    summary += "\n";
    let mut sds = String::from("mode\tph\tk\tsd1\tsd16\talpha16\n");
    let mut traces = String::from("mode\tph\tcycle\tk\tre\tim\n");
    eprintln!(
        "=== #752 Gate 1: {WAVES}-wave Random, 10 MHz SRAM 0.70 V, TT 25 °C, median wire ==="
    );
    let ct_plain = loads(&cx, &got[0]).1;
    for (mode, m) in Mode::ALL.iter().zip(&got) {
        let (c, ct, e, d, bal) = loads(&cx, m);
        let o = &m.outcome;
        eprintln!(
            "{:9} fets={:5} functional={} used={:.3} tap_balance={bal:+.2e} C_T={:.4e} F ({:+.2}% vs plain) E_slice={e:.4e} J D_slice={d:.4e} J",
            mode.name(),
            m.fets,
            o.functional(),
            o.used(),
            ct,
            100.0 * (ct / ct_plain - 1.0)
        );
        summary += &format!(
            "{}\t{}\t{}\t{:.6}\t{bal:.6e}\t{ct:.6e}\t{e:.6e}\t{d:.6e}",
            mode.name(),
            m.fets,
            o.functional(),
            o.used()
        );
        summary += &c.iter().map(|x| format!("\t{x:.6e}")).collect::<String>();
        summary += "\n";
        for ph in 0..TICKS {
            let row: Vec<String> = (0..=ORDER)
                .map(|k| {
                    let (s1, s16) = sd(&m.rails[ph], k);
                    let p16 = sd(&got[0].rails[ph], k).1;
                    let alpha = p16 / s16;
                    sds += &format!(
                        "{}\t{ph}\t{k}\t{s1:.6e}\t{s16:.6e}\t{alpha:.6}\n",
                        mode.name()
                    );
                    format!("k{k}:{s16:.2e}/{s1:.2e}/α{alpha:.2}")
                })
                .collect();
            eprintln!("  φ{ph} sd16/sd1/α: {}", row.join(" "));
            for (cy, y) in m.rails[ph].iter().enumerate() {
                for (k, i) in y.i.iter().enumerate() {
                    traces += &format!(
                        "{}\t{ph}\t{}\t{k}\t{:.9e}\t{:.9e}\n",
                        mode.name(),
                        cy + 1,
                        i.re,
                        i.im
                    );
                }
            }
        }
    }
    write("gate1_summary.tsv", &summary);
    write("gate1_sd16.tsv", &sds);
    write("gate1_ik_traces.tsv", &traces);
    assert_eq!(
        got.iter().map(|m| m.fets).collect::<Vec<_>>()[..],
        [626, 556, 1092],
        "the slices' devices (stage loads included)"
    );
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools: plain and SymTree block runs at four corners and two wires"]
fn gate1_symtree_four_corners() {
    let mut conds = CHAIN_CONDS.to_vec();
    conds.push(Cond {
        corner: "SS",
        temp: 125.0,
    });
    let cases: Vec<(Cond, Quantile)> = conds
        .iter()
        .flat_map(|&c| Quantile::ALL.map(|q| (c, q)))
        .collect();
    let cxs: Vec<Ctx> = cases.iter().map(|&(c, q)| ctx(c, q)).collect();
    let runs: Vec<Box<dyn Fn() -> Result<Measured, String> + Sync>> = cxs
        .iter()
        .flat_map(|cx| {
            [Mode::Plain, Mode::SymTree].map(|m| {
                Box::new(move || measure(cx, m, CORNER_WAVES)) as Box<dyn Fn() -> _ + Sync>
            })
        })
        .collect();
    let got = par(&runs);
    let mut text = String::from("corner\ttemp\twire\tmode\tfunctional\tused\tE_slice\tD_slice\n");
    let mut fails = Vec::new();
    eprintln!("=== #752 Gate 1: corners, {CORNER_WAVES}-wave Random, 10 MHz SRAM 0.70 V ===");
    for (i, ((c, q), cx)) in cases.iter().zip(&cxs).enumerate() {
        let res = [&got[2 * i], &got[2 * i + 1]];
        let mut ok = [false; 2];
        for (j, (mode, r)) in [Mode::Plain, Mode::SymTree].iter().zip(res).enumerate() {
            let tag = format!(
                "{} {:+} °C {:6} {:7}",
                c.corner,
                c.temp,
                q.name(),
                mode.name()
            );
            match r {
                Ok(m) => {
                    let (_, _, e, d, _) = loads(cx, m);
                    let o = &m.outcome;
                    ok[j] = o.functional() && o.used() <= 1.0;
                    eprintln!(
                        "{tag}: functional={} used={:.3} E_slice={e:.4e} J D_slice={d:.4e} J",
                        o.functional(),
                        o.used()
                    );
                    text += &format!(
                        "{}\t{}\t{}\t{}\t{}\t{:.6}\t{e:.6e}\t{d:.6e}\n",
                        c.corner,
                        c.temp,
                        q.name(),
                        mode.name(),
                        o.functional(),
                        o.used()
                    );
                }
                Err(e) => eprintln!("{tag}: run failed: {e}"),
            }
        }
        if let (Ok(p), Ok(s)) = (res[0].as_ref(), res[1].as_ref()) {
            eprintln!(
                "  Δused (symtree − plain) = {:+.3}",
                s.outcome.used() - p.outcome.used()
            );
        }
        if ok[0] && !ok[1] {
            fails.push(format!("{} {} °C {}", c.corner, c.temp, q.name()));
        }
    }
    write("gate1_corners.tsv", &text);
    assert!(
        fails.is_empty(),
        "SymTree fails where plain passes: {fails:?}"
    );
}

/// #524's model seed of `set`, case `name`, seed `k` (as
/// `bank_relock_pick.rs`).
fn model_seed(set: &str, name: &str, k: usize) -> u64 {
    format!("{set} {name} {k}")
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
        })
}

/// #752 / A5: `GuardedDc` on #524's 150 envelope-model runs (5 model seed
/// sets × 5 cases × 6 seeds, 6144 cycles) at `10 MHz SRAM 0.70 V`. The
/// envelope model's mean carries no data current, so these runs check only
/// that the channel-0 guard leaves the odd harmonics' hold as good as
/// #524's frozen bar (`145/150` within `0.15`, `longest <= 100`); the DC
/// excursion it is for is checked on the Gate 0 replay of the measured
/// currents.
#[test]
#[ignore = "needs the ASAP7 SPICE tools: the bench store gives the design; 150 envelope-model runs"]
fn gate1_guarded_dc_model_150() {
    use recant_spice::bank_margins as ms;
    use recant_spice::bank_relock::{Law, READING_ERROR, tail};
    use recant_spice::bank_relock_model as model;
    use recant_spice::bank_settle::{DC_HOLD_SCALE, GUARDED_070, Schedule, WEIGHTS_070};
    use recant_spice::bank_slow::{SLOW, Slow};
    use recant_spice::bank_slow_run::CASES;
    const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");
    let slow = Slow {
        m: 32,
        step: 0.05,
        p: 1.5,
        ..SLOW
    };
    let cases = [
        (CASES[2], READING_ERROR),
        (CASES[2], -READING_ERROR),
        (CASES[1], READING_ERROR),
        (CASES[1], -READING_ERROR),
        (CASES[0], READING_ERROR),
    ];
    let sets = [
        "model426",
        "model453",
        "holdout3",
        "holdout465",
        "holdout474",
    ];
    let cx = Ctx::new(&asap7::tools_dir(), COSIM.as_ref(), 0).expect("the bench");
    let (d, tau) = (&cx.design, cx.stage.tau);
    let sched = Schedule::GuardedDc(GUARDED_070, WEIGHTS_070, DC_HOLD_SCALE);
    let runs: Vec<Box<dyn Fn() -> (usize, usize) + Sync>> = sets
        .iter()
        .flat_map(|set| {
            cases
                .iter()
                .flat_map(move |&(c, e)| (0..6).map(move |k| (*set, c, e, k)))
        })
        .map(|(set, c, e, k)| {
            Box::new(move || {
                let law = Law {
                    scaled: true,
                    ff: Some(e),
                    turn: true,
                    env: true,
                };
                let cy = model::run(
                    d,
                    tau,
                    &c,
                    (&slow, &law, &sched),
                    (6144, model_seed(set, c.name, k)),
                );
                let t = tail(d, &cy, slow.m, &ms::SRAM_070);
                (t.within, t.longest)
            }) as Box<dyn Fn() -> _ + Sync>
        })
        .collect();
    let got = par(&runs);
    let within = got.iter().filter(|x| x.0 == 1024).count();
    let longest = got.iter().map(|x| x.1).max().unwrap_or(0);
    eprintln!("#752 GuardedDc [model] 150 runs: within_0.15={within}/150 longest={longest}");
    assert_eq!(got.len(), 150);
    assert!(
        within >= 145 && longest <= 100,
        "within {within}, longest {longest}"
    );
}
