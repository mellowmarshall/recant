//! Dual issue on the core-model workloads (#404, part of #36): each
//! workload equal to the emulator with 2-wide bundles, forward and backward
//! in lockstep (the lifted kernels' runs are `lifted.rs`'s); and its energy
//! with the second lane priced [I], beside its single-issue rows, against
//! Baseline A's measured run as run, idle stopped (#363) and with a full
//! barrel, at every pick and η. Retired counts and passes stay the same;
//! cycles fall; the bits held every cycle rise by the second lane's.

mod support;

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
    (13_117, 12_257, 208, 2704),
    (8737, 7407, 328, 1421),
    (15_586, 13_771, 722, 4_742),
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
            (113.9947166786944, 121.81028446000366),
            (0.5026340778319381, 0.5370950670685174),
            (0.9408689847683706, 1.0217292845283852),
            (2.1156544958743364, 2.2607054385504184),
            (0.4177371759137958, 0.42828957061518946),
            (0.7948242792370732, 0.8018458300604896),
            (17.482190206787966, 19.368572122028823),
            (0.0, 0.0),
            (46.6699584, 136.73587200000003),
            (1.1445902466238853, 1.1423498498892235),
            (0.3672126674987337, 0.36401041609695217),
        ],
        [
            (51.378714646538626, 54.75314743940113),
            (1.11821882144333, 1.1916607961333028),
            (2.089299559460193, 2.2662016931149944),
            (4.706733548911708, 5.015860706801475),
            (0.4164639302347395, 0.42811020594212423),
            (0.7923298536303975, 0.8001960116838793),
            (7.844418008195171, 8.700826749983774),
            (0.0, 0.0),
            (46.6699584, 136.73587200000003),
            (1.1448585528123114, 1.1423881824068634),
            (0.3675953234562037, 0.364065311272296),
        ],
        [
            (38.50439647170278, 40.96569870619305),
            (1.494567453593659, 1.590104133822628),
            (2.7893245537103497, 3.023340243289222),
            (6.29083560394831, 6.692962351738996),
            (0.4156888877362781, 0.42800054817353117),
            (0.7908122420109474, 0.7991903661315476),
            (5.862819986054588, 6.507458542647396),
            (0.0, 0.0),
            (46.6699584, 136.73587200000003),
            (1.1450216633997299, 1.142411613361486),
            (0.3678278627121905, 0.36409886442512485),
        ],
        [
            (66.86098832044262, 70.63277277154256),
            (0.8668214144449886, 0.9157208341965277),
            (1.6224130984445766, 1.7356541369291096),
            (3.6485680208970557, 3.8543922612454806),
            (0.41709187959185634, 0.42550597458099637),
            (0.790743793164465, 0.7965884893115094),
            (10.23069178294098, 11.125834031656794),
            (0.0, 0.0),
            (46.6699584, 136.73587200000003),
            (1.1447262813922743, 1.142943755899334),
            (0.3674067015226017, 0.3648605227109858),
        ],
        [
            (46.29221140475269, 48.6034569608229),
            (1.2597046347824925, 1.322598297684999),
            (2.3568443928656606, 2.5032946307385515),
            (5.302266383423423, 5.566994277034695),
            (0.41613754550289017, 0.4239542212717242),
            (0.78789877215551, 0.7934526244331315),
            (7.059734431675439, 7.615494970424629),
            (0.0, 0.0),
            (46.6699584, 136.73587200000003),
            (1.1449272611550572, 1.143273926118696),
            (0.3676932858541839, 0.36533274056496645),
        ],
        [
            (38.26193548561345, 40.00297065115835),
            (1.5305363327617547, 1.6001804201206988),
            (2.8627863095607906, 3.025750775651638),
            (6.442233458331327, 6.735374797190729),
            (0.4154864745891642, 0.42288452940951116),
            (0.785962450764804, 0.7912923604314259),
            (5.821757931523818, 6.2450201314504215),
            (0.0, 0.0),
            (46.6699584, 136.73587200000003),
            (1.1450642357239966, 1.143501148671619),
            (0.3678885452130669, 0.3656575616360249),
        ],
    ],
    [
        [
            (68.88788989467973, 73.61089801707165),
            (0.13368944361632026, 0.14285529742666758),
            (0.24946139730265937, 0.27086138744678023),
            (0.5489122554690046, 0.5865461131038396),
            (0.41773717591379533, 0.42828957061518946),
            (0.7919607276199585, 0.7990640980244681),
            (4.602615534304133, 5.3762985890861135),
            (-67.7315655200813, -71.06363199603054),
            (24.525891599999994, 71.857128),
            (1.0393588419765627, 1.037582597038049),
            (0.368659983109606, 0.3658672806719703),
        ],
        [
            (31.048555061345485, 33.08775092466706),
            (0.2974212427555326, 0.316955168462952),
            (0.5534992620280244, 0.6002307443700556),
            (1.2211746924003495, 1.301378565856478),
            (0.41646393023473927, 0.428110205942124),
            (0.7892741574454634, 0.7972365925404048),
            (2.0511357025586565, 2.413120608021526),
            (-30.594141363419826, -31.952788395126067),
            (24.525891599999994, 71.857128),
            (1.039571562117505, 1.037612988057365),
            (0.3689937926239899, 0.3659151433718495),
        ],
        [
            (23.268504908697274, 24.75588890566794),
            (0.39752157708814373, 0.4229322012142535),
            (0.7385797424179084, 0.8003291520366509),
            (1.6321742358602442, 1.7365071033226032),
            (0.41568888773627766, 0.42800054817353117),
            (0.7876420128555033, 0.7961241140232598),
            (1.5265323726670617, 1.8038690605129193),
            (-22.958409293825845, -23.911306533257804),
            (24.525891599999994, 71.857128),
            (1.0397008804435128, 1.037631564729036),
            (0.3691966576945245, 0.36594439832022996),
        ],
        [
            (40.40461291421379, 42.683931461109225),
            (0.2305551448316439, 0.24356129882729483),
            (0.4300873529625044, 0.46004787043807993),
            (0.9466307969889061, 1.000032450340229),
            (0.41709187959185634, 0.42550597458099637),
            (0.7878733168178194, 0.7937822853563423),
            (2.684181348447855, 3.0474197762436366),
            (-39.77042437701356, -41.40750849868796),
            (24.525891599999994, 71.857128),
            (1.0394666938873762, 1.038053461206029),
            (0.3688292460008973, 0.36660852818186407),
        ],
        [
            (27.974741770009235, 29.371445354394652),
            (0.3350533104945602, 0.35178162075298225),
            (0.624535154044443, 0.6632500474872661),
            (1.3756872898188512, 1.4443716546104985),
            (0.41613754550289017, 0.4239542212717242),
            (0.7849562438206463, 0.7905708807031266),
            (1.8426878465682055, 2.070094137644652),
            (-27.58073301619744, -28.570081956938303),
            (24.525891599999994, 71.857128),
            (1.0396260358828644, 1.038315228763496),
            (0.36907925320921375, 0.36702031921036915),
        ],
        [
            (23.1219838575458, 24.17410488807456),
            (0.40708849595728813, 0.42561226842083516),
            (0.7584000546257254, 0.8014561029920779),
            (1.6714548168268477, 1.7475111264928638),
            (0.41548647458916466, 0.42288452940951116),
            (0.7829722239719743, 0.7883600335645276),
            (1.5141595615877979, 1.6885354979176508),
            (-22.821743923276035, -23.558209950912747),
            (24.525891599999994, 71.857128),
            (1.039734632892055, 1.0384953767271587),
            (0.3692495977468728, 0.3673035924639527),
        ],
    ],
    [
        [
            (128.0754869366322, 136.85644344445706),
            (0.768834826857848, 0.821546749629456),
            (1.2189878362646431, 1.3167096291826443),
            (1.9295834519153314, 2.061877216903087),
            (0.4177371759137958, 0.42828957061518946),
            (0.6698833035200862, 0.6794011653227194),
            (13.3965025963765, 15.132228418180047),
            (-5.689903734474238, -5.9698195660284155),
            (81.8450232, 239.79345600000005),
            (1.0835055017923132, 1.0817339957527394),
            (0.36909118100652005, 0.3664203166034554),
        ],
        [
            (57.725077865504076, 61.51632482565007),
            (1.71044028228629, 1.822777965673017),
            (2.7082515279865658, 2.9204500340232458),
            (4.292778043988426, 4.574717580696759),
            (0.4164639302347395, 0.42811020594212423),
            (0.6678658240072846, 0.6784259980939165),
            (5.996363418205064, 6.795621138430514),
            (-2.5701121457932947, -2.684247567884576),
            (81.8450232, 239.79345600000005),
            (1.0837176544105964, 1.0817643056909125),
            (0.3694104538122387, 0.3664660878485817),
        ],
        [
            (43.26050777611315, 46.02583314701677),
            (2.28610744891687, 2.4322414462758246),
            (3.616765146054468, 3.896157017625044),
            (5.737558899040317, 6.104318745519296),
            (0.4156888877362779, 0.42800054817353117),
            (0.6666384003893646, 0.6778311049852046),
            (4.474839475029619, 5.081552351939948),
            (-1.9286596696159002, -2.00870940004191),
            (81.8450232, 239.79345600000005),
            (1.0838466277242331, 1.0817828328013055),
            (0.3696044872959199, 0.3664940645017536),
        ],
        [
            (75.11974138539735, 79.35742137855206),
            (1.325899936920554, 1.400697047932781),
            (2.1020189675984957, 2.2394045552453155),
            (3.32767778956314, 3.515399862781543),
            (0.41709187959185634, 0.42550597458099637),
            (0.6672533536651852, 0.6749738256728184),
            (7.829979867252922, 8.649550127514507),
            (-3.3409811872324644, -3.4785071839525927),
            (81.8450232, 239.79345600000005),
            (1.08361306596167, 1.0822036036876077),
            (0.3692530721445306, 0.36712918689269536),
        ],
        [
            (52.01028336908291, 54.60701687260277),
            (1.9268585985108186, 2.0230614636979114),
            (3.0537987336950208, 3.2311933065329397),
            (4.835933982156456, 5.077379153742288),
            (0.41613754550289017, 0.4239542212717242),
            (0.6651714167061966, 0.6724093554862718),
            (5.393115868710718, 5.903931137880843),
            (-2.3169657246719164, -2.4000776413889544),
            (81.8450232, 239.79345600000005),
            (1.0837719828437085, 1.0824646728672924),
            (0.3694921936768001, 0.36752300320318954),
        ],
        [
            (42.988097705179314, 44.94418771617048),
            (2.3411258573518032, 2.4476542488951036),
            (3.709557205473087, 3.9066793641618762),
            (5.875641367157222, 6.1430010318087245),
            (0.41548647458916443, 0.42288452940951093),
            (0.6637534540736971, 0.6706424834531053),
            (4.441737458320965, 4.8320113953526285),
            (-1.9171788660010163, -1.9790469295661655),
            (81.8450232, 239.79345600000005),
            (1.0838802901235713, 1.0826443402086177),
            (0.3696551229844989, 0.36779391655016425),
        ],
    ],
];
