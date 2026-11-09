//! The read-only data region (#392, `recant_core_model::mem::Rom`): a
//! range of data addresses taken as an unclocked ROM for constant tables,
//! priced as IMEM is. Its place in the data memory is a model assumption
//! [I]; PISA-T's semantics are unchanged. An EXCH into it stops the run;
//! an MXOR from it is a ROM word read, not a data-bank access, priced at
//! the set's `memory` class [I] (an upper bound) and kept apart; its words
//! are not held bits; its leakage is left out (no figure exists).
//!
//! Then #388's table crc32 with its two tables in the region, against
//! Baseline A's measured table-driven crc32 (#341) on the whole run and on
//! #341's loop basis, next to #388's rows with the tables in the data
//! banks; and the break-even ROM read energy: the largest ROM word-read
//! energy at which the table form still wins, computed here.

mod support;

use recant_core_model::energy::{Baseline, Gating, Hold, Ledger, Prices, Tables};
use recant_core_model::events::Bits;
use recant_core_model::invariants::Invariant;
use recant_core_model::lockstep::there_and_back_on;
use recant_core_model::mem::Rom;
use recant_core_model::pipeline::{Core, UnFetch};
use recant_core_model::report::{Row, Workload};
use recant_emu::asm::assemble;
use recant_emu::machine::Machine;
use recant_energy::measured::Table;
use recant_mir::wf;
use support::crc_table::{
    AGAINST_TABLE, STEP_AGAINST_TABLE, TABLES, baseline_inputs, compiled, module, near, on_core,
};
use support::{table_loop, timing};

/// A program that reads data word 2, exchanges word 1 and reads word 3.
const PROG: &str = "
.mem 4
.data 0, 5, 6, 7, 8
        ADDI r1, 2
        MXOR r2, [r1]       ; r2 = 7
        ADDI r1, -1
        EXCH r3, [r1]       ; r3 = 6, word 1 = 0
        ADDI r1, 2
        MXOR r4, [r1]       ; r4 = 8
        HALT
";

fn machine() -> Machine {
    assemble(PROG).unwrap_or_else(|e| panic!("{e}")).machine
}

/// The program on a core with the region `rom`, in lockstep with the
/// emulator there and back.
fn run(rom: Rom) -> Result<recant_core_model::lockstep::Lockstep, String> {
    let core = Core::new(timing(), UnFetch::Carried, vec![machine()]).with_rom(rom);
    there_and_back_on(core, 100)
}

#[test]
fn an_exch_into_the_read_only_region_stops_the_run() {
    for rom in [1..2, 0..4, 1..3] {
        let mut core = Core::new(timing(), UnFetch::Carried, vec![machine()]).with_rom(rom.clone());
        let v = core
            .run(100, |_, _| {})
            .expect_err("the EXCH at 1 stops it");
        assert_eq!(v.invariant, Invariant::ReadOnly, "{rom:?}: {v}");
        assert!(v.detail.contains("EXCH into the read-only region"), "{v}");
        // stopped before the write: word 1 kept, only the MXOR at 2 made
        assert_eq!(core.threads[0].m.mem[1], 6, "{rom:?}");
        let e = &core.events;
        assert_eq!(e.mem_accesses + e.rom_reads, 1, "{rom:?}");
    }
    // the region's edges: an EXCH just outside it runs
    for rom in [2..4, 0..1, 0..0] {
        run(rom.clone()).unwrap_or_else(|e| panic!("{rom:?}: {e}"));
    }
}

#[test]
fn a_rom_read_is_counted_apart_and_not_held() {
    let banked = run(0..0).expect("equal to the emulator");
    let rom = run(2..4).expect("equal to the emulator");
    let (b, r) = (&banked.events, &rom.events);
    // both legs: two MXORs from the region and the EXCH each way
    assert_eq!((b.mem_accesses, b.rom_reads), (6, 0));
    assert_eq!((r.mem_accesses, r.rom_reads), (2, 4));
    assert_eq!(r.mem_accesses + r.rom_reads, rom.emu_mem);
    assert_eq!(r.mem_ticks, b.mem_ticks);
    // the same run otherwise: cycles, passes, contexts
    assert_eq!(
        (r.cycles, r.passes, r.live_contexts),
        (b.cycles, b.passes, b.live_contexts)
    );
    // the data words a thread reaches leave the region's out
    let touched = |rom: Rom| {
        let mut core = Core::new(timing(), UnFetch::Carried, vec![machine()]).with_rom(rom);
        core.run(100, |_, _| {}).expect("runs");
        core.threads[0].touched
    };
    assert_eq!((touched(0..0), touched(2..4), touched(3..4)), (4, 2, 3));
}

#[test]
fn rom_reads_are_priced_at_the_memory_class_and_the_break_even_is_computed() {
    let t = Tables::committed().expect("the committed tables");
    let p = Prices::at(&t, 10e6, "stage2-10MHz").expect("the 10 MHz prices");
    let rom = run(2..4).expect("equal");
    let e = &rom.events;
    let bits = Bits::of(&timing(), 32, &[2], 8);
    let class = |n: u64| (n as f64 * 1.14 * 15.14e-12, n as f64 * 1.29 * 39.20e-12);
    let eq = |a: (f64, f64), b: (f64, f64)| {
        let c = |x: f64, y: f64| (x - y).abs() <= 1e-9 * y.abs();
        c(a.0, b.0) && c(a.1, b.1)
    };
    assert!(eq(p.memory_class(), class(1)), "{:?}", p.memory_class());
    let eta = p.etas()[0];
    let l = Ledger::of(e, &bits, &p, eta, Gating::Clocked, Hold::All);
    assert!(eq(l.rom_reads, class(4)) && eq(l.memory, class(2)));
    // a baseline 40 times the core: the break-even is what is left, per read
    let w = Workload {
        name: "rom",
        how: "one run",
        runs: 2.0,
        units: (1.0, "run"),
        events: e,
        bits,
    };
    let row = w.row(
        &Baseline::crc32_table().expect("row"),
        &p,
        eta,
        Gating::Clocked,
        Hold::All,
    );
    let b = Baseline {
        energy: 40.0 * row.run.1,
        ..Baseline::crc32_table().expect("row")
    };
    let row = w.row(&b, &p, eta, Gating::Clocked, Hold::All);
    assert_eq!(w.rom_reads_per_run(), 2.0);
    let be = w.rom_break_even(&b, &row).expect("it reads the ROM");
    assert!(eq(
        be,
        ((b.energy - row.run.1) / 2.0, (b.energy - row.run.0) / 2.0)
    ));
    // at the break-even, M is 1 at each end; just above it, under 1
    let m = w.m_with_rom(&b, &row, (be.1, be.0));
    assert!(eq(m, (1.0, 1.0)), "{m:?}");
    let over = w.m_with_rom(&b, &row, (be.1 * 1.01, be.0 * 1.01));
    assert!(over.1 < 1.0, "{over:?}");
    // a run with no ROM read has none
    let banked = run(0..0).expect("equal").events;
    let none = Workload {
        events: &banked,
        ..w
    };
    assert_eq!(none.rom_break_even(&b, &row), None);
}

/// The configurations of each row: as run (clocked, every context held),
/// as run with the idle contexts stopped (#363), and a full barrel.
const CONFIGS: [&str; 3] = ["as run", "idle stopped", "full barrel"];

/// `w`'s core rows at `p` and `eta` against `b`, in [`CONFIGS`]' order.
fn rows(w: &Workload, b: &Baseline, p: &Prices, eta: f64) -> [Row; 3] {
    [
        w.row(b, p, eta, Gating::Clocked, Hold::All),
        w.row(b, p, eta, Gating::Clocked, Hold::Stopped),
        w.full_barrel(b, p, eta),
    ]
}

/// M against `b` of a core energy per run `run` with `extra` joules per
/// run added (each end with the same end), low to high.
fn m_plus(b: &Baseline, run: (f64, f64), extra: (f64, f64)) -> (f64, f64) {
    (b.energy / (run.1 + extra.1), b.energy / (run.0 + extra.0))
}

/// `x` as a range, low to high, times `k`, to `p` places.
fn f(x: (f64, f64), k: f64, p: usize) -> String {
    let (a, b) = (x.0.min(x.1) * k, x.0.max(x.1) * k);
    format!("{a:.p$}–{b:.p$}")
}

/// A break-even as printed: none where the core alone loses.
fn be(x: (f64, f64)) -> String {
    match x.1 <= 0.0 {
        true => "none".into(),
        false if x.0 <= 0.0 => format!("none–{:.1}", x.1 * 1e12),
        false => f(x, 1e12, 1),
    }
}

/// The committed datapath table's columns hold no read energy (#20's
/// register-file row's reads are in recant-s2lal's report, from its run
/// cache, not committed); if one is committed, this fails, so the
/// break-even's reference figures are revisited.
fn no_committed_read_figure() {
    let t = Table::parse(recant_energy::DATAPATH_TSV, "unit").expect("the datapath table");
    let header = recant_energy::DATAPATH_TSV
        .lines()
        .find(|l| !l.starts_with('#'))
        .expect("a header");
    assert!(
        !header.contains("read") && !header.contains("leak"),
        "{header}"
    );
    assert!(
        t.one(&[
            ("unit", "rf"),
            ("clock_hz", "10000000"),
            ("wire", "median"),
            ("corner", "TT"),
            ("temp_c", "25")
        ])
        .is_ok()
    );
}

#[test]
#[ignore = "tier2"]
fn tier2_crc32_table_rom_on_core_against_baseline_a() {
    let _budget = recant_meter::budget!();
    let m = module();
    let c = wf::check(&m).expect("checked");
    let p = compiled(&c);
    let (ev_b, bits_b, per_b) = on_core(&p, &m, 0..0);
    let (ev, bits, per) = on_core(&p, &m, TABLES);
    let bytes: u64 = baseline_inputs().iter().map(|i| i.len() as u64).sum();
    // the same run: only the tables' reads move from the banks to the ROM
    assert_eq!(per, per_b);
    assert_eq!(
        (ev.cycles, ev.retired, ev.passes),
        (ev_b.cycles, ev_b.retired, ev_b.passes)
    );
    assert_eq!((ev_b.mem_accesses, ev_b.rom_reads), (3 * bytes, 0));
    assert_eq!((ev.mem_accesses, ev.rom_reads), (bytes, 2 * bytes));
    // the banks hold the input's words only; #388's held both tables too
    assert_eq!(bits.mem, 32 * bytes);
    assert_eq!(bits_b.mem, 32 * 1_527); // each thread to its highest INV slot
    no_committed_read_figure();
    let t = Tables::committed().expect("the committed tables");
    let prices = Prices::all(&t).expect("prices at every pick");
    let tb = Baseline::crc32_table().expect("Baseline A's crc32_table row");
    let lb = table_loop(&tb, bytes as f64);
    let work = |ev, bits| Workload {
        name: "crc32 by table, Recant",
        how: "one run: each input a whole run in a thread of its own",
        runs: 1.0,
        units: (bytes as f64, "byte"),
        events: ev,
        bits,
    };
    let (w, wb) = (work(&ev, bits), work(&ev_b, bits_b));
    let n = w.rom_reads_per_run();
    println!(
        "crc32 by table (#388) with its tables in the read-only region (#392; its place in the data memory, \
         addresses {}..{} of each thread, [I]): {} ROM word reads and {} data-bank MXORs per run (#388: {} \
         MXORs, all from the banks); data banks {} bits (the input's words), #388's {} bits\n\n\
         Apart from the core, nJ per run. MEM and ROM reads at the [I] `memory` class (an upper bound), \
         clocked; the banks held every cycle, as `Ledger::hold_mem`.\n\n\
         | pick | η | core: as run | idle stopped | full barrel | MEM [I], {} reads | ROM reads [I], {n} | \
         banks held: the input | #388's banks held (both tables) |\n|---|---|---|---|---|---|---|---|---|",
        TABLES.start,
        TABLES.end,
        ev.rom_reads,
        ev.mem_accesses,
        ev_b.mem_accesses,
        bits.mem,
        bits_b.mem,
        ev.mem_accesses,
    );
    let mut apart = Vec::new();
    let mut m_rows = Vec::new();
    for pr in &prices {
        for &eta in pr.etas() {
            let l = Ledger::of(&ev, &bits, pr, eta, Gating::Clocked, Hold::All);
            let lb_ = Ledger::of(&ev_b, &bits_b, pr, eta, Gating::Clocked, Hold::All);
            let r = rows(&w, &tb, pr, eta);
            // the core figure is #388's: the region changes no core event
            for (x, y) in r.iter().zip(rows(&wb, &tb, pr, eta)) {
                assert_eq!(x.run, y.run);
            }
            println!(
                "| {} | {eta} | {} | {} | {} | {} | {} | {} | {} |",
                pr.name,
                f(r[0].run, 1e9, 2),
                f(r[1].run, 1e9, 2),
                f(r[2].run, 1e9, 2),
                f(l.memory, 1e9, 2),
                f(l.rom_reads, 1e9, 2),
                f(l.hold_mem, 1e9, 2),
                f(lb_.hold_mem, 1e9, 1),
            );
            apart.push(
                [l.memory, l.rom_reads, l.hold_mem, lb_.hold_mem].map(|x| (x.0 * 1e9, x.1 * 1e9)),
            );
            m_rows.push((pr, eta, lb_.hold_mem));
        }
    }
    println!(
        "\nM against #341's measured row, on the whole run / on #341's loop basis (Recant's whole run against \
         RV32's byte loop at its run's mean energy per instruction). UNCALIBRATED, core only, plus as stated: \
         core only (#388's rows); with the ROM reads at the [I] `memory` class (an upper bound; the region's \
         place [I], its leakage left out); with #388's banks held (the tables in 2LAL data banks).\n\n\
         | pick | η | configuration | core only | + ROM reads at [I] class | + #388's banks held |\n\
         |---|---|---|---|---|---|"
    );
    let mut got_m = Vec::new();
    for (k, &(pr, eta, banks)) in m_rows.iter().enumerate() {
        let mut row_m = Vec::new();
        for (i, cfg) in CONFIGS.iter().enumerate() {
            let per_base = [&tb, &lb].map(|b| {
                let r = &rows(&w, b, pr, eta)[i];
                [
                    r.m_run,
                    w.m_with_rom(b, r, pr.memory_class()),
                    m_plus(b, r.run, banks),
                ]
            });
            // core only: #388's pinned rows (whole run, then the loop)
            assert!(near(per_base[0][0], AGAINST_TABLE[k][1 + i]), "{k} {cfg}");
            assert!(near(per_base[1][0], AGAINST_TABLE[k][4 + i]), "{k} {cfg}");
            let two = |j: usize| {
                let [whole, looped] = per_base.map(|x| f(x[j], 1.0, 3));
                format!("{whole} / {looped}")
            };
            println!(
                "| {} | {eta} | {cfg} | {} | {} | {} |",
                pr.name,
                two(0),
                two(1),
                two(2)
            );
            row_m.push([
                per_base[0][1],
                per_base[1][1],
                per_base[0][2],
                per_base[1][2],
            ]);
        }
        got_m.push(row_m);
    }
    println!(
        "\nThe break-even ROM read energy, pJ per word read: the largest at which the table form's core with its \
         {n} ROM reads per run still has M ≥ 1 (whole run / #341's loop basis); none where the core alone \
         loses. Beside it: the [I] `memory` class used now (K·E_CMOS, an upper bound); and the read energy at \
         which the table form with the ROM costs what the step form (#338, no data memory; its rows pinned in \
         `tier2_crc32_optimized_on_core_against_baseline_a`) costs on the core, the same on either basis. No \
         ROM or SRAM read is simulated in the repo: #20's register-file row measured the read of a 4-bit 2LAL \
         row (recant-s2lal's report, from its run cache), but only its hold energy is committed \
         (`lal2_datapath.tsv`, unit `rf`), so no read figure is set beside it.\n\n\
         | pick | η | [I] memory class | as run | idle stopped | full barrel | = step form: as run | idle \
         stopped | full barrel |\n|---|---|---|---|---|---|---|---|---|"
    );
    let mut got_be = Vec::new();
    for (k, &(pr, eta, _)) in m_rows.iter().enumerate() {
        let (r, rl) = (rows(&w, &tb, pr, eta), rows(&w, &lb, pr, eta));
        let step = STEP_AGAINST_TABLE[k];
        let mut cells = Vec::new();
        let mut cross = Vec::new();
        let mut pinned = Vec::new();
        for i in 0..3 {
            let whole = w.rom_break_even(&tb, &r[i]).expect("it reads the ROM");
            if i == 1 {
                // idle stopped: under the [I] class's low end everywhere
                assert!(whole.1 < pr.memory_class().0, "{whole:?}");
            }
            let looped = w.rom_break_even(&lb, &rl[i]).expect("it reads the ROM");
            cells.push(format!("{} / {}", be(whole), be(looped)));
            // the step form's core energy per run at each end, from its M
            let ms = [step.0, step.1, step.2][i];
            let e_step = (tb.energy / ms.1, tb.energy / ms.0);
            let x = ((e_step.0 - r[i].run.0) / n, (e_step.1 - r[i].run.1) / n);
            cross.push(f(x, 1e12, 1));
            pinned.extend([whole, looped, x].map(|y| (y.0 * 1e12, y.1 * 1e12)));
        }
        println!(
            "| {} | {eta} | {} | {} | {} |",
            pr.name,
            f(pr.memory_class(), 1e12, 1),
            cells.join(" | "),
            cross.join(" | "),
        );
        got_be.push(pinned);
    }
    println!("pinned apart: {apart:?}\npinned M: {got_m:?}\npinned break-even: {got_be:?}");
    check(&apart, &got_m, &got_be);
}

/// The rows against their pinned values, and where the table form wins.
fn check(apart: &[[(f64, f64); 4]], m: &[Vec<[(f64, f64); 4]>], be: &[Vec<(f64, f64)>]) {
    assert_eq!((apart.len(), m.len(), be.len()), (6, 6, 6));
    for (x, want) in apart.iter().zip(APART) {
        for (a, b) in x.iter().zip(want) {
            assert!(near(*a, b), "{apart:?}");
        }
    }
    for (x, want) in m.iter().zip(M_ROM_BANKED) {
        for (a, b) in x.iter().flatten().zip(want.iter().flatten()) {
            assert!(near(*a, *b), "{m:?}");
        }
    }
    for (x, want) in be.iter().zip(BREAK_EVEN) {
        for (a, b) in x.iter().zip(want) {
            assert!(near(*a, b), "{be:?}");
        }
    }
    // where any ROM read energy keeps a win (the break-even's high end
    // above 0), by configuration (3 per pick and η) and basis: as run,
    // nowhere; idle stopped, the whole run at each pick's top η only; a
    // full barrel, the whole run at every η but stage2-10MHz's lowest and
    // the loop at every η but each pick's lowest
    let some = |i: usize| BREAK_EVEN.map(|r| r[i].1 > 0.0);
    let top = [false, false, true, false, false, true];
    assert_eq!([some(0), some(1)], [[false; 6]; 2]);
    assert_eq!([some(3), some(4)], [top, [false; 6]]);
    assert_eq!(some(6), [false, true, true, true, true, true]);
    assert_eq!(some(7), [false, true, true, false, true, true]);
    // with the ROM reads at the [I] class, no win at the class's high end
    // (M's low end); with #388's banks held, none at all
    for c in M_ROM_BANKED.iter().flatten() {
        assert!(c[0].0 < 1.0 && c[1].0 < 1.0 && c[2].1 < 1.0 && c[3].1 < 1.0);
    }
}

/// Apart from the core, nJ per run, low and high, by pick (stage2-10MHz,
/// then stage2-1MHz) and η in the sets' order, clocked: the data-bank
/// MXORs at the [I] memory class; the ROM reads at the [I] memory class;
/// the banks held (the input's words); #388's banks held (both tables).
const APART: [[(f64, f64); 4]; 6] = [
    // stage2-10MHz, η 0.9457
    [
        (0.897499, 2.62954),
        (1.795, 5.25907),
        (15.0328, 15.7908),
        (441.444, 463.704),
    ],
    // stage2-10MHz, η 0.9779
    [
        (0.897499, 2.62954),
        (1.795, 5.25907),
        (6.78506, 7.09358),
        (199.246, 208.306),
    ],
    // stage2-10MHz, η 0.9858
    [
        (0.897499, 2.62954),
        (1.795, 5.25907),
        (4.76155, 4.95978),
        (139.825, 145.646),
    ],
    // stage2-1MHz, η 0.9631
    [
        (0.897499, 2.62954),
        (1.795, 5.25907),
        (8.82575, 9.19749),
        (259.171, 270.088),
    ],
    // stage2-1MHz, η 0.9777
    [
        (0.897499, 2.62954),
        (1.795, 5.25907),
        (6.12698, 6.35164),
        (179.921, 186.518),
    ],
    // stage2-1MHz, η 0.9847
    [
        (0.897499, 2.62954),
        (1.795, 5.25907),
        (4.83305, 4.98719),
        (141.924, 146.451),
    ],
];

/// By pick and η as [`APART`], in `CONFIGS`' order, M low and high: with
/// the ROM reads at the [I] memory class, whole run then loop basis; with
/// #388's banks held, whole run then loop basis.
const M_ROM_BANKED: [[[(f64, f64); 4]; 3]; 6] = [
    // stage2-10MHz, η 0.9457
    [
        [
            (0.13474, 0.150073),
            (0.108966, 0.121366),
            (0.0185162, 0.0194785),
            (0.0149742, 0.0157524),
        ],
        [
            (0.298087, 0.358145),
            (0.241066, 0.289635),
            (0.0200241, 0.0210671),
            (0.0161936, 0.0170371),
        ],
        [
            (0.45146, 0.566928),
            (0.3651, 0.45848),
            (0.0204917, 0.0215336),
            (0.0165718, 0.0174144),
        ],
    ],
    // stage2-10MHz, η 0.9779
    [
        [
            (0.275657, 0.322214),
            (0.222927, 0.260577),
            (0.0412194, 0.0431637),
            (0.0333345, 0.0349068),
        ],
        [
            (0.553612, 0.734314),
            (0.447711, 0.593847),
            (0.0445652, 0.0466724),
            (0.0360403, 0.0377444),
        ],
        [
            (0.775658, 1.11705),
            (0.627282, 0.90337),
            (0.0456164, 0.0477115),
            (0.0368904, 0.0385847),
        ],
    ],
    // stage2-10MHz, η 0.9858
    [
        [
            (0.3708, 0.448401),
            (0.29987, 0.362626),
            (0.0589541, 0.0615153),
            (0.0476767, 0.049748),
        ],
        [
            (0.70105, 0.989227),
            (0.566946, 0.799997),
            (0.0637271, 0.0665032),
            (0.0515367, 0.0537818),
        ],
        [
            (0.941541, 1.46608),
            (0.761433, 1.18563),
            (0.0652419, 0.0679899),
            (0.0527617, 0.0549841),
        ],
    ],
    // stage2-1MHz, η 0.9631
    [
        [
            (0.220581, 0.25096),
            (0.178386, 0.202954),
            (0.0318023, 0.0331805),
            (0.0257188, 0.0268334),
        ],
        [
            (0.459389, 0.580046),
            (0.371512, 0.469089),
            (0.034379, 0.0358712),
            (0.0278026, 0.0290094),
        ],
        [
            (0.662139, 0.900711),
            (0.535478, 0.728413),
            (0.0351852, 0.0366788),
            (0.0284546, 0.0296625),
        ],
    ],
    // stage2-1MHz, η 0.9777
    [
        [
            (0.303826, 0.354701),
            (0.245707, 0.28685),
            (0.0460614, 0.0478019),
            (0.0372503, 0.0386578),
        ],
        [
            (0.598994, 0.796565),
            (0.484412, 0.644189),
            (0.0497803, 0.0516641),
            (0.0402578, 0.0417812),
        ],
        [
            (0.828394, 1.21087),
            (0.66993, 0.979245),
            (0.050953, 0.0528366),
            (0.0412061, 0.0427295),
        ],
    ],
    // stage2-1MHz, η 0.9847
    [
        [
            (0.370945, 0.442377),
            (0.299987, 0.357754),
            (0.0586748, 0.0606066),
            (0.0474508, 0.0490131),
        ],
        [
            (0.701154, 0.9702),
            (0.56703, 0.78461),
            (0.0633974, 0.0654876),
            (0.0512701, 0.0529604),
        ],
        [
            (0.941769, 1.45032),
            (0.761617, 1.17289),
            (0.0648966, 0.0669844),
            (0.0524825, 0.0541709),
        ],
    ],
];

/// By pick and η as [`APART`], in `CONFIGS`' order, pJ per ROM word read,
/// low and high: the break-even on the whole run, on the loop basis, and
/// the read energy at which the table form costs what the step form does.
const BREAK_EVEN: [[(f64, f64); 9]; 6] = [
    // stage2-10MHz, η 0.9457
    [
        (-557.084, -518.64),
        (-575.185, -536.741),
        (307.436, 326.712),
        (-172.248, -152.324),
        (-190.349, -170.425),
        (121.699, 131.597),
        (-64.4047, -55.0237),
        (-82.5056, -73.1246),
        (69.3496, 73.6968),
    ],
    // stage2-10MHz, η 0.9779
    [
        (-198.077, -181.787),
        (-216.178, -199.888),
        (138.57, 146.737),
        (-25.73, -16.9771),
        (-43.8309, -35.078),
        (54.8212, 59.1729),
        (23.1998, 27.175),
        (5.09896, 9.07413),
        (31.2573, 33.0995),
    ],
    // stage2-10MHz, η 0.9858
    [
        (-109.998, -99.143),
        (-128.099, -117.244),
        (97.1388, 102.581),
        (10.217, 16.2291),
        (-7.88393, -1.87182),
        (38.4134, 41.404),
        (44.6929, 47.3418),
        (26.592, 29.2409),
        (21.9119, 23.1391),
    ],
    // stage2-1MHz, η 0.9631
    [
        (-283.788, -265.167),
        (-301.888, -283.268),
        (180.37, 189.704),
        (-60.7873, -51.2489),
        (-78.8882, -69.3498),
        (71.8525, 76.5902),
        (2.28489, 6.82869),
        (-15.816, -11.2722),
        (40.6861, 42.7917),
    ],
    // stage2-1MHz, η 0.9777
    [
        (-166.252, -154.889),
        (-184.352, -172.99),
        (125.085, 130.782),
        (-12.7802, -6.90677),
        (-30.8811, -25.0077),
        (49.9417, 52.8596),
        (30.966, 33.7386),
        (12.8651, 15.6377),
        (28.216, 29.5006),
    ],
    // stage2-1MHz, η 0.9847
    [
        (-109.899, -102.017),
        (-128.0, -120.118),
        (98.5799, 102.531),
        (10.2369, 14.3532),
        (-7.86397, -3.74772),
        (39.4366, 41.4819),
        (44.7172, 46.6406),
        (26.6163, 28.5397),
        (22.2366, 23.1278),
    ],
];
