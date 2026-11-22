//! Dual issue on the core-model workloads (#404, part of #36): each
//! workload equal to the emulator with 2-wide bundles, forward and backward
//! in lockstep (the lifted kernels' runs are `lifted.rs`'s); and its energy
//! with the second lane priced [I], beside its single-issue rows, against
//! Baseline A's measured run as run, idle stopped (#363) and with a full
//! barrel, at every pick and η. Retired counts and passes stay the same;
//! cycles fall; the bits held every cycle rise by the second lane's.

use crate::support;

use recant_core_model::energy::{Gating, Hold, Ledger, Prices, Tables};
use recant_core_model::events::{Bits, Events, second_lane_latch_bits};
use recant_core_model::report::{Row, assumptions, dual_assumptions, markdown};
use support::chacha::RETIRED;
use support::configs::{CONFIGS, f, m_plus, rows};
use support::dual::{Both, chacha20, crc32_step, crc32_table, same_work};
use support::kernels::{STEP_RETIRED, STEP_RUN};
use support::lane2::{self, Got, Lists, Point, Sums};
use support::lane2_pins;
use support::restated;
use support::restated_pins_dual as pins;
use support::timing;

/// `x` is `want` within one part in 10^4 at both ends, or equal (a delta
/// of 0: the crc32 step holds no bank words).
fn near(x: (f64, f64), want: (f64, f64)) -> bool {
    let close = |a: f64, b: f64| a == b || ((a - b) / b).abs() < 1e-4;
    close(x.0, want.0) && close(x.1, want.1)
}

/// `x` joules as nJ.
fn nj(x: (f64, f64)) -> (f64, f64) {
    (x.0 * 1e9, x.1 * 1e9)
}

/// The workload's head and its table at every pick and η; the pinned
/// figures: by pick and η, the dual core energy per run (nJ), M of each
/// configuration of [`CONFIGS`], the pairing rate at which dual issue pays
/// as run and idle stopped, dual less single (nJ) of the core as run, the
/// banks held and the IMEM reads, and as run with the second EX gated to
/// bundles, dual over single and the pairing rate at which it pays.
fn table(w: &Both, prices: &[Prices]) -> Vec<[(f64, f64); 11]> {
    let (a, b) = (&w.one.0, &w.two.0);
    let held = |x: &Bits| x.core();
    println!(
        "\n#### {} ({})\n\n\
         Single issue: {} instructions retired in {} cycles; dual issue [I]: the same {} in {} cycles ({:.3}×), \
         {} bundles, pairing rate {:.3} (the share of instructions issued in a bundle), {:.3} instructions per \
         issue slot, {} second words fetched and not issued. Bits held every cycle: {} single, {} dual (+{} of the \
         second lane [I]). Baseline A: {:.3} nJ, {} instructions per run.\n\n\
         Core only, nJ per run and M, UNCALIBRATED; MEM and IMEM apart on both sides, as #401's rows: Baseline \
         A's figure is the PicoRV32 netlist alone. The dual-issue figures carry the second lane's [I] prices \
         (its latches, ports and bundle check as held bits, its EX clocked every cycle). `+ MEM [I]`: the MEM \
         accesses added at the [I] `memory` class (an upper bound), the same count single and dual. `pays at`: the \
         pairing rate ρ* = 2·(1 − e₁/e₂), e the configuration's core energy per cycle single (e₁) and dual \
         (e₂) as this run has it, at which a lone thread's cycles, 1 − ρ/2 of single issue's, pay for the \
         second lane; above 1 dual issue never pays, even with every instruction paired.\n\n\
         | pick | η | configuration | single nJ | single M | dual [I] nJ | dual [I] M | dual / single | \
         single + MEM [I] M | dual [I] + MEM [I] M | pays at ρ* [I] |\n|---|---|---|---|---|---|---|---|---|---|---|",
        w.name,
        w.how,
        a.retired,
        a.cycles,
        b.retired,
        b.cycles,
        b.cycles as f64 / a.cycles as f64,
        b.bundles,
        b.pairing_rate(),
        b.per_slot(),
        b.unpaired,
        held(&w.one.1),
        held(&w.two.1),
        w.two.1.lane2,
        w.b.energy * 1e9,
        w.b.retired,
    );
    let (one, two) = (w.work(false), w.work(true));
    let mut pins = Vec::new();
    let mut rhos = Vec::new();
    let mut apart = String::new();
    let mut gate = String::new();
    for p in prices {
        for &eta in p.etas() {
            let (r1, r2) = (rows(&one, &w.b, p, eta), rows(&two, &w.b, p, eta));
            let l1 = Ledger::of(a, &w.one.1, p, eta, Gating::Clocked, Hold::All);
            let l2 = Ledger::of(b, &w.two.1, p, eta, Gating::Clocked, Hold::All);
            for (k, cfg) in CONFIGS.iter().enumerate() {
                let (x, y) = (r1[k], r2[k]);
                let rho = |e1: f64, e2: f64| 2.0 * (1.0 - e1 / e2);
                let pays = (
                    rho(x.per_cycle.0, y.per_cycle.0),
                    rho(x.per_cycle.1, y.per_cycle.1),
                );
                println!(
                    "| {} | {eta} | {cfg} | {} | {} | {} | {} | {} | {} | {} | {} |",
                    p.name,
                    f(x.run, 1e9, 2),
                    f(x.m_run, 1.0, 3),
                    f(y.run, 1e9, 2),
                    f(y.m_run, 1.0, 3),
                    f((y.run.0 / x.run.0, y.run.1 / x.run.1), 1.0, 3),
                    f(m_plus(&w.b, x.run, l1.memory), 1.0, 3),
                    f(m_plus(&w.b, y.run, l2.memory), 1.0, 3),
                    f(pays, 1.0, 3),
                );
                rhos.push(pays);
            }
            let less = |y: (f64, f64), x: (f64, f64)| (y.0 - x.0, y.1 - x.1);
            let (dc, dm, di) = (
                less(l2.core(), l1.core()),
                less(l2.hold_mem, l1.hold_mem),
                less(l2.imem_reads, l1.imem_reads),
            );
            // the core rises; the banks, held fewer cycles, fall; IF reads more
            assert!(dc.0 > 0.0 && di.0 > 0.0 && dm.1 <= 0.0, "{}", w.name);
            apart += &format!(
                "| {} | {eta} | {} | {} | {} | {} | {} | {} | {} | {} |\n",
                p.name,
                f(l1.memory, 1e9, 2),
                f(l1.imem_reads, 1e9, 2),
                f(l2.imem_reads, 1e9, 2),
                f(l1.hold_mem, 1e9, 2),
                f(l2.hold_mem, 1e9, 2),
                f(dc, 1e9, 2),
                f(dm, 1e9, 2),
                f(di, 1e9, 2),
            );
            // sensitivity [I]: the second EX pulsed only for a bundle
            let pass = p.pass_at(eta);
            let idle = (b.cycles - b.bundles) as f64;
            let gated = (l2.core().0 - pass.0 * idle, l2.core().1 - pass.1 * idle);
            let ratio = (gated.0 / l1.core().0, gated.1 / l1.core().1);
            let per = |x: f64, n: u64| x / n as f64;
            let rho_g = (
                2.0 * (1.0 - per(l1.core().0, a.cycles) / per(gated.0, b.cycles)),
                2.0 * (1.0 - per(l1.core().1, a.cycles) / per(gated.1, b.cycles)),
            );
            gate += &format!(
                "| {} | {eta} | {} | {} |\n",
                p.name,
                f(ratio, 1.0, 3),
                f(rho_g, 1.0, 3)
            );
            pins.push([
                nj(r2[0].run),
                r2[0].m_run,
                r2[1].m_run,
                r2[2].m_run,
                rhos[0],
                rhos[1],
                nj(dc),
                nj(dm),
                nj(di),
                ratio,
                rho_g,
            ]);
            rhos.clear();
        }
    }
    println!(
        "\nApart from the core, nJ per run, clocked, all contexts held: MEM accesses and IMEM reads at the [I] \
         `memory` class (an upper bound; dual issue reads a second IMEM word per slot, issued or not), the data \
         banks' words held every cycle of the run [I]; and dual less single: the core as run [I], the banks held \
         [I] (fewer cycles: they fall) and the IMEM reads [I] (a second word per slot: they rise).\n\n\
         | pick | η | MEM [I], {} accesses | IMEM reads [I], single ({}) | IMEM reads [I], dual ({}) | banks held \
         [I], single | banks held [I], dual | Δ core, dual − single [I] | Δ banks held [I] | Δ IMEM reads [I] \
         |\n|---|---|---|---|---|---|---|---|---|---|\n{apart}\n\
         Sensitivity [I], as run: the second EX pulsed only for a bundle (gated, against 2LAL clocking every \
         stage every cycle): the core energy dual over single, and the pairing rate ρ* at which a lone thread \
         pays.\n\n| pick | η | dual / single, second EX gated [I] | pays at ρ*, gated [I] |\n|---|---|---|---|\n{gate}",
        a.mem_accesses, a.fetches, b.fetches,
    );
    pins
}

/// `w`'s #413 figures at every pick and η: summed from its single and
/// dual runs, each pricing equal to the report's rows (#404 as merged the
/// core figure's, #413's `rows_lane2`, the restated core's) and #404's
/// figures as merged equal to its pins (`merged`, [`PINNED`]); printed with
/// its verdicts, ranges and lists. The report's dual line states #413's
/// counts, and its per-pick and restated tables say they are #404's as
/// merged.
fn lane2_of(
    w: &Both,
    prices: &[Prices],
    merged: &[[(f64, f64); 11]],
) -> (Vec<Got>, [[&'static str; 3]; 2], Lists) {
    let two = &w.two.1;
    let text = markdown(&w.work(true), &w.b, prices);
    for says in [
        format!(
            "include the second lane's {} [I] (its latches, the register file's extra ports, the bundle check: \
             #404 as merged)",
            two.lane2
        ),
        format!(
            "#413 prices that lane the first lane's way [I]: its {} latch bits, and its front end's {} SE and {} \
             bits in place of the {}-bit proxy.",
            second_lane_latch_bits(&timing()),
            two.front.lane2,
            two.front.lane2_bits,
            two.lane2_proxy,
        ),
        format!(
            "With dual issue these rows are #404's core figure as merged (the second lane's {} held bits [I])",
            two.lane2
        ),
        String::from("M per run, core figure (#404's as merged) → restated"),
    ] {
        assert!(text.contains(&says), "the dual report: {says:?}");
    }
    let single = markdown(&w.work(false), &w.b, prices);
    assert!(!single.contains("#413") && !single.contains("as merged"));
    let mut points = Vec::new();
    for p in prices {
        for &eta in p.etas() {
            let sum = |(ev, bits): &(Events, Bits)| {
                let mut s = Sums::default();
                s.add(ev, bits, p, eta);
                s
            };
            points.push(Point {
                p,
                eta,
                one: sum(&w.one),
                two: sum(&w.two),
            });
        }
    }
    for x in &points {
        for (dual, s) in [(false, &x.one), (true, &x.two)] {
            let wk = w.work(dual);
            let restated: [Row; 3] = [
                wk.row_restated(&w.b, x.p, x.eta, Gating::Clocked, Hold::All),
                wk.row_restated(&w.b, x.p, x.eta, Gating::Clocked, Hold::Stopped),
                wk.full_barrel_restated(&w.b, x.p, x.eta),
            ];
            let by = [
                rows(&wk, &w.b, x.p, x.eta),
                wk.rows_lane2(&w.b, x.p, x.eta),
                restated,
            ];
            for (i, rs) in by.iter().enumerate() {
                for (k, row) in rs.iter().enumerate() {
                    assert!(s.agrees(i, k, row), "{} {i} {k}", w.name);
                }
            }
        }
    }
    let got = lane2::print(w.name, &points, Some(&w.b));
    for (g, m) in got.iter().zip(merged) {
        let a = g.b.expect("against Baseline A");
        let cur = [
            a.dual[0][0],
            a.dual[0][1],
            a.dual[0][2],
            a.dual[0][3],
            g.cur[3],
            g.cur[4],
        ];
        let want = [m[0], m[1], m[2], m[3], m[4], m[5], m[9], m[10]];
        let have = [cur.as_slice(), &[g.cur[6], g.cur[7]]].concat();
        assert!(have.iter().zip(want).all(|(x, y)| near(*x, y)), "{have:?}");
    }
    let (v, lists) = lane2::summary(w.name, &points, &got);
    (got, v, lists)
}

/// #404's results row of `w` at `p` and `eta`, #404 as merged → #413 in
/// each dual cell.
fn result_row(w: &Both, g: &Got) -> String {
    let (a, b) = (&w.one.0, &w.two.0);
    let x = g.b.expect("against Baseline A");
    let to = |p: (f64, f64), q: (f64, f64)| format!("{} → {}", f(p, 1.0, 2), f(q, 1.0, 2));
    format!(
        "| {} | {:.3} | {} → {} ({:.2}×) | {} | {} / {} | {} / {} | {} / {} |",
        w.name,
        b.pairing_rate(),
        a.cycles,
        b.cycles,
        b.cycles as f64 / a.cycles as f64,
        to(g.cur[0], g.new[0]),
        f(x.single[0], 1.0, 2),
        to(x.dual[0][1], x.dual[1][1]),
        f(x.single[1], 1.0, 2),
        to(x.dual[0][2], x.dual[1][2]),
        f(x.single[2], 1.0, 2),
        to(x.dual[0][3], x.dual[1][3]),
    )
}

#[test]
#[ignore = "tier2"]
fn tier2_dual_issue_energy_against_baseline_a() {
    let _budget = recant_meter::budget!();
    let t = Tables::committed().expect("the committed tables");
    let prices = Prices::all(&t).expect("prices at every pick");
    let all = [crc32_step(&t), crc32_table(), chacha20(&t)];
    // single issue as the core-model pins state it: the option off changes
    // nothing
    assert_eq!(
        (all[0].one.0.retired, all[2].one.0.retired),
        (STEP_RETIRED, RETIRED.0)
    );
    let top = prices[0].etas().iter().copied().fold(0.0, f64::max);
    let x = all[0]
        .work(false)
        .row(&all[0].b, &prices[0], top, Gating::Clocked, Hold::All);
    assert!(near(x.run, STEP_RUN), "{:?}", x.run);
    let mut got = Vec::new();
    let mut runs = Vec::new();
    for (w, (one, two)) in all.iter().zip(pins::DUAL) {
        restated::check(&w.work(false), &w.b, &prices, one.0, one.1);
        restated::check(&w.work(true), &w.b, &prices, two.0, two.1);
        same_work(w);
        got.push(table(w, &prices));
        runs.push((
            w.one.0.cycles,
            w.two.0.cycles,
            w.two.0.bundles,
            w.two.0.unpaired,
        ));
    }
    // the three workloads lose with the second EX gated to bundles too
    assert!(got.iter().flatten().all(|r| r[9].0 > 1.0), "{got:?}");
    // #413: the same figures with the second lane priced the first lane's
    // way, beside #404's as merged
    let mut lane2 = Vec::new();
    let mut verdicts = Vec::new();
    let mut lists = Vec::new();
    for (w, merged) in all.iter().zip(&PINNED) {
        let (g, v, l) = lane2_of(w, &prices, merged);
        lane2.push(g);
        verdicts.push(v);
        lists.push(l);
    }
    let top = prices[0]
        .etas()
        .iter()
        .position(|e| *e == top)
        .expect("the top η");
    println!(
        "\n#404's results, #404 as merged → #413, {} η {}: core only, UNCALIBRATED, second lane [I]\n\n\
         | workload | pairing rate | cycles, single → dual | core energy as run, dual / single [I] | M as run, \
         single / dual [I] | M idle stopped, single / dual [I] | M full barrel, single / dual [I] |\n\
         |---|---|---|---|---|---|---|",
        prices[0].name,
        prices[0].etas()[top],
    );
    for (w, g) in all.iter().zip(&lane2) {
        println!("{}", result_row(w, &g[top]));
    }
    let every: Vec<Got> = lane2.iter().flatten().copied().collect();
    let (three, _) = lane2::summary("the three Baseline A workloads", &[], &every);
    let least = |j: usize| {
        let g = every
            .iter()
            .map(|x| if j == 0 { x.cur[6] } else { x.new[6] });
        lane2::span(g).0
    };
    println!(
        "least gated loss: the three Baseline A workloads: {:.3} → {:.3}",
        least(0),
        least(1)
    );
    let flat: Vec<Vec<Vec<(f64, f64)>>> = lane2
        .iter()
        .map(|g| g.iter().map(Got::flat).collect())
        .collect();
    println!("pinned lane2: {flat:?}\nverdicts lane2: {verdicts:?} {three:?}");
    for (g, want) in flat.iter().zip(&lane2_pins::BASELINE) {
        assert_eq!(g.len(), want.len());
        for (row, w) in g.iter().zip(want) {
            assert_eq!(row.len(), w.len());
            assert!(row.iter().zip(w).all(|(a, b)| near(*a, *b)), "{flat:?}");
        }
    }
    assert_eq!(verdicts, lane2_pins::BASELINE_VERDICTS);
    assert_eq!(three, lane2_pins::ALL_VERDICTS);
    println!("lists lane2: {lists:?}");
    for (l, want) in lists.iter().zip(&lane2_pins::BASELINE_LISTS) {
        assert!(l.is(want), "{lists:?}");
    }
    let dual = dual_assumptions();
    for says in [
        "5 extra ports (3 read and 2 write), each a 32-bit data latch",
        "12 register-index compares and 12 class flags",
        "its 5 × 32 data-latch bits",
        "nor the 2 WB uncomputes",
        "7 ports each a decoder and the thread select",
    ] {
        assert!(dual.contains(says), "{says:?}");
    }
    println!("\n{dual}\n{}", assumptions(&prices));
    println!("pinned: {runs:?}\n{got:?}");
    assert_eq!(runs, RUNS);
    for (g, want) in got.iter().zip(PINNED) {
        assert_eq!(g.len(), want.len());
        for (row, w) in g.iter().zip(want) {
            for (a, b) in row.iter().zip(w) {
                assert!(near(*a, b), "{got:?}");
            }
        }
    }
}

/// By workload (crc32 step, crc32 table, ChaCha20): cycles single and dual,
/// bundles, second words not issued.
const RUNS: [(u64, u64, u64, u64); 3] = [
    (12687, 12257, 104, 2808),
    (8727, 7407, 324, 1426),
    (14606, 13051, 620, 4576),
];

/// By workload, then pick and η, low to high, every figure UNCALIBRATED and
/// carrying the second lane's [I] prices: the dual-issue core energy per run
/// as run (nJ); M as run, idle stopped and with a full barrel; the pairing
/// rate at which dual issue pays as run and idle stopped; dual less single
/// (nJ): the core as run, the banks held, the IMEM reads; and with the second
/// EX gated to bundles [I], dual over single and the pairing rate it pays at.
const PINNED: [[[(f64, f64); 11]; 6]; 3] = [
    [
        [
            (113.10266784006758, 123.65372259876274),
            (0.49514077468309575, 0.5413311743147953),
            (0.9268633338870317, 1.029785606735553),
            (2.0841141742069724, 2.2785357841952076),
            (0.41772893593878924, 0.42829175396018515),
            (0.7947339120015899, 0.8017990202305494),
            (20.484007886982752, 23.070884633260054),
            (0.0, 0.0),
            (48.4649568, 141.99494400000003),
            (1.183059506072635, 1.1806500459003715),
            (0.3667650972043033, 0.36343200585864865),
        ],
        [
            (52.39949697791694, 57.02448348542161),
            (1.0736791682760707, 1.1684463311890738),
            (2.006349157770855, 2.222079525695119),
            (4.519260153008172, 4.918147898827088),
            (0.41650908645949913, 0.42812318358721946),
            (0.7922603953206728, 0.8001724920079214),
            (9.456984391430533, 10.634456310396594),
            (0.0, 0.0),
            (48.4649568, 141.99494400000003),
            (1.183335692641946, 1.1806887523715701),
            (0.367146288735571, 0.3634856574004308),
        ],
        [
            (39.68073736870433, 43.06407148072145),
            (1.4217420205474331, 1.542965278873274),
            (2.6539893615517185, 2.933780392933716),
            (5.984303552833066, 6.4945485656420745),
            (0.41578058111513205, 0.4280217675265523),
            (0.7907839104213161, 0.7991966523569958),
            (7.1465604209338665, 8.028728471320417),
            (0.0, 0.0),
            (48.4649568, 141.99494400000003),
            (1.1835004309517783, 1.1807120351321578),
            (0.36737357514254, 0.3635179282425194),
        ],
        [
            (66.92813861431142, 72.09485848480938),
            (0.8492422523154065, 0.9148020738008077),
            (1.5895383009972794, 1.7339182797772448),
            (3.5745749610679733, 3.8505250750606117),
            (0.4170940345511349, 0.4255754062125774),
            (0.7906588879354763, 0.7966450149534334),
            (12.099353797970727, 13.34985729077843),
            (0.0, 0.0),
            (48.4649568, 141.99494400000003),
            (1.183203307450177, 1.1812727537533392),
            (0.3669635934622102, 0.3642947225670714),
        ],
        [
            (47.02566598692884, 50.247625078725136),
            (1.2184854488958348, 1.3019698650736442),
            (2.2798187614720766, 2.4644281157025536),
            (5.128769281289921, 5.480166427269115),
            (0.41618592964359524, 0.42411702284937935),
            (0.787913817497748, 0.7936620724019556),
            (8.479258355886447, 9.266463658829085),
            (0.0, 0.0),
            (48.4649568, 141.99494400000003),
            (1.183408787414611, 1.1816061944800593),
            (0.3672471440546199, 0.36475630677249904),
        ],
        [
            (38.95333443176662, 41.38650943150209),
            (1.4793709554398111, 1.5717781518100264),
            (2.7672249022094726, 2.9723393089401653),
            (6.226871497536322, 6.615825826488837),
            (0.4155530923187887, 0.423086615015283),
            (0.7860052162264428, 0.791555820522746),
            (7.010967896859232, 7.6102620458705905),
            (0.0, 0.0),
            (48.4649568, 141.99494400000003),
            (1.1835518423909113, 1.181841412245577),
            (0.367444493602604, 0.3650817636092727),
        ],
    ],
    [
        [
            (68.34881787479648, 74.72490195717025),
            (0.1316963922634589, 0.1439820073849273),
            (0.245788508180714, 0.2730393164447087),
            (0.5407290340883815, 0.5911722442905525),
            (0.41772893593878946, 0.42829175396018515),
            (0.7921697598241191, 0.7993065784158766),
            (4.639269091745238, 5.537038244319134),
            (-66.69721125472597, -71.59641384995234),
            (24.612189599999997, 72.10996800000001),
            (1.0405329575193794, 1.0387478476831598),
            (0.3686335600302544, 0.36583002278590415),
        ],
        [
            (31.665421727619385, 34.46033688312947),
            (0.2855746893414091, 0.310780639040611),
            (0.5316377149542592, 0.5886576575419097),
            (1.1725342150508964, 1.2760267147304911),
            (0.41650908645949936, 0.4281231835872197),
            (0.7895911149629746, 0.7975838730549898),
            (2.126578238830317, 2.550053352236163),
            (-30.964982101761137, -33.02733025306049),
            (24.612189599999997, 72.10996800000001),
            (1.0407375773621075, 1.038776524356573),
            (0.3689543036563514, 0.3658751360105863),
        ],
        [
            (23.979376820591735, 26.023951819997045),
            (0.3781516376939372, 0.410394318152141),
            (0.7029211741745032, 0.7767960535458649),
            (1.552643669844231, 1.6850281122798827),
            (0.41578058111513183, 0.4280217675265523),
            (0.7880539986269819, 0.7965516122460115),
            (1.600109679171951, 1.924208898656867),
            (-23.478229326854162, -24.94618892799737),
            (24.612189599999997, 72.10996800000001),
            (1.0408596279279017, 1.038793773981787),
            (0.3691455590809385, 0.36590227136907894),
        ],
        [
            (40.44519235671084, 43.567481177856166),
            (0.22587948015231685, 0.2433169290729591),
            (0.42144519126316, 0.45966134393783564),
            (0.9274330983859264, 0.999029098471956),
            (0.41709403455113514, 0.42557540621257783),
            (0.7881031132284497, 0.7941445900736737),
            (2.7301450569390058, 3.158588183428171),
            (-39.510894751249275, -41.94178769573734),
            (24.612189599999997, 72.10996800000001),
            (1.0406394964265036, 1.0392091966302064),
            (0.36880057656021514, 0.36655550000524295),
        ],
        [
            (28.417974052801004, 30.365028878038434),
            (0.32408992724909025, 0.34629491819913977),
            (0.6042425659584447, 0.6530692856428446),
            (1.3306729995199622, 1.4218439352001266),
            (0.4161859296435948, 0.4241170228493796),
            (0.7853241505572939, 0.7911236854804529),
            (1.903076961596855, 2.1753389819690048),
            (-27.80475870350766, -29.30619258098558),
            (24.612189599999997, 72.10996800000001),
            (1.0407917314830855, 1.039456234671306),
            (0.3690391696706441, 0.36694370579598656),
        ],
        [
            (23.53980159387251, 25.010188085105327),
            (0.39347964783442596, 0.41805789911847197),
            (0.7332349123687231, 0.7874553422796442),
            (1.61557857622483, 1.7164938241521737),
            (0.41555309231878845, 0.4230866150152832),
            (0.7833932379400286, 0.7889919613656469),
            (1.5676227690804554, 1.7765386065520001),
            (-23.05681541141662, -24.181265891086237),
            (24.612189599999997, 72.10996800000001),
            (1.0408977173998704, 1.0396305017339922),
            (0.3692052367836307, 0.36721744528623557),
        ],
    ],
    [
        [
            (120.42938059726866, 131.66392540070595),
            (0.7991558787251215, 0.8737070595079222),
            (1.267201474518816, 1.4004356927742492),
            (2.006885390271611, 2.194102527157569),
            (0.41772893593878924, 0.4282917539601854),
            (0.6698106908111947, 0.6793586706031183),
            (13.80148217567513, 15.867209760749112),
            (-4.785287653351891, -5.136788012200028),
            (78.97992959999999, 231.39916799999997),
            (1.0955797518989743, 1.0937377049804193),
            (0.3688327552713946, 0.3660855823586222),
        ],
        [
            (55.79390022507906, 60.71849016629171),
            (1.7329152900842983, 1.8858692361625615),
            (2.744224990025577, 3.0216867425774154),
            (4.351794776003498, 4.7359013663955345),
            (0.4165090864594996, 0.4281231835872197),
            (0.6678329505794747, 0.6784008297123998),
            (6.3560237500872985, 7.311637725335184),
            (-2.2216273176986907, -2.3695934614049854),
            (78.97992959999999, 231.39916799999997),
            (1.0957908982066837, 1.0937672963124614),
            (0.3691470624458242, 0.3661297871032909),
        ],
        [
            (42.25122814709636, 45.85373230765242),
            (2.294687797582839, 2.4903418105073727),
            (3.6309673776600815, 3.9893452056358143),
            (5.7625496336835935, 6.2538870442431636),
            (0.4157805811151316, 0.42802176752655274),
            (0.6666525182996081, 0.6778257825926406),
            (4.796022937106972, 5.5190416798198765),
            (-1.6844794378475407, -1.7898003174288766),
            (78.97992959999999, 231.39916799999997),
            (1.0959168416439262, 1.0937850961241744),
            (0.3693344810681025, 0.36615637603950546),
        ],
        [
            (71.26369723875159, 76.76511365629821),
            (1.3706747113161764, 1.4764880868794406),
            (2.173212708117672, 2.360774572706676),
            (3.442115770134196, 3.70784029668339),
            (0.41709403455113514, 0.42557540621257717),
            (0.6671892026192283, 0.6750246654326952),
            (8.141664368295848, 9.13450851402533),
            (-2.834766150925717, -3.00917407256209),
            (78.97992959999999, 231.39916799999997),
            (1.0956896889244687, 1.0942137689116365),
            (0.3689964199264353, 0.36679645599504895),
        ],
        [
            (50.07195617160874, 53.50263154951797),
            (1.9666322375679106, 2.1013758607589756),
            (3.1171209671802895, 3.356634432327468),
            (4.9387179781602475, 5.27709377694158),
            (0.41618592964359524, 0.4241170228493796),
            (0.6651878042332486, 0.672594979726296),
            (5.695127145124521, 6.322774711888765),
            (-1.9948925303664151, -2.1026150702006468),
            (78.97992959999999, 231.39916799999997),
            (1.0958467796038114, 1.0944686863700144),
            (0.3692302258427116, 0.36717685253049703),
        ],
        [
            (41.47670454997032, 44.06749894676787),
            (2.387700743513999, 2.53684570993901),
            (3.7836712206875323, 4.049477074798665),
            (5.996128998191495, 6.370670263693287),
            (0.4155530923187887, 0.423086615015283),
            (0.6637953852769232, 0.670879232874847),
            (4.702825334327748, 5.182351211721473),
            (-1.654244488461242, -1.7349198105015968),
            (78.97992959999999, 231.39916799999997),
            (1.0959561460010285, 1.0946485117786884),
            (0.36939296174737435, 0.3674450875727291),
        ],
    ],
];
