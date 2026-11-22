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
    (8737, 7407, 328, 1421),
    (15461, 13696, 702, 4754),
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
            (114.15183390488671, 123.65372259876274),
            (0.49514077468309575, 0.536355815807695),
            (0.9268633338870317, 1.0203233567578989),
            (2.0841141742069724, 2.257593830479024),
            (0.4177386138877557, 0.42829175396018515),
            (0.7947535422561662, 0.8017990202305494),
            (20.674593958240365, 23.070884633260054),
            (0.0, 0.0),
            (48.4649568, 141.99494400000003),
            (1.1830573131819437, 1.1806500459003715),
            (0.3667620698736953, 0.36343200585864865),
        ],
        [
            (52.06260123239869, 56.17839790937905),
            (1.0898495200728793, 1.1760073171660679),
            (2.036467295771724, 2.2364502914546613),
            (4.587323340499067, 4.949973106629291),
            (0.4164943790095106, 0.42811847198594366),
            (0.7922305819262916, 0.8001271111419688),
            (9.395785655868313, 10.47653341105862),
            (0.0, 0.0),
            (48.4649568, 141.99494400000003),
            (1.1833390199649854, 1.1806898341118055),
            (0.3671508800079635, 0.3634871567640734),
        ],
        [
            (39.0219160002462, 42.006464510668536),
            (1.457537565068115, 1.5690157295098919),
            (2.7205174227482756, 2.9832745622886034),
            (6.134971818351609, 6.604198419163031),
            (0.41572990839849266, 0.4280113376771988),
            (0.7906812304935227, 0.7990964104022256),
            (7.026882344711827, 7.831324847148001),
            (0.0, 0.0),
            (48.4649568, 141.99494400000003),
            (1.183511884034671, 1.1807144294117844),
            (0.3673893743973078, 0.363521246738157),
        ],
        [
            (67.16793428394786, 71.78930277283621),
            (0.8528568691318567, 0.9115361467150571),
            (1.596298091075012, 1.7277477203050244),
            (3.589789369831445, 3.836778348312657),
            (0.41710169480718173, 0.42556112972196547),
            (0.7906820753308523, 0.7966158035435551),
            (12.142970650355599, 13.292746890331594),
            (0.0, 0.0),
            (48.4649568, 141.99494400000003),
            (1.1832015731353849, 1.1812760208844828),
            (0.3669611997879114, 0.3642992465424668),
        ],
        [
            (46.78513757380298, 49.63651365477879),
            (1.2334871144622672, 1.3086634597027047),
            (2.3078528637918527, 2.477040287083798),
            (5.191913311114016, 5.508340668123645),
            (0.4161702297680663, 0.4240577714408633),
            (0.7878664241607773, 0.7935409272711138),
            (8.435508223510897, 9.152242857935406),
            (0.0, 0.0),
            (48.4649568, 141.99494400000003),
            (1.1834123378064156, 1.1816197285118872),
            (0.36725204252675314, 0.3647750365208742),
        ],
        [
            (38.491447877950876, 40.62262015156916),
            (1.5071898309748735, 1.5906390477733159),
            (2.8191833301688267, 3.0078090665954424),
            (6.343964889512028, 6.695213876565088),
            (0.4155088539483176, 0.4229767400449682),
            (0.785871929885336, 0.7913312900390621),
            (6.92695454638097, 7.467486044753501),
            (0.0, 0.0),
            (48.4649568, 141.99494400000003),
            (1.1835618383480475, 1.1818664759698487),
            (0.3674582816061842, 0.36511643515696157),
        ],
    ],
    [
        [
            (68.98283705095014, 74.72490195717025),
            (0.1316963922634589, 0.1426586730947514),
            (0.24575041866033576, 0.2704889503331641),
            (0.5407290340883815, 0.585738798011543),
            (0.4177386138877557, 0.4282917539601856),
            (0.7919637654813154, 0.79908640391004),
            (4.609017754516853, 5.457758006307395),
            (-67.82475142914693, -72.13881092457318),
            (24.525891599999994, 71.857128),
            (1.0393586015418588, 1.0375822270558037),
            (0.3686596057319105, 0.3658666979710754),
        ],
        [
            (31.461833020182517, 33.94904081869712),
            (0.2898756419232958, 0.31279169251477107),
            (0.5395233313187152, 0.5923634911733475),
            (1.1901933923092307, 1.2842838505858698),
            (0.4164943790095106, 0.42811847198594366),
            (0.7893383283446358, 0.7973205988204755),
            (2.0790027457168474, 2.4761007917541416),
            (-30.999753114248204, -32.7840608099668),
            (24.525891599999994, 71.857128),
            (1.0395664790574857, 1.037611587635818),
            (0.3689858176626857, 0.36591293791494284),
        ],
        [
            (23.581245966698507, 25.38483173945679),
            (0.38767245341649004, 0.41732315645651147),
            (0.7203959715008137, 0.7897459927817798),
            (1.5917349570154888, 1.713477062014069),
            (0.41572990839849266, 0.42801133767719923),
            (0.7877283366115189, 0.7962334127157169),
            (1.547620283053529, 1.8498593078197683),
            (-23.265349079457657, -24.518329594673414),
            (24.525891599999994, 71.857128),
            (1.0396940391856426, 1.037629737038543),
            (0.36918592689702123, 0.36594152007977354),
        ],
        [
            (40.59010273649358, 43.382831495341264),
            (0.22684088753074572, 0.2424482653785499),
            (0.4231703608073044, 0.4579541124141547),
            (0.9313805177052293, 0.9954624732033921),
            (0.41710169480718196, 0.4255611297219657),
            (0.7879033738038368, 0.7938965230112287),
            (2.6967388784739073, 3.0987289694925297),
            (-39.952330018506686, -42.08146810154191),
            (24.525891599999994, 71.857128),
            (1.0394650540752415, 1.03804414750776),
            (0.3688266727411367, 0.3665938728173883),
        ],
        [
            (28.272620870454325, 29.995729513008605),
            (0.3280800353841082, 0.34807526493888363),
            (0.6115688889688999, 0.6563029547155811),
            (1.3470558880765462, 1.429153817850505),
            (0.41617022976806606, 0.42405777144086354),
            (0.7850559729526243, 0.7907850251869761),
            (1.8628540513874057, 2.1159254653991955),
            (-27.872856261493983, -29.172088371303104),
            (24.525891599999994, 71.857128),
            (1.0396205818751854, 1.0382977767846824),
            (0.36907069715094387, 0.36699287166359684),
        ],
        [
            (23.260679973238325, 24.54856387881804),
            (0.4008788476824667, 0.4230744763834154),
            (0.7468661670974522, 0.7967112104375565),
            (1.6459587720532318, 1.7370912675010854),
            (0.4155088539483176, 0.4229767400449682),
            (0.7830403393738181, 0.7885505216023032),
            (1.523549190710834, 1.7160261085612105),
            (-22.95776004312326, -23.919306274171426),
            (24.525891599999994, 71.857128),
            (1.039730901551708, 1.038479857059763),
            (0.36924374538184024, 0.36727919246713925),
        ],
    ],
    [
        [
            (127.55352183742583, 138.17095412520638),
            (0.7615203981630813, 0.8249086225475518),
            (1.2074129064636994, 1.322100460947086),
            (1.9112668816642044, 2.07035889580562),
            (0.41773861388775524, 0.42829175396018515),
            (0.6698912547970697, 0.679418924792899),
            (13.637575844275418, 15.59577813524524),
            (-5.540769659714005, -5.89319572038935),
            (82.05213839999999, 240.40027200000003),
            (1.0862751721428727, 1.0844874328102974),
            (0.3690287356233446, 0.3663401369439936),
        ],
        [
            (58.174870398868606, 62.77387107504735),
            (1.6761751059482615, 1.8086847341226968),
            (2.6541534597058454, 2.8978813152803995),
            (4.206870854144657, 4.539444038582455),
            (0.41649437900951036, 0.42811847198594344),
            (0.6679126686704933, 0.6784701902350918),
            (6.178997802609736, 7.079339112524124),
            (-2.5324455732577626, -2.6782100285003225),
            (82.05213839999999, 240.40027200000003),
            (1.0864843796123347, 1.0845169812327333),
            (0.36934278649916785, 0.3663846471476937),
        ],
        [
            (43.60317871741633, 46.93812008959095),
            (2.241674779457853, 2.4131268199942544),
            (3.5467344530384155, 3.865550269968513),
            (5.626164152364808, 6.056475156064011),
            (0.41572990839849244, 0.428011337677199),
            (0.6666976416166999, 0.6778848590006015),
            (4.6124626026360795, 5.290619944742604),
            (-1.9006032102716632, -2.0029622499531055),
            (82.05213839999999, 240.40027200000003),
            (1.0866127558416514, 1.0845352467512763),
            (0.36953543804246336, 0.3664121601599346),
        ],
        [
            (75.0536043039039, 80.21753208589091),
            (1.3116833348517671, 1.4019313392858206),
            (2.0795052610600573, 2.2414020796457628),
            (3.2920679776671804, 3.5185727731095113),
            (0.41710169480718196, 0.4255611297219657),
            (0.6672789291476409, 0.6750694270058399),
            (7.997486802605716, 8.930762124560099),
            (-3.2638034542990293, -3.4377379464017666),
            (82.05213839999999, 240.40027200000003),
            (1.0863823057357465, 1.0849523085259563),
            (0.36918957385727413, 0.36704012052116464),
        ],
        [
            (52.27782036475529, 55.463954557873066),
            (1.8970879526848325, 2.0127082434932064),
            (3.006674072177266, 3.2147608990226604),
            (4.761318783208992, 5.0515030424927545),
            (0.4161702297680663, 0.42405777144086354),
            (0.6652435701916992, 0.6725817886273289),
            (5.5430824925344435, 6.127837998403106),
            (-2.277001729443679, -2.3831391748934707),
            (82.05213839999999, 240.40027200000003),
            (1.0865388285677573, 1.085207560466246),
            (0.3694245024761704, 0.3674242094206863),
        ],
        [
            (43.01043241710167, 45.39180921888644),
            (2.3180393513863398, 2.446383216509183),
            (3.6730318931645507, 3.904727248623865),
            (5.8178242544598335, 6.139942190454421),
            (0.41550885394831716, 0.42297674004496844),
            (0.6638008040082497, 0.6707939186413745),
            (4.544393842229569, 4.987337836725425),
            (-1.8754755103646075, -1.9540265713142306),
            (82.05213839999999, 240.40027200000003),
            (1.0866498540448875, 1.0853908056501886),
            (0.3695911020684266, 0.3676998351671805),
        ],
    ],
];
