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
            (114.15106604174439, 123.65372259876274),
            (0.49514077468309575, 0.5363594237272389),
            (0.9268633338870317, 1.0203302183980083),
            (2.0841141742069724, 2.2576090166980656),
            (0.41773860686971664, 0.42829175396018515),
            (0.7947535280211013, 0.8017990202305494),
            (20.674454472200484, 23.070884633260054),
            (0.0, 0.0),
            (48.4649568, 141.99494400000003),
            (1.183057314772145, 1.1806500459003715),
            (0.36676207206900524, 0.36343200585864865),
        ],
        [
            (52.06228364194462, 56.17839790937905),
            (1.0898495200728793, 1.1760144910484205),
            (2.036467295771724, 2.2364639264226893),
            (4.587323340499067, 4.950003302465829),
            (0.41649436505504545, 0.42811847198594366),
            (0.7922305536393732, 0.8001271111419688),
            (9.39572796403197, 10.47653341105862),
            (0.0, 0.0),
            (48.4649568, 141.99494400000003),
            (1.1833390231219285, 1.1806898341118055),
            (0.3671508843641218, 0.3634871567640734),
        ],
        [
            (39.021692981171775, 42.006464510668536),
            (1.457537565068115, 1.569024696840856),
            (2.7205174227482756, 2.983291599420112),
            (6.134971818351609, 6.604236163866201),
            (0.41572989095545365, 0.4280113376771988),
            (0.7906811951485224, 0.7990964104022256),
            (7.026841832222297, 7.831324847148001),
            (0.0, 0.0),
            (48.4649568, 141.99494400000003),
            (1.1835118879770326, 1.1807144294117844),
            (0.3673893798356487, 0.363521246738157),
        ],
        [
            (67.1675551073597, 71.78930277283621),
            (0.8528568691318567, 0.9115412925502083),
            (1.596298091075012, 1.7277574428255376),
            (3.589789369831445, 3.836800007825516),
            (0.41710168273758774, 0.42556112972196547),
            (0.7906820387960893, 0.7966158035435551),
            (12.142901681264963, 13.292746890331594),
            (0.0, 0.0),
            (48.4649568, 141.99494400000003),
            (1.1832015758680061, 1.1812760208844828),
            (0.36696120355943807, 0.3642992465424668),
        ],
        [
            (46.78490619454085, 49.63651365477879),
            (1.2334871144622672, 1.3086699318239572),
            (2.3078528637918527, 2.477052481667039),
            (5.191913311114016, 5.508367910153243),
            (0.416170214587658, 0.4240577714408633),
            (0.7878663783366309, 0.7935409272711138),
            (8.435466137533538, 9.152242857935406),
            (0.0, 0.0),
            (48.4649568, 141.99494400000003),
            (1.1834123412393, 1.1816197285118872),
            (0.36725204726308625, 0.3647750365208742),
        ],
        [
            (38.491276636911074, 40.62262015156916),
            (1.5071898309748735, 1.5906461242516325),
            (2.8191833301688267, 3.0078223737303107),
            (6.343964889512028, 6.695243662414925),
            (0.41550883735038524, 0.4229767400449682),
            (0.7858718798805027, 0.7913312900390621),
            (6.926923399049714, 7.467486044753501),
            (0.0, 0.0),
            (48.4649568, 141.99494400000003),
            (1.183561842098357, 1.1818664759698487),
            (0.3674582867791596, 0.36511643515696157),
        ],
    ],
    [
        [
            (68.98237302530804, 74.72490195717025),
            (0.1316963922634589, 0.14265963272080484),
            (0.245788508180714, 0.27053415095044236),
            (0.5407290340883815, 0.5857427381169632),
            (0.41773860686971664, 0.42829175396018515),
            (0.7921902273676265, 0.7993065784158766),
            (4.682665516250771, 5.537038244319134),
            (-67.31433889820516, -71.59641384995234),
            (24.612189599999997, 72.10996800000001),
            (1.040531334038691, 1.0387478476831598),
            (0.3686310147038192, 0.36583002278590415),
        ],
        [
            (31.46164109781217, 33.94904081869712),
            (0.2898756419232958, 0.31279360060732303),
            (0.5396066846700955, 0.5924620996731744),
            (1.1901933923092307, 1.2842916849769634),
            (0.4164943650550452, 0.4281184719859441),
            (0.78956003215227, 0.7975358470800178),
            (2.1126199422085024, 2.5121233853525693),
            (-30.76648531776675, -32.53756411214751),
            (24.612189599999997, 72.10996800000001),
            (1.0407400448328896, 1.038777325791333),
            (0.36895817067157766, 0.3658763967663192),
        ],
        [
            (23.58111119454511, 25.38483173945679),
            (0.38767245341649004, 0.41732554156635615),
            (0.7205070476684337, 0.7898771484252938),
            (1.591734957015489, 1.713486854978936),
            (0.4157298909554539, 0.428011337677199),
            (0.7879471242990463, 0.7964456288189947),
            (1.5728298059676604, 1.8767964400523818),
            (-23.090290365135598, -24.333981251856294),
            (24.612189599999997, 72.10996800000001),
            (1.0408681161563902, 1.0387955478447302),
            (0.3691588586189982, 0.3659050617790034),
        ],
        [
            (40.58987359714557, 43.382831495341264),
            (0.22684088753074572, 0.24244963405582162),
            (0.4232359419983387, 0.4580295864811197),
            (0.9313805177052292, 0.9954680928223232),
            (0.4171016827375873, 0.4255611297219657),
            (0.7881265589723041, 0.7941149961742526),
            (2.7400942600659755, 3.144836446344819),
            (-39.6517135375462, -41.76506608574086),
            (24.612189599999997, 72.10996800000001),
            (1.0406382135398213, 1.0392116171673902),
            (0.36879856563654423, 0.3665593046327942),
        ],
        [
            (28.272481046174764, 29.995729513008605),
            (0.3280800353841082, 0.34807698637864953),
            (0.6116636176068421, 0.6564103795717328),
            (1.3470558880765462, 1.4291608858684353),
            (0.41617021458765824, 0.42405777144086354),
            (0.785276144383259, 0.7910010453766303),
            (1.8930719362588837, 2.147835507802321),
            (-27.663149822174898, -28.95274936099255),
            (24.612189599999997, 72.10996800000001),
            (1.040794364424473, 1.0394662617029284),
            (0.3690432955810248, 0.36695945879125547),
        ],
        [
            (23.260576490952133, 24.54856387881804),
            (0.4008788476824667, 0.42307635856866826),
            (0.7469818088798139, 0.7968409829590614),
            (1.645958772053232, 1.737098995520026),
            (0.41550883735038546, 0.42297674004496844),
            (0.7832583813004148, 0.7887647805164577),
            (1.548421473468409, 1.7421592638436405),
            (-22.785044586265148, -23.73946186609495),
            (24.612189599999997, 72.10996800000001),
            (1.0409051259374036, 1.0396490708314374),
            (0.36921684380132236, 0.36724660829827105),
        ],
    ],
    [
        [
            (124.33963308503952, 134.69045038884568),
            (0.781198664762307, 0.8462305814272185),
            (1.2387149617028388, 1.3563863887939827),
            (1.9615917572393384, 2.1248870589871722),
            (0.41773860686971664, 0.42829175396018515),
            (0.6698105173069067, 0.6793422485354941),
            (13.77684966795307, 15.72252522841899),
            (-5.140147283997762, -5.467128077293278),
            (80.36069759999998, 235.4446080000001),
            (1.0909550911412949, 1.0891415993764115),
            (0.3689323427182314, 0.3662165087383873),
        ],
        [
            (56.70910899107469, 61.19260752942154),
            (1.7194887462412844, 1.8554338424989243),
            (2.72289594072614, 2.9729521796846337),
            (4.31764044594083, 4.658998915027862),
            (0.4164943650550452, 0.42811847198594366),
            (0.6678120988318748, 0.6783753025621804),
            (6.243724384567461, 7.137103575626593),
            (-2.3493399553908803, -2.4845801732061217),
            (80.36069759999998, 235.4446080000001),
            (1.09116731328998, 1.0891715734248533),
            (0.3692495705884793, 0.36626147053017966),
        ],
        [
            (42.50457885221705, 45.755756521329495),
            (2.299601361654914, 2.475498001423244),
            (3.63854019585156, 3.9656237611128424),
            (5.774304641612705, 6.215981534136119),
            (0.4157298909554539, 0.428011337677199),
            (0.666584946037263, 0.6777787590556981),
            (4.661531926928501, 5.3338958930652005),
            (-1.7631829302602877, -1.858151616548325),
            (80.36069759999998, 235.4446080000001),
            (1.0912975392879336, 1.0891901020464334),
            (0.3694441702228026, 0.3662892626694183),
        ],
        [
            (73.16260326657088, 78.19686557233715),
            (1.3455782304044492, 1.438166430691739),
            (2.1334048495630067, 2.2995117438440285),
            (3.3787502264678966, 3.6112394237662984),
            (0.4171016827375873, 0.4255611297219657),
            (0.6671943208913085, 0.6749883643653585),
            (8.080239483802876, 9.007985807785685),
            (-3.0278191984339595, -3.18919556398305),
            (80.36069759999998, 235.4446080000001),
            (1.091063768785244, 1.0896131713275217),
            (0.3690948085567882, 0.36692359129661956),
        ],
        [
            (50.96069858883209, 54.066826613767766),
            (1.9461101490503685, 2.0647283674219237),
            (3.0845703149094867, 3.298063213117428),
            (4.8866873424809985, 5.184537978832068),
            (0.4161702145876578, 0.4240577714408633),
            (0.6651500516661013, 0.6724920121459039),
            (5.601535863565932, 6.18261698363994),
            (-2.112368133634999, -2.210842421214686),
            (80.36069759999998, 235.4446080000001),
            (1.091222546755435, 1.0898721000077092),
            (0.3693321128689484, 0.36731157289477956),
        ],
        [
            (41.92682013375211, 44.248396968556726),
            (2.377939252234837, 2.5096107852762093),
            (3.7681612292944537, 4.005871902818461),
            (5.971011276394077, 6.301638817796252),
            (0.41550883735038524, 0.4229767400449682),
            (0.6637010011502151, 0.6706979145272502),
            (4.592959907745374, 5.032984151746149),
            (-1.739874252096107, -1.8127539010537606),
            (80.36069759999998, 235.4446080000001),
            (1.091335171722227, 1.0900579847205745),
            (0.36950039656528233, 0.3675899909456768),
        ],
    ],
];
