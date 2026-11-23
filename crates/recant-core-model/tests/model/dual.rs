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
            (113.10633141063428, 123.86524399277332),
            (0.49429523590630575, 0.5413136403276848),
            (0.9252829069798314, 1.0297522602807583),
            (2.0805551876729362, 2.2784619812831157),
            (0.4177289700454838, 0.42829200032721726),
            (0.7947339811816898, 0.8018014015577624),
            (20.48467339222973, 23.110365358094533),
            (0.0, 0.0),
            (48.4649568, 141.99494400000003),
            (1.1830594983445724, 1.1806499893244589),
            (0.3667650865355736, 0.3634319274354678),
        ],
        [
            (52.512425036802235, 57.2360048794322),
            (1.0697112792720727, 1.1659335853770045),
            (1.9989583071691426, 2.2173036592757134),
            (4.50255877405144, 4.907571413449844),
            (0.41651397419285563, 0.42812433972229513),
            (0.7922703032679212, 0.8001836282607813),
            (9.477498317489905, 10.673937035231075),
            (0.0, 0.0),
            (48.4649568, 141.99494400000003),
            (1.183334586857526, 1.1806884869326197),
            (0.36714476289138953, 0.36348528948403835),
        ],
        [
            (39.81655893942779, 43.27559287473204),
            (1.4147928643572423, 1.5377019418765445),
            (2.6410723025906497, 2.9237802406493034),
            (5.95505361896522, 6.472394471696705),
            (0.41579081923300243, 0.42802379232190546),
            (0.7908046566006717, 0.7992161152906339),
            (7.171233063734865, 8.068209196154903),
            (0.0, 0.0),
            (48.4649568, 141.99494400000003),
            (1.183498116836237, 1.1807115703157922),
            (0.3673703828381931, 0.3635172840008025),
        ],
        [
            (67.11230007238291, 72.40041419678256),
            (0.8456581454574172, 0.9122917845754902),
            (1.5828355204167488, 1.7291754157412993),
            (3.559488972826774, 3.839958929787701),
            (0.4170999224530114, 0.42558956219936905),
            (0.7906767104139911, 0.7966739800053968),
            (12.132851246627178, 13.406967691225281),
            (0.0, 0.0),
            (48.4649568, 141.99494400000003),
            (1.1832019744054558, 1.1812695141406222),
            (0.36696175361524497, 0.36429023667155436),
        ],
        [
            (47.10672391993305, 50.40040293471172),
            (1.2147918753608316, 1.299729527021777),
            (2.2729163317280006, 2.4602067057447545),
            (5.11322253306927, 5.470736542824835),
            (0.4161911843730053, 0.4241316111918161),
            (0.7879296804842686, 0.7936919002075666),
            (8.494002124628501, 9.295018859052501),
            (0.0, 0.0),
            (48.4649568, 141.99494400000003),
            (1.1834075990870327, 1.1816028620978067),
            (0.36724550451364624, 0.36475169502244587),
        ],
        [
            (39.04892241408512, 41.53928728748868),
            (1.473929958794474, 1.5679305910350938),
            (2.757062198981749, 2.9651030229970012),
            (6.203969610214242, 6.599630925246273),
            (0.4155621168009396, 0.42310810507673957),
            (0.7860324083512364, 0.7915997371068473),
            (7.028354561601236, 7.6388172460940185),
            (0.0, 0.0),
            (48.4649568, 141.99494400000003),
            (1.183549803179967, 1.1818365097109609),
            (0.367441680772044, 0.3650749815855474),
        ],
    ],
    [
        [
            (68.3510317988552, 74.85272597327828),
            (0.13147149782511788, 0.14397734373579457),
            (0.2453696841820493, 0.2730304815016695),
            (0.5398056454493615, 0.5911530959262918),
            (0.41772897004548404, 0.42829200032721726),
            (0.7921698320068074, 0.7993091025101564),
            (4.639420738193377, 5.546520736040022),
            (-66.6993677737537, -71.71885538518055),
            (24.612189599999997, 72.10996800000001),
            (1.0405329517938475, 1.0387478057674564),
            (0.3686335510536616, 0.36582995684363806),
        ],
        [
            (31.733665027950895, 34.58816089923752),
            (0.2845193194477403, 0.31011230475055696),
            (0.5296821143066739, 0.5873945003280239),
            (1.1682009973112042, 1.273282617121605),
            (0.4165139741928554, 0.42812433972229513),
            (0.789601435129563, 0.7975956587225357),
            (2.131252678345888, 2.5595358439570646),
            (-31.031455915576434, -33.14977178828869),
            (24.612189599999997, 72.10996800000001),
            (1.0407367581136022, 1.0387763276993771),
            (0.36895301972769357, 0.36587482664426263),
        ],
        [
            (24.061454847380407, 26.1517758361051),
            (0.3763033172842332, 0.40899438801271815),
            (0.6995065141497815, 0.7741538522090881),
            (1.5450546957451858, 1.679280172954658),
            (0.41579081923300265, 0.42802379232190546),
            (0.7880755857719985, 0.7965721911141375),
            (1.6057317515206964, 1.9336913903777688),
            (-23.558179145291632, -25.068630463225595),
            (24.612189599999997, 72.10996800000001),
            (1.04085791345656, 1.0387934296107633),
            (0.3691428727842161, 0.3659017296483753),
        ],
        [
            (40.55648255169619, 43.75213086037108),
            (0.22492618774171708, 0.24264924818013883),
            (0.41966953034822235, 0.4584051513027028),
            (0.923518998116906, 0.9962876836309803),
            (0.41709992245301186, 0.42558956219936883),
            (0.7881211627067188, 0.7941739345991237),
            (2.737798079214895, 3.1723399205115093),
            (-39.619213909541685, -42.11850930573382),
            (24.612189599999997, 72.10996800000001),
            (1.0406385088064254, 1.039206796480748),
            (0.36879902846710855, 0.36655172740584785),
        ],
        [
            (28.46695798930767, 30.457353719295888),
            (0.3231075191462006, 0.34569903829191473),
            (0.6024153543466583, 0.651952061086354),
            (1.326639353833652, 1.4193973262905835),
            (0.41619118437300506, 0.4241316111918163),
            (0.7853402032866201, 0.7911538819313597),
            (1.9064454089007317, 2.182214850510677),
            (-27.85243495003548, -29.394553385983833),
            (24.612189599999997, 72.10996800000001),
            (1.0407908510803823, 1.0394537657911789),
            (0.3690377900444475, 0.3669398270085269),
        ],
        [
            (23.59756615167892, 25.10251292636278),
            (0.3920324641946478, 0.4170345338474592),
            (0.7305460274410217, 0.785541226352825),
            (1.6096366198945435, 1.7122920134191413),
            (0.4155621168009396, 0.4231081050767389),
            (0.7834207407233269, 0.7890363978070474),
            (1.5715950278019697, 1.7834144750936662),
            (-23.1130378691232, -24.269626696084487),
            (24.612189599999997, 72.10996800000001),
            (1.0408962065985894, 1.03962686956656),
            (0.3692028697783507, 0.36721174079764207),
        ],
    ],
    [
        [
            (120.43328149140801, 131.88914900462467),
            (0.7977911814133435, 0.8736787596998813),
            (1.2650399439602558, 1.400390346342009),
            (2.003458285284885, 2.1940314590808443),
            (0.4177289700454838, 0.42829200032721726),
            (0.6698107461286384, 0.6793600723427204),
            (13.80193152555187, 15.894370306893274),
            (-4.785442375920999, -5.145572756805722),
            (78.97992959999999, 231.39916799999997),
            (1.0955797459908236, 1.093737661727791),
            (0.36883274647497233, 0.3660855177443223),
        ],
        [
            (55.914143685673984, 60.94371377021046),
            (1.7265111279029404, 1.8818136711795679),
            (2.734108103741759, 3.015193035318701),
            (4.335712282136092, 4.72571680249462),
            (0.41651397419285563, 0.4281243397222949),
            (0.6678408721571358, 0.678407390452475),
            (6.369874775586813, 7.338798271479345),
            (-2.2263965773804286, -2.378378206010683),
            (78.97992959999999, 231.39916799999997),
            (1.0957900528277864, 1.0937670933827734),
            (0.3691458042772042, 0.3661294839667508),
        ],
        [
            (42.39584814542483, 46.07895591157117),
            (2.283471878180676, 2.4818467987496766),
            (3.6132770822614804, 3.975749066029708),
            (5.73438358324726, 6.232553890798926),
            (0.41579081923300243, 0.42802379232190546),
            (0.6666691040296828, 0.6778372546431015),
            (4.8126819327369645, 5.546202225964045),
            (-1.6902155529243075, -1.7985850620345707),
            (78.97992959999999, 231.39916799999997),
            (1.0959150724885567, 1.0937847407692431),
            (0.3693318486554904, 0.36615584522721),
        ],
        [
            (71.45978854896545, 77.09046305639302),
            (1.364889972486347, 1.4724364868208573),
            (2.164047614614462, 2.354311340098304),
            (3.4275888071809333, 3.697665689724651),
            (0.41709992245301164, 0.42558956219936905),
            (0.6672021918999844, 0.6750482570227345),
            (8.164302654034548, 9.173833462306959),
            (-2.842537665222145, -3.0218532194482655),
            (78.97992959999999, 231.39916799999997),
            (1.0956886698036923, 1.0942112922080613),
            (0.36899490289912573, 0.36679275930403055),
        ],
        [
            (50.158264981565324, 53.66530624956536),
            (1.960670819815776, 2.0977599611683444),
            (3.1076819217993736, 3.3508775049583455),
            (4.92374732911597, 5.268013325612481),
            (0.4161911843730053, 0.4241316111918163),
            (0.6651993740390136, 0.67261927648758),
            (5.705091296516201, 6.34243718602958),
            (-1.9983131314616605, -2.1089546436437345),
            (78.97992959999999, 231.39916799999997),
            (1.0958458711201688, 1.0944661387435666),
            (0.369228873893771, 0.36717305175193715),
        ],
        [
            (41.57848465580688, 44.23017364681526),
            (2.3789189895612415, 2.530635757195757),
            (3.7697727690265537, 4.039603518447969),
            (5.974075761547771, 6.355075479538546),
            (0.4155621168009396, 0.4231081050767391),
            (0.6638152283497747, 0.6709150084589866),
            (4.714575610849079, 5.202013685862281),
            (-1.6582782498081263, -1.7412593839446828),
            (78.97992959999999, 231.39916799999997),
            (1.0959545870118907, 1.094644763761233),
            (0.36939064221817985, 0.3674394977736355),
        ],
    ],
];
