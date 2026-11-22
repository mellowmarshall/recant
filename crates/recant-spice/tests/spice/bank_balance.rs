//! Data-balanced cells under the bank (issue #370, item 2; the dummies:
//! [`recant_spice::lal2_chain::dummy`]) at the 10 MHz #290 pick, TT 25 °C,
//! SRAM devices, the median #17 wire: the block's per-cycle clock load on
//! every phase with and without the dummies, their cost in capacitance and
//! energy, and correlated random data on the 8-phase deck with the settled
//! open-loop drives. Run with
//! `cargo test --release -p recant-spice --test bank_balance -- --ignored --nocapture`.
//! The ngspice runs go through the bank co-simulation's run store
//! ([`STORE`]); every analysis runs again on read.

use recant_spice::asap7;
use recant_spice::bank::{Cx, Design};
use recant_spice::bank_cosim::{self as bc, CoCycle, Pattern};
use recant_spice::bank_cosim_jobs::{Block, Ctx, block_of};
use recant_spice::bank_cosim_run::per_cycle_c;
use recant_spice::bank_lock::{AMP_MARGIN, PHASE_MARGIN_DEG, WAVE_MARGIN};
use recant_spice::bank_margin as bm;
use recant_spice::bank_phases::{self as ph, Drivers, Eight};
use recant_spice::bank_slow::{SLOW, Slow};
use recant_spice::bank_slow_cost::{self as cost, COST};
use recant_spice::clocks::TICKS;
use recant_spice::lal2_prefix as px;
use recant_spice::ngspice_budget as budget;

/// The run store (shared with tests/bank_cosim.rs).
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");

/// Pattern waves of the 8-phase runs (the issue: 20 or more).
const WAVES: usize = 20;

/// The per-cycle load of phase `ph` over the patterns `ps` of `blocks`:
/// the random pattern's mean capacitance, and the spread `(max − min) /
/// mean` over the random cycles and over every cycle of `ps`.
fn spread(d: &Design, blocks: &[Block], ph: usize) -> (f64, f64, f64) {
    let c = |p: Pattern| per_cycle_c(d, &block_of(blocks, p).rails[ph]);
    let random = c(Pattern::Random);
    let mean = random.iter().sum::<f64>() / random.len() as f64;
    let range = |v: &[f64]| {
        let (lo, hi) = v
            .iter()
            .fold((f64::MAX, f64::MIN), |a, x| (a.0.min(*x), a.1.max(*x)));
        (hi - lo) / mean
    };
    let all: Vec<f64> = Pattern::ALL.iter().flat_map(|&p| c(p)).collect();
    (mean, range(&random), range(&all))
}

/// The random pattern's energy per cycle summed over the eight rails:
/// delivered and net (what the block keeps), J.
fn energy(blocks: &[Block]) -> (f64, f64) {
    let b = block_of(blocks, Pattern::Random);
    b.rails.iter().fold((0.0, 0.0), |a, r| {
        let n = r.len() as f64;
        let del = r.iter().map(|x| x.delivered).sum::<f64>() / n;
        let rec = r.iter().map(|x| x.recovered).sum::<f64>() / n;
        (a.0 + del, a.1 + del - rec)
    })
}

/// Per phase, cycle 1 and the last: the even harmonics on the rail, the
/// odd harmonics' distance from their targets, the mean's from `Vdd/2`
/// (mV), and the in-band wave error with all harmonics and with the mean
/// and the odd ones only.
fn breakdown(d: &Design, label: &str, e: &Eight) {
    eprintln!(
        "### {label}: the rail's harmonics, cycle 1 → cycle {}",
        e.cycles[0].len()
    );
    let mv = |x: f64| format!("{:.2}", x * 1e3);
    for (r, c) in e.rails.iter().zip(&e.cycles) {
        for (n, y) in [(1, &c[0]), (c.len(), &c[c.len() - 1])] {
            let even: Vec<String> = [2, 4, 6, 8]
                .iter()
                .map(|&k| format!("{k}:{}", mv(y.v[k].abs())))
                .collect();
            let odd: Vec<String> = d
                .bank
                .harmonics()
                .map(|k| format!("{k}:{}", mv((y.v[k] - d.target(k)).abs())))
                .collect();
            eprintln!(
                "    φ{} cycle {n}: even |V_k| mV {}; odd |V_k − T_k| mV {}; mean − Vdd/2 {} mV; in-band wave {:.4} (as run {:.4}), odd only {:.4}",
                r.ph,
                even.join(" "),
                odd.join(" "),
                mv(y.v[0].re - d.pick.vdd / 2.0),
                bm::band(d, &y.v, false),
                y.band,
                bm::band(d, &y.v, true)
            );
        }
    }
    // the even content averaged over the cycles, per phase: the phasors a
    // bench run injects (src/bank_margin.rs, EVEN)
    for (r, c) in e.rails.iter().zip(&e.cycles) {
        let m: Vec<String> = [2, 4, 6]
            .iter()
            .map(|&k| {
                let s = c
                    .iter()
                    .fold(Cx::default(), |a, y| a + y.v[k])
                    .scale(1.0 / c.len() as f64);
                format!("{k}: {:.3} mV ∠{:.1}°", s.abs() * 1e3, s.arg().to_degrees())
            })
            .collect();
        eprintln!("    φ{} mean even phasors: {}", r.ph, m.join(", "));
    }
    // #18's margins with the in-band wave of the mean and the odd
    // harmonics only, and the derived 7th and 9th margins
    let odd_out: Vec<String> = e
        .rails
        .iter()
        .zip(&e.cycles)
        .map(|(r, c)| {
            let n = c
                .iter()
                .filter(|y| {
                    bm::band(d, &y.v, true) > WAVE_MARGIN
                        || bc::errors(d, &y.v).iter().any(|x| {
                            let m = &recant_spice::bank_margins::of_design(d).set;
                            let (a, p) = recant_spice::bank_margins::margin_in(m, x.0);
                            x.1.abs() > a || x.2.abs() > p
                        })
                })
                .count();
            format!("φ{} {n}", r.ph)
        })
        .collect();
    eprintln!(
        "    cycles out with the odd-only wave margin and the derived harmonic margins: {}",
        odd_out.join(", ")
    );
}

/// Whether cycle `y` is out of any of #18's margins.
fn out(d: &Design, y: &CoCycle) -> bool {
    y.band > WAVE_MARGIN
        || bc::errors(d, &y.v)
            .iter()
            .any(|x| x.1.abs() > AMP_MARGIN || x.2.abs() > PHASE_MARGIN_DEG)
}

/// The 8-phase run's margins: per phase the worst amplitude and phase
/// error (with the harmonic) and the cycles out of #18's margins; the
/// worst over the first and the last five cycles (growth); η.
fn report(d: &Design, label: &str, e: &Eight) {
    eprintln!(
        "### {label}: 8 phases banked, {} ({} cycles), functional {} (used {:.3})",
        e.pattern.name(),
        e.cycles[0].len(),
        e.outcome.functional(),
        e.outcome.used()
    );
    let worst = |c: &[CoCycle]| {
        c.iter()
            .flat_map(|y| bc::errors(d, &y.v))
            .fold((0.0f64, 0, 0.0f64, 0), |m, (k, a, p)| {
                let a = if a.abs() > m.0 {
                    (a.abs(), k)
                } else {
                    (m.0, m.1)
                };
                let p = if p.abs() > m.2 {
                    (p.abs(), k)
                } else {
                    (m.2, m.3)
                };
                (a.0, a.1, p.0, p.1)
            })
    };
    let mut any = 0;
    for (r, c) in e.rails.iter().zip(&e.cycles) {
        let w = worst(c);
        let bad: Vec<usize> = (0..c.len())
            .filter(|&n| out(d, &c[n]))
            .map(|n| n + 1)
            .collect();
        any = any.max(bad.len());
        let band = c.iter().map(|y| y.band).fold(0.0, f64::max);
        let (h, t) = (worst(&c[..5]), worst(&c[c.len() - 5..]));
        eprintln!(
            "    φ{}: worst |amp| {:.4} (k={}), |phase| {:.3}° (k={}), in-band wave {:.5}; first 5 cycles {:.4}/{:.3}°, last 5 {:.4}/{:.3}°; out of #18's margins on {} of {} cycles {:?}",
            r.ph,
            w.0,
            w.1,
            w.2,
            w.3,
            band,
            h.0,
            h.2,
            t.0,
            t.2,
            bad.len(),
            c.len(),
            bad
        );
    }
    let (each, shared) = (
        ph::of_rails(d, &e.cycles, Drivers::Each),
        ph::of_rails(d, &e.cycles, Drivers::Shared),
    );
    eprintln!(
        "    most cycles out on one phase: {any}; η one driver per phase {:.5}–{:.5}, one shared driver {:.5}–{:.5} (open loop, #18's controller every 4096 cycles)",
        each.eta[0], each.eta[1], shared.eta[0], shared.eta[1]
    );
    // item 4: each phase's controller replaced by the slow loop
    for m in [32, 128] {
        let (lo, hi) = COST.per_cycle(&Slow { m, ..SLOW });
        let (a, b) = (cost::eta(d, &each, hi), cost::eta(d, &each, lo));
        let (c, e) = (cost::eta(d, &shared, hi), cost::eta(d, &shared, lo));
        eprintln!(
            "    with the slow loop, M {m} ({:.1}–{:.1} fJ per phase per cycle [I]): η one driver per phase {:.5}–{:.5}, one shared driver {:.5}–{:.5}",
            lo * 1e15,
            hi * 1e15,
            a[0].min(b[0]),
            a[1].max(b[1]),
            c[0].min(e[0]),
            c[1].max(e[1])
        );
    }
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn balanced_cells_flatten_the_per_cycle_load() {
    let plain = Ctx::new(&asap7::tools_dir(), STORE.as_ref(), 0).unwrap();
    let bal = Ctx::new(&asap7::tools_dir(), STORE.as_ref(), 0)
        .unwrap()
        .balanced();
    let ledger = budget::Ledger::default();
    // both block sets and both 8-phase runs at once (the pool admits them)
    let done: Vec<_> = std::thread::scope(|s| {
        let hs: Vec<_> = [&plain, &bal]
            .into_iter()
            .map(|cx| {
                let ledger = &ledger;
                s.spawn(recant_meter::carry(move || {
                    budget::recording(ledger, || {
                        let blocks = cx.blocks(STORE.as_ref())?;
                        let runs =
                            ph::measure(cx, STORE.as_ref(), &blocks, &[Pattern::Random], WAVES)?;
                        Ok::<_, String>((blocks, runs))
                    })
                }))
            })
            .collect();
        hs.into_iter()
            .map(|h| h.join().expect("a run set"))
            .collect()
    });
    let mut done = done.into_iter().map(|x| x.unwrap());
    let ((pb, pr), (bb, br)) = (done.next().unwrap(), done.next().unwrap());
    let d = &plain.design;
    // the dummies' devices
    let chain = |balanced: bool| {
        let mut c = px::chain(&Pattern::Random.waves(1));
        c.balanced = balanced;
        c.build(&plain.bench.setup.pair, Some(&plain.wiring))
            .netlist
            .transistors()
    };
    eprintln!(
        "### the block's devices: {} plain, {} balanced",
        chain(false),
        chain(true)
    );
    eprintln!(
        "| phase | C_blk plain fF | C_blk balanced fF | C_T cost | random spread plain | balanced | all patterns plain | balanced |"
    );
    eprintln!("|---|---|---|---|---|---|---|---|");
    let mut sums = (0.0, 0.0);
    for p in 0..TICKS {
        let (a, b) = (spread(d, &pb, p), spread(d, &bb, p));
        sums = (sums.0 + a.0, sums.1 + b.0);
        eprintln!(
            "| φ{p} | {:.3} | {:.3} | {:+.1}% | {:.2}% | {:.2}% | {:.2}% | {:.2}% |",
            a.0 * 1e15,
            b.0 * 1e15,
            100.0 * (b.0 / a.0 - 1.0),
            100.0 * a.1,
            100.0 * b.1,
            100.0 * a.2,
            100.0 * b.2
        );
    }
    let (ep, eb) = (energy(&pb), energy(&bb));
    eprintln!(
        "    Σ C_blk over the phases {:.3} → {:.3} fF ({:+.1}%); per cycle, random data, all rails: delivered {:.4} → {:.4} fJ ({:+.1}%), kept by the block {:.4} → {:.4} fJ ({:+.1}%)",
        sums.0 * 1e15,
        sums.1 * 1e15,
        100.0 * (sums.1 / sums.0 - 1.0),
        ep.0 * 1e15,
        eb.0 * 1e15,
        100.0 * (eb.0 / ep.0 - 1.0),
        ep.1 * 1e15,
        eb.1 * 1e15,
        100.0 * (eb.1 / ep.1 - 1.0)
    );
    report(
        d,
        "plain cells (not functional: tracking margin used 1.014)",
        &pr[0],
    );
    report(d, "balanced cells", &br[0]);
    breakdown(d, "plain cells", &pr[0]);
    breakdown(d, "balanced cells", &br[0]);
    // #142's loss per operation (one copy's cycle) and G, plain → balanced
    for dr in [Drivers::Each, Drivers::Shared] {
        let (a, b) = (
            ph::of_rails(d, &pr[0].cycles, dr),
            ph::of_rails(d, &br[0].cycles, dr),
        );
        let (la, lb) = (
            cost::loss_per_op(ep.1, ep.0, a.eta),
            cost::loss_per_op(eb.1, eb.0, b.eta),
        );
        eprintln!(
            "    loss per operation, {dr:?} driver(s): plain {:.4}–{:.4} fJ → balanced {:.4}–{:.4} fJ (×{:.2}–{:.2}); G falls by the same factor (η {:.5}–{:.5} → {:.5}–{:.5})",
            la[1] * 1e15,
            la[0] * 1e15,
            lb[1] * 1e15,
            lb[0] * 1e15,
            lb[1] / la[1],
            lb[0] / la[0],
            a.eta[0],
            a.eta[1],
            b.eta[0],
            b.eta[1]
        );
    }
    let mut fails = Vec::new();
    for (name, blocks, runs) in [("plain", &pb, &pr), ("balanced", &bb, &br)] {
        for b in blocks {
            if !b.outcome.functional() {
                fails.push(format!(
                    "{name} block {}: {:?}",
                    b.pattern.name(),
                    b.outcome
                ));
            }
        }
        // the plain block's function over 20 cycles on eight banked
        // rails is reported (it uses 1.014 of the tracking margin), the
        // balanced block's is checked
        if name == "balanced" && !runs[0].outcome.functional() {
            fails.push(format!("{name} 8-phase: {:?}", runs[0].outcome));
        }
    }
    // the dummies flatten the busiest rail's load from cycle to cycle
    let (a, b) = (spread(d, &pb, bc::PHASE), spread(d, &bb, bc::PHASE));
    if b.1 >= a.1 {
        fails.push(format!("φ3 random spread {} → {}", a.1, b.1));
    }
    let (peaks, bad) = budget::check(&ledger);
    for p in peaks {
        let mib = |b: u64| b as f64 / (1 << 20) as f64;
        eprintln!(
            "peak {}: {:.0} MiB of {:.0} MiB",
            p.key,
            mib(p.measured),
            mib(p.estimate)
        );
    }
    fails.extend(bad);
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}
