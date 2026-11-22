//! The even budget on every rail at both picks, on the picks' own device
//! (issue #506, item 1; src/bank_margins.rs). The vectors are the current
//! design's stored trap-deck runs: at `10 MHz`, #486's 6 switched-`C_L`
//! cases on all 8 rails (`DEFAULT_BANK`; its trimmed cases are the trap
//! trim); at `1 MHz`, #494's 4 sets (`CORNER_SAFE_BANK`). Each set goes on
//! #269's `LVT 0.70 V` bench (stored: the claims as made) and on the pick's
//! own `SRAM` bench (`SRAM 0.70 V` at `10 MHz`, `SRAM 0.60 V` at `1 MHz`),
//! each rail alone (`Error::Even`) and each rotation of the 3-clock vectors
//! (`Error::Evens`), in units of that bench's 3rd-harmonic `2°` cost,
//! against that device's even budget. Run with
//! `cargo test --release -p recant-spice --test bank_margin_rails -- --ignored --nocapture`.

use recant_spice::asap7::{self, Flavor};
use recant_spice::bank_card_key::{KEPT, model_text};
use recant_spice::bank_cosim_jobs::Ctx;
use recant_spice::bank_margin::{self as bm, Error, Point, RAMPS};
use recant_spice::bank_margins::{self as ms, Device};
use recant_spice::bank_one_mhz as om;
use recant_spice::bank_trap_cap::{
    self as tc, BIAS_12_PCT, CONTACT_OHM_FIN, CapTrim, DEFAULT_BANK, PREBIAS_PPM,
};
use recant_spice::bank_trap_cap_run::{self as tcr, CapTrapped};
use recant_spice::bank_trap_corners::{self as tco, CORNER_SAFE_BANK, TrappedEnv};
use recant_spice::bank_trap_g as tg;
use recant_spice::bank_trap_rails::Steady;
use recant_spice::bank_trap_run as tr;
use recant_spice::clocks::TICKS;
use recant_spice::harmonic::Even;
use recant_spice::lal2::Family;
use recant_spice::lal2_chain_jobs::fingerprint;
use recant_spice::lal2_sweep::{FLAVOR, VDD};
use recant_spice::s2lal_sweep::Bench;
use recant_spice::vdd_flavor::Cond;

const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");
const MARGIN: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-margin");
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-trap");
/// ngspice runs at once.
const WORKERS: usize = 2;

/// #486's 6 cases (`tests/bank_trap_cap_rails.rs`): label, drift (ppm),
/// reading error, bias, pre-bias (ppm), source orders off `φ2`.
const CASES8: [(&str, f64, f64, f64, f64, u64); 6] = [
    ("0 ppm, bypass", 0.0, 0.0, 0.0, 0.0, 3),
    (
        "-286 ppm, err +25%, bias +12%",
        -286.0,
        0.25,
        BIAS_12_PCT,
        0.0,
        3,
    ),
    (
        "-286 ppm, err -25%, bias +12%",
        -286.0,
        -0.25,
        BIAS_12_PCT,
        0.0,
        3,
    ),
    ("0 ppm, prebias 500 ppm", 0.0, 0.0, 0.0, PREBIAS_PPM, 1),
    (
        "+286 ppm, prebias 500 ppm, err -25%",
        286.0,
        -0.25,
        0.0,
        PREBIAS_PPM,
        1,
    ),
    (
        "+286 ppm, prebias 500 ppm, err +25%, bias +12%",
        286.0,
        0.25,
        BIAS_12_PCT,
        PREBIAS_PPM,
        1,
    ),
];

/// One named 8-rail vector set.
type Set = (String, [Even; TICKS]);

/// #486's sets at `10 MHz`: per case, the steady means and the worst
/// `k = 2` cycles (the largest over the source orders per rail).
fn ten_mhz_sets(tools: &std::path::Path) -> Vec<Set> {
    let plain = Ctx::new(tools, COSIM.as_ref(), 0).unwrap();
    let b = &plain.bench;
    let vdd = plain.design.pick.vdd;
    let sw = tc::measure_switch(
        b.tools(),
        &b.setup.pair.nmos,
        CONTACT_OHM_FIN,
        vdd,
        b.setup.temp,
        Some(STORE.as_ref()),
    )
    .unwrap();
    let e = TrappedEnv::build(&plain, COSIM.as_ref(), om::CM, sw, &DEFAULT_BANK, false).unwrap();
    let mut out = Vec::new();
    for &(label, ppm, err, bias, pre, n_other) in &CASES8 {
        let st: Vec<Vec<Steady>> = (0..TICKS)
            .map(|ph| {
                let ns = if ph == 2 { 3 } else { n_other };
                (0..ns)
                    .map(|s| {
                        let r = CapTrapped {
                            tools: b.tools(),
                            nmos: &b.setup.pair.nmos,
                            sw: &e.sw,
                            temp: b.setup.temp,
                            design: &e.trapped,
                            timing: &plain.timing,
                            ph,
                            split: &e.reduced[ph],
                            source: &e.sources[ph],
                            bank: &DEFAULT_BANK,
                            trim: CapTrim::new(err, bias, pre),
                        };
                        let seq = tr::order(e.sources[ph].len(), om::CYCLES, om::SEED_BASE + s);
                        let cy = tcr::run(&r, Cond::TYPICAL, ppm, &seq, STORE.as_ref()).unwrap();
                        assert_eq!(cy.len(), om::CYCLES);
                        om::steady_of(&cy)
                    })
                    .collect()
            })
            .collect();
        out.push((format!("{label}, mean"), om::vectors(&st, false, vdd)));
        out.push((format!("{label}, worst k=2"), om::vectors(&st, true, vdd)));
    }
    out
}

/// #494's 4 sets at `1 MHz` (`tests/bank_trap_one_mhz_rails.rs`).
fn one_mhz_sets(tools: &std::path::Path) -> Vec<Set> {
    let plain = Ctx::new(tools, COSIM.as_ref(), 1).unwrap();
    let b = &plain.bench;
    let vdd = plain.design.pick.vdd;
    let sw = tco::measure_corner_switch(
        b.tools(),
        &b.setup.pair.nmos,
        CONTACT_OHM_FIN,
        vdd,
        25.0,
        Some(STORE.as_ref()),
    )
    .unwrap()
    .sw;
    let e =
        TrappedEnv::build(&plain, COSIM.as_ref(), om::CM, sw, &CORNER_SAFE_BANK, false).unwrap();
    let mut out = Vec::new();
    for (ci, (name, _, _)) in om::cases().iter().enumerate() {
        let st: Vec<Vec<Steady>> = (0..TICKS)
            .map(|p| {
                (0..om::seeds(p))
                    .map(|s| om::steady_of(&om::cap_run(&e, (ci, p, s), STORE.as_ref()).unwrap()))
                    .collect()
            })
            .collect();
        for w in [false, true] {
            let kind = if w { "worst k=2" } else { "mean" };
            out.push((format!("{name}, {kind}"), om::vectors(&st, w, vdd)));
        }
    }
    out
}

/// The sets' bench runs and the 3 references at `ramp` on bench `b`.
fn price(b: &Bench, on: (Flavor, f64), ramp: f64, sets: &[Set]) -> Vec<Point> {
    let mut jobs = vec![
        (ramp, None),
        (ramp, Some(Error::None)),
        (ramp, Some(Error::Phase(3, 2.0))),
    ];
    for (_, es) in sets {
        for j in tg::bench_jobs(ramp, es) {
            if !jobs.contains(&j) {
                jobs.push(j);
            }
        }
    }
    jobs.chunks(WORKERS)
        .flat_map(|ch| bm::measure_on(b, on, MARGIN.as_ref(), ch).unwrap())
        .collect()
}

/// Per set, the worst single-rail and worst rotated 3-clock rise, × the
/// bench's `2°` cost.
fn budgets(pts: &[Point], ramp: f64, sets: &[Set]) -> Vec<[f64; 2]> {
    let two = bm::rise(pts, ramp, Error::Phase(3, 2.0)).unwrap();
    sets.iter()
        .map(|(_, es)| {
            let r = tg::rises(pts, ramp, es).unwrap();
            [
                tg::worst_budget(&r[0], two).1,
                tg::worst_budget(&r[1], two).1,
            ]
        })
        .collect()
}

/// The table of one pick: per set, `LVT` and `SRAM`, each against its
/// own device's budget; returns the `SRAM` sets over it.
fn table(
    label: &str,
    sets: &[Set],
    lvt: &[[f64; 2]],
    sram: &[[f64; 2]],
    dev: &Device,
) -> Vec<String> {
    eprintln!(
        "### {label}: worst rail × the bench's own 2° cost; budget LVT {:.3}×, SRAM {:.3}×",
        recant_spice::steady_lvt::END_EFFECT_LVT.even,
        dev.even
    );
    eprintln!("| set | LVT 0.70 V single / Evens | within? | SRAM single / Evens | within? |");
    eprintln!("|---|---|---|---|---|");
    let mut over = Vec::new();
    for (((name, _), l), s) in sets.iter().zip(lvt).zip(sram) {
        let lin = l
            .iter()
            .all(|x| *x <= recant_spice::steady_lvt::END_EFFECT_LVT.even);
        let sin = s.iter().all(|x| *x <= dev.even);
        eprintln!(
            "| {name} | {:+.3}× / {:+.3}× | {lin} | {:+.3}× / {:+.3}× | {sin} |",
            l[0], l[1], s[0], s[1]
        );
        if !sin {
            over.push(name.clone());
        }
    }
    over
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_even_budget_on_every_rail_at_both_picks() {
    let tools = asap7::tools_dir();
    let lvt = Bench::load(&tools, FLAVOR).unwrap().of_family(Family::Lal2);
    let sram = Ctx::new(&tools, COSIM.as_ref(), 0).unwrap().bench;
    assert_eq!(fingerprint(&model_text(sram.tools()).unwrap()), KEPT[0].1);
    let mut worst = Vec::new();
    let mut cs = Vec::new();
    let mut ds = Vec::new();
    for (pick, sets, vdd) in [
        (0, ten_mhz_sets(&tools), 0.70),
        (1, one_mhz_sets(&tools), 0.60),
    ] {
        let ramp = RAMPS[pick];
        let dev = &ms::END_EFFECT[pick];
        let lp = price(&lvt, (FLAVOR, VDD), ramp, &sets);
        let anchor = bm::rise(&lp, ramp, Error::Phase(3, 2.0)).unwrap();
        let l = budgets(&lp, ramp, &sets);
        let sp = price(&sram, (Flavor::Sram, vdd), ramp, &sets);
        let two = bm::rise(&sp, ramp, Error::Phase(3, 2.0)).unwrap();
        let s = budgets(&sp, ramp, &sets);
        let label = format!("{} MHz pick, SRAM {vdd:.2} V", [10, 1][pick]);
        let over = table(&label, &sets, &l, &s, dev);
        let max = |v: &[[f64; 2]], i: usize| v.iter().map(|x| x[i]).fold(f64::MIN, f64::max);
        eprintln!(
            "  largest: LVT single {:+.3}× Evens {:+.3}×; SRAM single {:+.3}× Evens {:+.3}×; SRAM sets over the budget: {}/{} {over:?}",
            max(&l, 0),
            max(&l, 1),
            max(&s, 0),
            max(&s, 1),
            over.len(),
            sets.len()
        );
        eprintln!(
            "  the SRAM bench's largest even cost: {:.5} of D (its 2° cost {two:.5}); the budget {:.5} of D",
            max(&s, 0).max(max(&s, 1)) * two,
            dev.even * two
        );
        // reading (c): the same cost in units of #269's LVT 2° rise, against
        // the (c) even budget (issue #506's review)
        let c = max(&s, 0).max(max(&s, 1)) * two / anchor;
        let cdev = &recant_spice::steady_margins::END_EFFECT_C[pick];
        eprintln!(
            "  reading (c): the largest even cost {c:.4}× the LVT anchor; budget (c) {:.3}×; within {}",
            cdev.even,
            c <= cdev.even
        );
        cs.push(c);
        // reading (d) (issue #510): the absolute budget A = 0.34 × the LVT
        // anchor, a fraction of D; the largest even cost over A
        let dd = c / recant_spice::steady_lvt::END_EFFECT_LVT.even;
        eprintln!(
            "  reading (d): the largest even cost {:.5} of D = {dd:.4}× A ({:.5} of D); within {}",
            c * anchor,
            recant_spice::steady_lvt::END_EFFECT_LVT.even * anchor,
            dd <= 1.0
        );
        ds.push(dd);
        worst.push([
            max(&l, 0),
            max(&l, 1),
            max(&s, 0),
            max(&s, 1),
            over.len() as f64,
        ]);
    }
    // the claims as made: every set within #383's 0.34× on #269's bench
    // (#486: Evens up to +0.330× at 10 MHz; #494: +0.250× at 1 MHz)
    let near = |a: f64, b: f64| (a - b).abs() < 5e-4;
    assert!(
        worst.iter().all(|w| w[0] <= 0.34 && w[1] <= 0.34),
        "{worst:?}"
    );
    assert!(
        near(worst[0][1], 0.3297) && near(worst[1][1], 0.2500),
        "{worst:?}"
    );
    // issue #506: on the picks' own devices every set is over its budget
    // (10 MHz 0.392×: 12 of 12, up to +5.964×; 1 MHz 0.098×: 4 of 4, up
    // to +1.379×, #502's figure)
    assert_eq!((worst[0][4], worst[1][4]), (12.0, 4.0), "{worst:?}");
    assert!(
        near(worst[0][3], 5.9636) && near(worst[1][3], 1.3788),
        "{worst:?}"
    );
    // reading (c): every set within its budget (10 MHz 0.0829× of 0.668×,
    // 1 MHz 0.0152× of 0.854×)
    assert!(near(cs[0], 0.0829) && near(cs[1], 0.0152), "{cs:?}");
    assert!(
        cs.iter()
            .zip(&recant_spice::steady_margins::END_EFFECT_C)
            .all(|(c, d)| *c <= d.even)
    );
    // reading (d): every set within A (10 MHz 0.2437×, 1 MHz 0.0447×)
    assert!(near(ds[0], 0.2437) && near(ds[1], 0.0447), "{ds:?}");
    assert!(ds.iter().all(|d| *d <= 1.0));
}

/// Issue #517: the same sets priced on the steady window at `tick/400`
/// (the worst job and the `2°` cost again at `tick/3200`)
/// ([`recant_spice::steady_margins`]) on the picks' own device, against
/// the steady even budget of the pick's device, and reading (d)'s `A` from
/// the steady `LVT` `2°` rise.
#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_even_budget_on_every_rail_on_steady_cycles() {
    use recant_spice::bank_step::Step;
    use recant_spice::steady_margins::{self as sm, points};
    let tools = asap7::tools_dir();
    let store = concat!(env!("CARGO_TARGET_TMPDIR"), "/steady-margins");
    let fine = Step::trap(3200);
    let lvt = Bench::load(&tools, FLAVOR).unwrap().of_family(Family::Lal2);
    let sram = Ctx::new(&tools, COSIM.as_ref(), 0).unwrap().bench;
    let mut fails = Vec::new();
    assert_eq!(fingerprint(&model_text(sram.tools()).unwrap()), KEPT[0].1);
    for (pick, sets, vdd) in [
        (0, ten_mhz_sets(&tools), 0.70),
        (1, one_mhz_sets(&tools), 0.60),
    ] {
        let ramp = RAMPS[pick];
        let refs = [
            (ramp, None),
            (ramp, Some(Error::None)),
            (ramp, Some(Error::Phase(3, 2.0))),
        ];
        let lp = points(&sm::measure(&lvt, (VDD, true), store.as_ref(), &refs, fine).unwrap());
        let anchor = bm::rise(&lp, ramp, Error::Phase(3, 2.0)).unwrap();
        let mut jobs = refs.to_vec();
        for (_, es) in &sets {
            for j in tg::bench_jobs(ramp, es) {
                if !jobs.contains(&j) {
                    jobs.push(j);
                }
            }
        }
        // every set at tick/400 (run notes, 00:22), the worst job and the
        // 2° cost again at tick/3200
        let code = Step::trap(400);
        let sp = points(&sm::measure(&sram, (vdd, false), store.as_ref(), &jobs, code).unwrap());
        let two = bm::rise(&sp, ramp, Error::Phase(3, 2.0)).unwrap();
        let s = budgets(&sp, ramp, &sets);
        let rise = |j: &(f64, Option<Error>)| bm::rise(&sp, ramp, j.1.unwrap()).unwrap();
        let worst = *jobs[3..]
            .iter()
            .max_by(|a, b| rise(a).total_cmp(&rise(b)))
            .unwrap();
        let mut fj = refs.to_vec();
        fj.push(worst);
        let fr = sm::measure(&sram, (vdd, true), store.as_ref(), &fj, fine).unwrap();
        assert!(
            fr.iter().all(|(_, s)| s.conserved(1e-6)),
            "a run does not conserve"
        );
        let fp = points(&fr);
        let fine_two = bm::rise(&fp, ramp, Error::Phase(3, 2.0)).unwrap();
        let fine_worst = bm::rise(&fp, ramp, worst.1.unwrap()).unwrap() / fine_two;
        eprintln!(
            "  the worst job at tick/3200: {fine_worst:+.4}× the 2° cost {:.4} pt (tick/400: {:+.4}×)",
            100.0 * fine_two,
            rise(&worst) / two
        );
        let dev = ms::of(Flavor::Sram, vdd).unwrap();
        let max = s.iter().flatten().fold(f64::MIN, |a, b| a.max(*b));
        let over = s.iter().filter(|x| x.iter().any(|v| *v > dev.even)).count();
        eprintln!(
            "### {} MHz pick, SRAM {vdd:.2} V, steady tick/400: 2° cost {:.4} pt; even budget {:.3}×",
            [10, 1][pick],
            100.0 * two,
            dev.even
        );
        for ((name, _), x) in sets.iter().zip(&s) {
            eprintln!("  {name}: single {:+.3}×, Evens {:+.3}×", x[0], x[1]);
        }
        let a = ms::ABSOLUTE_SHARE * anchor;
        let over_d = s.iter().filter(|x| x.iter().any(|v| v * two > a)).count();
        eprintln!(
            "  largest {max:+.4}× the own 2° cost; over the own budget: {over} of {}; reading (d): largest {:.4} pt of D = {:.4}× A (A = {} × {:.4} pt), over A: {over_d}",
            sets.len(),
            100.0 * max * two,
            max * two / a,
            ms::ABSOLUTE_SHARE,
            100.0 * anchor
        );
        // the record under the rule as written (A = 0.005 × the LVT rise)
        let a_aw = recant_spice::steady_lvt::AS_WRITTEN[0].even * anchor;
        let aw = (
            max * two / a_aw,
            s.iter()
                .filter(|x| x.iter().any(|v| v * two > a_aw))
                .count(),
        );
        let rec = recant_spice::steady_lvt::EVENS_AS_WRITTEN_D[pick];
        eprintln!(
            "  reading (d) as written: largest {:.4}× A, over A: {}",
            aw.0, aw.1
        );
        if (aw.0 - rec.0).abs() >= 5e-4 || aw.1 != rec.1 {
            fails.push(format!("as written {aw:?}"));
        }
        let want = recant_spice::steady_margins::EVENS[pick];
        let d = max * two / a;
        if !((fine_worst - want.0).abs() < 5e-4
            && over == want.1
            && (d - want.2).abs() < 5e-4
            && over_d == want.3)
        {
            fails.push(format!("{fine_worst} {over} {d} {over_d}"));
        }
    }
    assert!(fails.is_empty(), "{fails:?}");
}
