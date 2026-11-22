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
    (15006, 13351, 660, 4656),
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
            (114.19509066286771, 123.86524399277332),
            (0.49429523590630575, 0.5361526458326862),
            (0.9252829069798314, 1.0199369625012207),
            (2.0805551876729362, 2.256738660704408),
            (0.41773900908915595, 0.42829200032721726),
            (0.7947543438644138, 0.8018014015577624),
            (20.682451756767577, 23.110365358094533),
            (0.0, 0.0),
            (48.4649568, 141.99494400000003),
            (1.1830572236341488, 1.1806499893244589),
            (0.366761946250888, 0.3634319274354678),
        ],
        [
            (52.19446409474033, 56.38991930338963),
            (1.085761440277849, 1.1730362800328051),
            (2.028853306497732, 2.230803411115999),
            (4.5701160623233505, 4.937467611388081),
            (0.41650015820023834, 0.42811966314135086),
            (0.7922422968671219, 0.800138583611701),
            (9.419739180216053, 10.5160141358931),
            (0.0, 0.0),
            (48.4649568, 141.99494400000003),
            (1.183337712523787, 1.1806895606341128),
            (0.3671490759124907, 0.36348677770613036),
        ],
        [
            (39.1723889221244, 42.217985904679125),
            (1.4502349813237816, 1.562988668414344),
            (2.7069463140883543, 2.971823648369649),
            (6.104234260331591, 6.578829707676722),
            (0.4157416320943057, 0.4280134654517409),
            (0.7907049864031517, 0.7991168588330981),
            (7.054216476050093, 7.870805571982489),
            (0.0, 0.0),
            (48.4649568, 141.99494400000003),
            (1.1835092343018805, 1.1807139409617449),
            (0.36738571918129126, 0.3635205697425836),
        ],
        [
            (67.23367675779119, 71.94208062882281),
            (0.8510457226819554, 0.9106448278972784),
            (1.5929110244874105, 1.7260636608005722),
            (3.5821660106156346, 3.8330266674234004),
            (0.41710378540203696, 0.42556828312621353),
            (0.7906884035987742, 0.796630440239257),
            (12.15492866353152, 13.321302090555017),
            (0.0, 0.0),
            (48.4649568, 141.99494400000003),
            (1.1832010998128362, 1.18127438385724),
            (0.3669605465142729, 0.36429697976454367),
        ],
        [
            (46.87996888947703, 49.789291510765366),
            (1.2297021737447662, 1.306016225060746),
            (2.300779900336233, 2.47205239819476),
            (5.175981986122803, 5.497198101157132),
            (0.41617643887642664, 0.4240727206521806),
            (0.7878851673804614, 0.7935714920123529),
            (8.452757256837842, 9.180798058158826),
            (0.0, 0.0),
            (48.4649568, 141.99494400000003),
            (1.1834109336783827, 1.1816163139531592),
            (0.3672501052561796, 0.36477031115308356),
        ],
        [
            (38.5981153430595, 40.77539800755574),
            (1.5015426701329744, 1.5862432519262712),
            (2.808636134086538, 2.9995427592520927),
            (6.320195229333747, 6.676711380103129),
            (0.41551916431987035, 0.422999044383944),
            (0.7859029925689598, 0.7913768681508504),
            (6.946356477562485, 7.496041244976916),
            (0.0, 0.0),
            (48.4649568, 141.99494400000003),
            (1.1835595087001838, 1.1818613883802211),
            (0.3674550682085489, 0.3651093974309232),
        ],
    ],
    [
        [
            (69.00897744471413, 74.85272597327828),
            (0.13147149782511788, 0.1426046344170803),
            (0.2453696841820493, 0.270429958705675),
            (0.5398056454493615, 0.5855169219109279),
            (0.4177390090891562, 0.42829200032721726),
            (0.7921910786324657, 0.7993091025101564),
            (4.684487830657561, 5.546520736040022),
            (-67.3402534892884, -71.71885538518055),
            (24.612189599999997, 72.10996800000001),
            (1.0405312665167892, 1.0387478057674564),
            (0.3686309088414199, 0.36582995684363806),
        ],
        [
            (31.541518768845695, 34.07686483480517),
            (0.2887883039624195, 0.3120014629644337),
            (0.5375921288580098, 0.5909649940748115),
            (1.1857289176550116, 1.2810392661738141),
            (0.41650015820023856, 0.42811966314135064),
            (0.7895722637090432, 0.7975479880481053),
            (2.1180912974928656, 2.521605877073458),
            (-30.844291833666322, -32.66000564737573),
            (24.612189599999997, 72.10996800000001),
            (1.040739073842931, 1.0387771231784302),
            (0.3689566489402638, 0.365876078031415),
        ],
        [
            (23.67217791842828, 25.51265575556484),
            (0.38573012916750044, 0.4157200927566109),
            (0.7169198285396899, 0.7868473449625333),
            (1.5837600148246542, 1.7068950815123156),
            (0.4157416320943059, 0.4280134654517409),
            (0.7879718782062568, 0.7964672476357597),
            (1.579067574226305, 1.8862789317732802),
            (-23.17899581195269, -24.45642278708452),
            (24.612189599999997, 72.10996800000001),
            (1.040866150113676, 1.0387951859640978),
            (0.36915577820049905, 0.3659044925163446),
        ],
        [
            (40.62983142244916, 43.475156336598715),
            (0.22635916300812806, 0.24221119447132541),
            (0.422338668406633, 0.457580970026993),
            (0.9294026166303795, 0.9944890894950705),
            (0.4171037854020374, 0.4255682831262133),
            (0.7881330048729673, 0.7941298244939647),
            (2.7428420145036885, 3.1517123148864914),
            (-39.69060463666459, -41.85342689073909),
            (24.612189599999997, 72.10996800000001),
            (1.0406378608422435, 1.039210404334131),
            (0.3687980127825532, 0.3665573982900612),
        ],
        [
            (28.329928168748992, 30.08805435426606),
            (0.3270733256504067, 0.3473711596224836),
            (0.6097913178387648, 0.655087090794512),
            (1.34292246291162, 1.4262628488490778),
            (0.41617643887642686, 0.4240727206521804),
            (0.7852951579257361, 0.7910319869532185),
            (1.8970223661130483, 2.15471137634399),
            (-27.719063318996238, -29.0411101659908),
            (24.612189599999997, 72.10996800000001),
            (1.040793321597176, 1.0394637319402695),
            (0.3690416614370151, 0.36695548442942383),
        ],
        [
            (23.325139948277858, 24.640888720075495),
            (0.3993768289689289, 0.42190529282233014),
            (0.744191346708665, 0.7946509697894424),
            (1.6397916697188784, 1.732290744975055),
            (0.4155191643198701, 0.422999044383944),
            (0.7832898482856587, 0.7888108956207041),
            (1.552861267802373, 1.7490351323853097),
            (-22.84788443801389, -23.8278226710932),
            (24.612189599999997, 72.10996800000001),
            (1.0409033971800332, 1.039645301561295),
            (0.36921413535747627, 0.3672406886941517),
        ],
    ],
    [
        [
            (124.38758712898318, 134.92085115016044),
            (0.7798646325088417, 0.8459043416518127),
            (1.2366019832293704, 1.3558636268613637),
            (1.9582419989891946, 2.124067870113476),
            (0.4177390090891562, 0.42829200032721726),
            (0.6698111635516248, 0.6793436251439104),
            (13.78219109958785, 15.749438775919904),
            (-5.142126131553171, -5.476477757243384),
            (80.36069759999998, 235.4446080000001),
            (1.090955022483403, 1.0891415567555176),
            (0.36893224006902536, 0.36621644480426196),
        ],
        [
            (56.853087225983366, 61.42300829073631),
            (1.7130388583697727, 1.850735028368199),
            (2.7127070316121333, 2.965428133430132),
            (4.301444761725566, 4.647200181257067),
            (0.41650015820023834, 0.42811966314135086),
            (0.6678214001502167, 0.6783819406506482),
            (6.259761611783692, 7.164017123127501),
            (-2.3552812891085484, -2.4939298531562373),
            (80.36069759999998, 235.4446080000001),
            (1.0911663259640672, 1.0891713674031873),
            (0.36924809502777123, 0.36626116150118393),
        ],
        [
            (42.66872517739111, 45.98615728264428),
            (2.2880798531020394, 2.4659747757299524),
            (3.6203694056566493, 3.95038109448377),
            (5.7453741054664915, 6.1920686911360905),
            (0.4157416320943059, 0.4280134654517409),
            (0.666603789208863, 0.6777905973507978),
            (4.679815606508238, 5.360809440566115),
            (-1.7699565102878965, -1.8675012964984374),
            (80.36069759999998, 235.4446080000001),
            (1.0912955401684785, 1.0891897340775145),
            (0.3694411832447, 0.366288710740994),
        ],
        [
            (73.23462661281472, 78.36327963412036),
            (1.3427207295467238, 1.4367520511340797),
            (2.1288774995801134, 2.2972554075799345),
            (3.3715750348275924, 3.607687913238875),
            (0.4171037854020372, 0.42556828312621353),
            (0.6671989401412204, 0.6750002464832343),
            (8.08828043937257, 9.02747111002117),
            (-3.0307889368400267, -3.195942827036626),
            (80.36069759999998, 235.4446080000001),
            (1.0910634101538752, 1.089611938089532),
            (0.36909427248000704, 0.36692174295796165),
        ],
        [
            (51.06424611596702, 54.23324067555099),
            (1.9401385329244116, 2.0605415335231845),
            (3.0751149965804396, 3.291397223703015),
            (4.871692599788192, 5.174024828675576),
            (0.41617643887642686, 0.42407272065218016),
            (0.6651636985109912, 0.6725168278123219),
            (5.6130962965153275, 6.202102285875424),
            (-2.1166377084912478, -2.2175896842682623),
            (80.36069759999998, 235.4446080000001),
            (1.0912214863835912, 1.0898695276842738),
            (0.3693305283012547, 0.3673077194035157),
        ],
        [
            (42.043194741387566, 44.41481103033994),
            (2.369029554760996, 2.502664239652103),
            (3.7540601995682734, 3.994827583839473),
            (5.948639004253162, 6.284196024749902),
            (0.41551916431987035, 0.422999044383944),
            (0.6637236114633507, 0.6707349229533717),
            (4.6059524039044515, 5.052469453981633),
            (-1.744672725921746, -1.8195011641073369),
            (80.36069759999998, 235.4446080000001),
            (1.091333413880209, 1.0900541520361573),
            (0.3694977702728255, 0.3675842513111891),
        ],
    ],
];
