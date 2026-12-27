//! Dual issue on the core-model workloads (#404, part of #36): each
//! workload equal to the emulator with 2-wide bundles, forward and backward
//! in lockstep (the lifted kernels' runs are `lifted.rs`'s); and its energy
//! with the second lane priced [I], beside its single-issue rows, against
//! Baseline A's measured run as run, idle stopped (#363) and with a full
//! barrel, at every pick and η. Retired counts and passes stay the same;
//! cycles fall; the bits held every cycle rise by the second lane's.

use crate::support;

#[cfg(feature = "opt-in")]
use recant_core_model::energy::{Gating, Hold, Ledger, Prices, Tables};
#[cfg(feature = "opt-in")]
use recant_core_model::events::second_lane_latch_bits;
use recant_core_model::events::{Bits, Events};
#[cfg(feature = "opt-in")]
use recant_core_model::report::{Row, assumptions, dual_assumptions, markdown};
#[cfg(feature = "opt-in")]
use support::chacha::RETIRED;
#[cfg(feature = "opt-in")]
use support::configs::{CONFIGS, f, m_plus, rows};
#[cfg(feature = "opt-in")]
use support::dual::{Both, chacha20, crc32_step, crc32_table, same_work};
#[cfg(feature = "opt-in")]
use support::kernels::{STEP_RETIRED, STEP_RUN};
#[cfg(feature = "opt-in")]
use support::lane2::{self, Got, Lists, Point, Sums};
#[cfg(feature = "opt-in")]
use support::lane2_pins;
#[cfg(feature = "opt-in")]
use support::restated;
#[cfg(feature = "opt-in")]
use support::restated_pins_dual as pins;
use support::timing;

/// `x` is `want` within one part in 10^4 at both ends, or equal (a delta
/// of 0: the crc32 step holds no bank words).
#[cfg(feature = "opt-in")]
fn near(x: (f64, f64), want: (f64, f64)) -> bool {
    let close = |a: f64, b: f64| a == b || ((a - b) / b).abs() < 1e-4;
    close(x.0, want.0) && close(x.1, want.1)
}

/// `x` joules as nJ.
#[cfg(feature = "opt-in")]
fn nj(x: (f64, f64)) -> (f64, f64) {
    (x.0 * 1e9, x.1 * 1e9)
}

/// The workload's head and its table at every pick and η; the pinned
/// figures: by pick and η, the dual core energy per run (nJ), M of each
/// configuration of [`CONFIGS`], the pairing rate at which dual issue pays
/// as run and idle stopped, dual less single (nJ) of the core as run, the
/// banks held and the IMEM reads, and as run with the second EX gated to
/// bundles, dual over single and the pairing rate at which it pays.
#[cfg(feature = "opt-in")]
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
         (its latches, ports and bundle check as held bits, its EX clocked every cycle). `+ MEM`: the MEM \
         accesses added at the `memory` class ([SIM on I] at 10 MHz, #996; [I] at 1 MHz) (an upper bound), the same count single and dual. `pays at`: the \
         pairing rate ρ* = 2·(1 − e₁/e₂), e the configuration's core energy per cycle single (e₁) and dual \
         (e₂) as this run has it, at which a lone thread's cycles, 1 − ρ/2 of single issue's, pay for the \
         second lane; above 1 dual issue never pays, even with every instruction paired.\n\n\
         | pick | η | configuration | single nJ | single M | dual [I] nJ | dual [I] M | dual / single | \
         single + MEM M | dual [I] + MEM M | pays at ρ* [I] |\n|---|---|---|---|---|---|---|---|---|---|---|",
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
        "\nApart from the core, nJ per run, clocked, all contexts held: MEM accesses and IMEM reads at the \
         `memory` class ([SIM on I] at 10 MHz, #996; [I] at 1 MHz) (an upper bound; dual issue reads a second IMEM word per slot, issued or not), the data \
         banks' words held every cycle of the run [I]; and dual less single: the core as run [I], the banks held \
         [I] (fewer cycles: they fall) and the IMEM reads [I] (a second word per slot: they rise).\n\n\
         | pick | η | MEM, {} accesses | IMEM reads [I], single ({}) | IMEM reads [I], dual ({}) | banks held \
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
#[cfg(feature = "opt-in")]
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
#[cfg(feature = "opt-in")]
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

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic Baseline A energy pins"]
fn dual_issue_energy_against_baseline_a() {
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
        // #419's measured front end beside the restated M (#807)
        crate::front_measured::ab(&w.work(false), &w.b, &t);
        crate::front_measured::ab(&w.work(true), &w.b, &t);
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
/// bundles, second words not issued (crc32 table (8727, 7407, 324, 1426)
/// and ChaCha20 (13846, 12486, 542, 4376) before #784's direct branches;
/// ChaCha20 (14306, 12701, 640, 4416) before #770 defers the rounds loop's
/// return part).
#[cfg(feature = "opt-in")]
const RUNS: [(u64, u64, u64, u64); 3] = [
    (12687, 12257, 104, 2808),
    (8287, 6972, 322, 1322),
    (13486, 12231, 500, 4298),
];

/// By workload, then pick and η, low to high, every figure UNCALIBRATED and
/// carrying the second lane's [I] prices: the dual-issue core energy per run
/// as run (nJ); M as run, idle stopped and with a full barrel; the pairing
/// rate at which dual issue pays as run and idle stopped; dual less single
/// (nJ): the core as run, the banks held, the IMEM reads; and with the second
/// EX gated to bundles [I], dual over single and the pairing rate it pays at.
#[cfg(feature = "opt-in")]
const PINNED: [[[(f64, f64); 11]; 6]; 3] = [
    [
        [
            (113.10633141063428, 123.86524399277332),
            (0.4945858743359374, 0.5416319248971782),
            (0.9258269599091633, 1.030357739674645),
            (2.08177852394766, 2.279801683882113),
            (0.4177289700454838, 0.42829200032721726),
            (0.7947339811816898, 0.8018014015577624),
            (20.48467339222973, 23.110365358094533),
            (0.0, 0.0),
            (0.906607530653489, 2.248628513657),
            (1.1830594983445724, 1.1806499893244589),
            (0.3667650865355736, 0.3634319274354678),
        ],
        [
            (52.512425036802235, 57.2360048794322),
            (1.070340253989575, 1.1666191374149226),
            (2.000133665661582, 2.2186074016683888),
            (4.505206213307081, 4.910456994263292),
            (0.41651397419285563, 0.42812433972229513),
            (0.7922703032679212, 0.8001836282607813),
            (9.477498317489905, 10.673937035231075),
            (0.0, 0.0),
            (0.906607530653489, 2.248628513657),
            (1.183334586857526, 1.1806884869326197),
            (0.36714476289138953, 0.36348528948403835),
        ],
        [
            (39.81655893942779, 43.27559287473204),
            (1.4156247420418349, 1.5386060883160892),
            (2.642625214799405, 2.9254993810253427),
            (5.958555104123205, 6.4762001457727685),
            (0.41579081923300243, 0.42802379232190546),
            (0.7908046566006717, 0.7992161152906339),
            (7.171233063734865, 8.068209196154903),
            (0.0, 0.0),
            (0.906607530653489, 2.248628513657),
            (1.183498116836237, 1.1807115703157922),
            (0.3673703828381931, 0.3635172840008025),
        ],
        [
            (67.11230007238291, 72.40041419678256),
            (0.846155380181823, 0.9128281989132669),
            (1.5837662047458736, 1.7301921458064136),
            (3.5615819007172416, 3.8422167699450256),
            (0.4170999224530114, 0.42558956219936905),
            (0.7906767104139911, 0.7966739800053968),
            (12.132851246627178, 13.406967691225281),
            (0.0, 0.0),
            (48.496967999999995, 141.95872079999998),
            (1.1832019744054558, 1.1812695141406222),
            (0.36696175361524497, 0.36429023667155436),
        ],
        [
            (47.10672391993305, 50.40040293471172),
            (1.215506155364637, 1.3004937491328536),
            (2.2742527735654914, 2.4616532716057744),
            (5.116229033758365, 5.473953256566411),
            (0.4161911843730053, 0.4241316111918161),
            (0.7879296804842686, 0.7936919002075666),
            (8.494002124628501, 9.295018859052501),
            (0.0, 0.0),
            (48.496967999999995, 141.95872079999998),
            (1.1834075990870327, 1.1816028620978067),
            (0.36724550451364624, 0.36475169502244587),
        ],
        [
            (39.04892241408512, 41.53928728748868),
            (1.4747966082328923, 1.568852511481918),
            (2.7586833115673066, 2.9668464605697302),
            (6.207617454364891, 6.603511412511631),
            (0.4155621168009396, 0.42310810507673957),
            (0.7860324083512364, 0.7915997371068473),
            (7.028354561601236, 7.6388172460940185),
            (0.0, 0.0),
            (48.496967999999995, 141.95872079999998),
            (1.183549803179967, 1.1818365097109609),
            (0.367441680772044, 0.3650749815855474),
        ],
    ],
    [
        [
            (64.33689667903585, 70.45675786225142),
            (0.1396743236360654, 0.1529604396229246),
            (0.26064716383101677, 0.2900265949953146),
            (0.5735037599473781, 0.6280566460842346),
            (0.4177289700454845, 0.4282920003272177),
            (0.7923282433643155, 0.7994632018948808),
            (3.83751305812322, 4.644849669173228),
            (-66.44671865339859, -71.44719305417607),
            (0.4268287590897126, 1.0586491791504822),
            (1.0315087699939711, 1.0297620195176174),
            (0.36876282386898396, 0.365995811432666),
        ],
        [
            (29.87000304777557, 32.556859428848924),
            (0.3022711702738687, 0.3294609640400711),
            (0.5625930131447262, 0.6238753959162113),
            (1.241127561336521, 1.3527690466945672),
            (0.4165139741928554, 0.42812433972229536),
            (0.7897285120206525, 0.7977197868444639),
            (1.7600922948047086, 2.14306135011521),
            (-30.91391252195685, -33.024204470908835),
            (0.4268287590897126, 1.0586491791504822),
            (1.031708192775554, 1.0297899279897715),
            (0.36907813187696825, 0.36604009479489097),
        ],
        [
            (22.648368191701934, 24.615928328516908),
            (0.3997817944813992, 0.43451254044896775),
            (0.7429149371233603, 0.8221676581127307),
            (1.6415068734536604, 1.7841115618434649),
            (0.4157908192330029, 0.42802379232190524),
            (0.7881843800428943, 0.7966786201687204),
            (1.3248231824903567, 1.6188771308839975),
            (-23.468943618226124, -24.973673529652746),
            (0.4268287590897126, 1.0586491791504822),
            (1.031826742266686, 1.0298066620672188),
            (0.3692655131006002, 0.36606664619779616),
        ],
        [
            (38.17467211427378, 41.18264565390945),
            (0.23895987845709957, 0.2577887236474883),
            (0.44578739054496996, 0.48692752443148535),
            (0.9811709497072427, 1.0584823211250227),
            (0.4170999224530121, 0.42558956219936905),
            (0.7882723365233759, 0.7943221726221252),
            (2.2627392366007517, 2.6488164435718318),
            (-39.4691411295813, -41.958969497757565),
            (22.832262, 66.83384219999999),
            (1.031612056649111, 1.0302111380968435),
            (0.3689261459536535, 0.36670815243974797),
        ],
        [
            (26.7951439316124, 28.668647243274055),
            (0.3432669813992983, 0.36726804025074766),
            (0.6398693429959046, 0.6924747792733369),
            (1.4094566515405818, 1.508005168803423),
            (0.4161911843730046, 0.4241316111918163),
            (0.7854772850131353, 0.7912888613179894),
            (1.573765708416309, 1.8190911752526226),
            (-27.746933302497446, -29.283210380733905),
            (22.832262, 66.83384219999999),
            (1.0317611222917358, 1.0304527955042835),
            (0.36916179843848607, 0.367091185098009),
        ],
        [
            (22.211722858040428, 23.628286772323655),
            (0.4164923210398388, 0.4430543304945683),
            (0.7759348833553736, 0.8343321227638217),
            (1.7101204135982073, 1.8191842121367081),
            (0.4155621168009398, 0.42310810507673935),
            (0.7835482950956258, 0.7891622898544217),
            (1.2962624817864687, 1.4848962755129373),
            (-23.02548848325533, -24.17769629193266),
            (22.832262, 66.83384219999999),
            (1.0318642117863175, 1.0306221761026413),
            (0.3693247290683337, 0.3673595502453393),
        ],
    ],
    [
        [
            (112.86640609312784, 123.60249647349356),
            (0.8509941384764573, 0.931942494148438),
            (1.3494425105042283, 1.4938183601236745),
            (2.1377098598696964, 2.34105332633591),
            (0.4177289700454838, 0.4282920003272177),
            (0.6698612378486388, 0.6794130400824243),
            (14.41163506481509, 16.502292069987764),
            (-3.8622059046822157, -4.1528577554927155),
            (1.3876777659361457, 3.4418110226843965),
            (1.111775086589092, 1.1098387649983439),
            (0.3684820034896914, 0.36563551477261935),
        ],
        [
            (52.40103374603313, 57.11459375706415),
            (1.8416483963346115, 2.0073077281221146),
            (2.916340194613795, 3.216129458095475),
            (4.626248004840549, 5.042386695966642),
            (0.41651397419285563, 0.42812433972229513),
            (0.6678298582247859, 0.6784034836789066),
            (6.655859809196523, 7.620146925906556),
            (-1.7968666910690947, -1.9195271051726084),
            (1.3876777659361457, 3.4418110226843965),
            (1.1119961523010493, 1.1098697023176283),
            (0.36880635055395383, 0.36568107224283497),
        ],
        [
            (39.73209858759414, 43.1837950926693),
            (2.4357516465211226, 2.6473557586722274),
            (3.853960181328986, 4.240522316047459),
            (6.118644154569697, 6.650196813374412),
            (0.41579081923300265, 0.42802379232190546),
            (0.666621638187817, 0.6777993725928708),
            (5.030840231828804, 5.759126038575243),
            (-1.3641289510739587, -1.4515911593912494),
            (1.3876777659361457, 3.4418110226843965),
            (1.1121275677163354, 1.1098882525089127),
            (0.36899910181475915, 0.3657083875411644),
        ],
        [
            (66.96993898876686, 72.24683577064921),
            (1.4559115133279257, 1.5706300705700675),
            (2.308398929499505, 2.511343759151304),
            (3.657271250670334, 3.945445962855308),
            (0.41709992245301164, 0.4255895621993693),
            (0.6672394329375513, 0.6750886223354504),
            (8.52800260789338, 9.538108760800913),
            (-2.2941381156616028, -2.4388590292010117),
            (74.230758, 217.28581979999996),
            (1.1118895827252553, 1.1103366254618356),
            (0.36865000803761006, 0.3663683424948352),
        ],
        [
            (47.00679940154207, 50.29349174304145),
            (2.0914236883255035, 2.237655006065982),
            (3.3148783542022486, 3.574267147370152),
            (5.253687231856487, 5.621022464406043),
            (0.4161911843730053, 0.4241316111918161),
            (0.6652085885818193, 0.6726330330450323),
            (5.962331353029641, 6.599378899631642),
            (-1.6127864823050673, -1.7020823651272572),
            (74.230758, 217.28581979999996),
            (1.1120548261450574, 1.1106045094337738),
            (0.3688924150172197, 0.3667623835178804),
        ],
        [
            (38.96609040113202, 41.45117262081048),
            (2.5375639179672347, 2.699398346541439),
            (4.021027783046965, 4.308813073331832),
            (6.374398085984239, 6.7809285636780325),
            (0.4155621168009398, 0.4231081050767391),
            (0.6638051492894876, 0.6709101831463193),
            (4.928935986487294, 5.415723816660683),
            (-1.3383531855364628, -1.4053250976531044),
            (74.230758, 217.28581979999996),
            (1.112169103723246, 1.1107922725482504),
            (0.3690600145521761, 0.3670384583422468),
        ],
    ],
];

#[test]
fn dual_issue_use_threads_counts_occupied_issue_slots_not_bundles_twice() {
    let events = Events {
        cycles: 16,
        retired: 15,
        bundles: 5,
        ..Default::default()
    };
    let mut bits = Bits::of(&timing(), 32, &[0; 5], 1);
    bits.contexts = 5;
    let w = recant_core_model::report::Workload {
        name: "op_neg",
        how: "dual",
        runs: 5.0,
        units: (1.0, "op"),
        events: &events,
        bits,
    };
    assert!(
        (w.use_threads() - 3.125).abs() < 1e-12,
        "got {}",
        w.use_threads()
    );
    assert!((events.per_slot() - 1.5).abs() < 1e-12);
    let interrupted = Events {
        cycles: 6,
        retired: 0,
        bundles: 1,
        ..Default::default()
    };
    let w_interrupted = recant_core_model::report::Workload {
        events: &interrupted,
        ..w
    };
    assert_eq!(w_interrupted.use_threads(), 0.0);
    let fresh = Events::default();
    let w_fresh = recant_core_model::report::Workload {
        events: &fresh,
        ..w
    };
    assert_eq!(w_fresh.use_threads(), 0.0);
}
