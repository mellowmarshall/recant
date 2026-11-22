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
            (114.09885587139472, 124.28828678079448),
            (0.4926127922897791, 0.5366048549076621),
            (0.9221381672573568, 1.0207969860757449),
            (2.0734735560081807, 2.25864206957528),
            (0.4177381294628246, 0.42829249054558716),
            (0.7947525596712517, 0.8018061399320866),
            (20.664970243172974, 23.189326807763507),
            (0.0, 0.0),
            (48.4649568, 141.99494400000003),
            (1.1830574229466364, 1.1806498767502869),
            (0.36676222140637305, 0.36343177138980276),
        ],
        [
            (52.76799046003507, 57.2360048794322),
            (1.0697112792720727, 1.1602867470644118),
            (1.9989583071691426, 2.2065709171307106),
            (4.50255877405144, 4.88380311084083),
            (0.4165249582883599, 0.42812433972229513),
            (0.7922925692681966, 0.8001836282607813),
            (9.523923008105145, 10.673937035231075),
            (0.0, 0.0),
            (48.4649568, 141.99494400000003),
            (1.183332101827649, 1.1806884869326197),
            (0.36714133385059644, 0.36348528948403835),
        ],
        [
            (39.61184267463293, 42.85255008671087),
            (1.4287597791989275, 1.5456488733155702),
            (2.6670333920169327, 2.9388791067414664),
            (6.013842243695486, 6.505844175902797),
            (0.4157753610510857, 0.42801972274230593),
            (0.7907733326992847, 0.7991769981075196),
            (7.134045367775116, 7.989247746485937),
            (0.0, 0.0),
            (48.4649568, 141.99494400000003),
            (1.183501610828159, 1.1807125045360016),
            (0.36737520276800306, 0.3635185788420272),
        ],
        [
            (67.55376746605901, 72.55319205276913),
            (0.8438774128017598, 0.9063299101824592),
            (1.579505283788797, 1.7179108988012914),
            (3.5519936293650987, 3.8148645979074196),
            (0.41711390607333465, 0.4255965954796115),
            (0.7907190396078314, 0.796688371119028),
            (12.213150520471022, 13.435522891448677),
            (0.0, 0.0),
            (48.4649568, 141.99494400000003),
            (1.1831988084176963, 1.1812679045452537),
            (0.3669573839530531, 0.364288007853816),
        ],
        [
            (47.292902247013856, 50.40040293471172),
            (1.2147918753608316, 1.2946128719318744),
            (2.2729163317280006, 2.4505652802358298),
            (5.11322253306927, 5.449199852770943),
            (0.41620318552522395, 0.4241316111918161),
            (0.7879659105127235, 0.7936919002075666),
            (8.527866425105056, 9.295018859052501),
            (0.0, 0.0),
            (48.4649568, 141.99494400000003),
            (1.1834048850642123, 1.1816028620978067),
            (0.3672417599516482, 0.36475169502244587),
        ],
        [
            (39.04882605443682, 41.38650943150209),
            (1.4793709554398111, 1.5679344601716487),
            (2.7672249022094726, 2.96511029995888),
            (6.226871497536322, 6.599647210962878),
            (0.4155621077258518, 0.423086615015283),
            (0.7860323810062617, 0.791555820522746),
            (7.028337034576831, 7.6102620458705905),
            (0.0, 0.0),
            (48.4649568, 141.99494400000003),
            (1.183549805230625, 1.181841412245577),
            (0.3674416836006693, 0.3650817636092727),
        ],
    ],
    [
        [
            (68.95082201512774, 75.1083740054944),
            (0.1310240053829431, 0.14272491193565315),
            (0.24453630370146448, 0.2706578198952889),
            (0.5379682970462637, 0.5860107664675072),
            (0.4177381294628246, 0.42829249054558716),
            (0.7921892169754925, 0.7993141249800026),
            (4.680504376797857, 5.565485719481838),
            (-67.28360597693344, -71.96373845563694),
            (24.612189599999997, 72.10996800000001),
            (1.0405314141825137, 1.0387477223640187),
            (0.3686311403551399, 0.3658298256323764),
        ],
        [
            (31.88810519192949, 34.58816089923752),
            (0.2845193194477403, 0.30861037182261436),
            (0.5296821143066739, 0.5845557917573921),
            (1.1682009973112042, 1.2671158670122533),
            (0.41652495828835967, 0.42812433972229513),
            (0.7896246277654617, 0.7975956587225357),
            (2.141831316861112, 2.5595358439570646),
            (-31.181891587005662, -33.14977178828869),
            (24.612189599999997, 72.10996800000001),
            (1.0407349170160285, 1.0387763276993771),
            (0.3689501343468067, 0.36587482664426263),
        ],
        [
            (23.937743223546228, 25.896127803888998),
            (0.38001820482682785, 0.4111080943637141),
            (0.7063693352465805, 0.7781432011510079),
            (1.5603075627230123, 1.6879587887760703),
            (0.4157753610510859, 0.42801972274230593),
            (0.7880429922474506, 0.7965308314797077),
            (1.5972579159913987, 1.914726406935972),
            (-23.437675250995888, -24.82374739276917),
            (24.612189599999997, 72.10996800000001),
            (1.0408605020693205, 1.0387941217515606),
            (0.3691469287144409, 0.36590281843589945),
        ],
        [
            (40.82326471576235, 43.84445570162854),
            (0.22445255260939345, 0.24106352268784306),
            (0.4187872990947988, 0.45542161185601776),
            (0.9215743110741559, 0.9897768916567925),
            (0.4171139060733342, 0.4255965954796117),
            (0.7881640313949285, 0.7941885143295504),
            (2.7561437191400953, 3.179215789053182),
            (-39.8788739762966, -42.20687011073212),
            (24.612189599999997, 72.10996800000001),
            (1.0406361632038887, 1.0392056039710909),
            (0.36879535172659916, 0.3665498529905906),
        ],
        [
            (28.579466993850996, 30.457353719295888),
            (0.3231075191462006, 0.34433812226509813),
            (0.6024153543466583, 0.6494003744027493),
            (1.326639353833652, 1.4138095740673957),
            (0.4162031855252242, 0.4241316111918163),
            (0.7853768669415853, 0.7911538819313597),
            (1.9141822442807168, 2.182214850510677),
            (-27.96194038017739, -29.394553385983833),
            (24.612189599999997, 72.10996800000001),
            (1.040788840327564, 1.0394537657911789),
            (0.36903463910572376, 0.3669398270085269),
        ],
        [
            (23.597507920797383, 25.010188085105327),
            (0.39347964783442596, 0.4170355629514061),
            (0.7332349123687231, 0.7855431512354902),
            (1.61557857622483, 1.7122962387921647),
            (0.41556210772585134, 0.4230866150152832),
            (0.7834207130658426, 0.7889919613656469),
            (1.57159102347586, 1.7765386065520001),
            (-23.112981192790908, -24.181265891086237),
            (24.612189599999997, 72.10996800000001),
            (1.0408962081178714, 1.0396305017339922),
            (0.36920287215864644, 0.36721744528623557),
        ],
    ],
    [
        [
            (124.28276288969494, 135.38165267279),
            (0.7772101900270855, 0.8466178056677598),
            (1.2323975784477654, 1.3570068712042296),
            (1.9515766874274252, 2.1258593800019296),
            (0.4177381294628246, 0.4282924905455867),
            (0.6698097502589344, 0.6793463643194768),
            (13.7705150976956, 15.803265870921718),
            (-5.137800507005076, -5.495177117143615),
            (80.36069759999998, 235.4446080000001),
            (1.0909551726334583, 1.0891414719488985),
            (0.36893246455571416, 0.3662163175887778),
        ],
        [
            (57.47780375556239, 62.344611335995694),
            (1.6877160310284829, 1.8306197023023412),
            (2.6727026755981806, 2.933217889747052),
            (4.237859080357583, 4.596690548323972),
            (0.41652495828835967, 0.4281243397222949),
            (0.6678612188488584, 0.6784080035442637),
            (6.329346580212772, 7.271671313131177),
            (-2.3810605284743205, -2.5313285729567063),
            (80.36069759999998, 235.4446080000001),
            (1.0911620992026274, 1.0891705585409786),
            (0.3692417780934911, 0.36625994822049557),
        ],
        [
            (43.14740242710486, 46.67735956658863),
            (2.2541977733315455, 2.438617253443318),
            (3.5669298958894706, 3.906592682235689),
            (5.66029612032151, 6.123373885785545),
            (0.4157753610510857, 0.42801972274230593),
            (0.6666579209816137, 0.6778254132657806),
            (4.733133775200675, 5.441550083068858),
            (-1.7897093658872765, -1.8955503363487842),
            (80.36069759999998, 235.4446080000001),
            (1.091289797101314, 1.0891886519606448),
            (0.36943260219791907, 0.3662870876369124),
        ],
        [
            (73.58328705550738, 79.02893588125322),
            (1.3314110689545509, 1.429944274175025),
            (2.11095863427198, 2.286394932519015),
            (3.3431764494286647, 3.590593568649757),
            (0.41711390607333465, 0.4255965954796117),
            (0.6672211740827061, 0.6750472748929188),
            (8.127206194350807, 9.105412318963108),
            (-3.0451652517620658, -3.2229318792509236),
            (80.36069759999998, 235.4446080000001),
            (1.0910616839544198, 1.0896070569650897),
            (0.3690916921780678, 0.36691442723974443),
        ],
        [
            (51.514035889686056, 54.89889692268387),
            (1.9166141015216607, 2.042550116347354),
            (3.037866380742835, 3.262751520333159),
            (4.812622695018939, 5.12884833615827),
            (0.4162031855252242, 0.42413161119181586),
            (0.6652223429891531, 0.6726145875273302),
            (5.663312507991131, 6.280043494817369),
            (-2.135183888797109, -2.244578736482557),
            (80.36069759999998, 235.4446080000001),
            (1.0912169297210115, 1.089859393864496),
            (0.3693237190130563, 0.3672925381705807),
        ],
        [
            (42.534133691179406, 45.08046727747282),
            (2.334048565920246, 2.473777901860035),
            (3.6986958800720404, 3.948898569856776),
            (5.860801655745948, 6.211662359927276),
            (0.4155621077258511, 0.423086615015283),
            (0.6638176389348613, 0.6708802276841344),
            (4.660762663196498, 5.130410662923585),
            (-1.7649156100734296, -1.846490216321633),
            (80.36069759999998, 235.4446080000001),
            (1.0913261038691244, 1.0900391032162704),
            (0.3694868487074652, 0.3675617145686907),
        ],
    ],
];
