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
use recant_core_model::mem::{Rom, held};
use recant_core_model::pipeline::{Core, UnFetch};
use recant_core_model::report::{Row, Workload, assumptions, markdown};
use recant_emu::asm::assemble;
use recant_emu::machine::{Dir, Machine, Res, Trap};
use recant_emu::step::run as run_steps;
use recant_energy::measured::Table;
use recant_mir::wf;
use support::configs::{CONFIGS, banks_held, f, m_plus, rows};
use support::crc_table::{
    AGAINST_TABLE, STEP_AGAINST_TABLE, TABLES, baseline_inputs, compiled, module, near, on_core,
};
use support::restated;
use support::restated_pins_crc32 as pins;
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

/// A region below the data the thread reaches is not held either: the
/// bank holds the words up to its highest RAM address less the region's.
#[test]
fn a_region_below_the_data_is_not_held() {
    assert_eq!(held(&(0..1), 4), 3);
    assert_eq!(held(&(2..10), 4), 2);
    assert_eq!(held(&(5..9), 4), 4);
    assert_eq!(held(&(0..0), 4), 4);
    assert_eq!(held(&(1..3), 0), 0);
    let held_by = |rom: Rom| {
        let mut core = Core::new(timing(), UnFetch::Carried, vec![machine()]).with_rom(rom);
        core.run(100, |_, _| {}).expect("runs");
        let t = core.threads[0].touched;
        (t, Bits::of(&timing(), 32, &[t], 8).mem)
    };
    // word 0, never read, under the region: 3 words held, not 4
    assert_eq!(held_by(0..1), (3, 96));
    // the MXOR at 2 from the region, the EXCH at 1 and the MXOR at 3 not
    assert_eq!(held_by(2..3), (3, 96));
    assert_eq!(held_by(0..0), (4, 128));
}

/// An EXCH into the region stops a thread running backward too.
#[test]
fn a_backward_exch_into_the_read_only_region_stops_the_run() {
    let Res::Stop(Trap::THalt, mut end) = run_steps(100, Res::Run(machine())) else {
        panic!("the program halts");
    };
    end.dir = Dir::Backward;
    let mut core = Core::new(timing(), UnFetch::Carried, vec![end.clone()]).with_rom(1..2);
    let v = core
        .run(100, |_, _| {})
        .expect_err("the EXCH at 1 stops it");
    assert_eq!(v.invariant, Invariant::ReadOnly, "{v}");
    assert_eq!(core.threads[0].m.mem[1], 0, "the cell keeps its value");
    // outside the region the back run goes back to the start
    let mut core = Core::new(timing(), UnFetch::Carried, vec![end]).with_rom(2..4);
    core.run(100, |_, _| {}).expect("runs back");
    assert_eq!(core.threads[0].m.mem, machine().mem);
}

/// The report states the region and its reads with their [I] labels.
#[test]
fn the_report_labels_the_region_and_its_reads() {
    let t = Tables::committed().expect("the committed tables");
    let prices = Prices::all(&t).expect("prices at every pick");
    let rom = run(2..4).expect("equal");
    let w = Workload {
        name: "rom",
        how: "one run",
        runs: 1.0,
        units: (1.0, "run"),
        events: &rom.events,
        bits: Bits::of(&timing(), 32, &[2], 8),
    };
    let text = markdown(&w, &Baseline::crc32_table().expect("row"), &prices);
    assert!(text.contains(
        "- **Read-only region** (#392; its place in the data memory [I]): 4 ROM word reads"
    ));
    assert!(text.contains(
        "each read at the [I] memory class, apart; its leakage left out (no figure exists)"
    ));
    let lines = text.matches("ROM word reads (the read-only region, its place in the data memory [I]; its words not held, its leakage left out: no figure exists) at the [I] memory class (an upper bound)").count();
    assert_eq!(lines, prices.len(), "one line per pick");
    let a = assumptions(&prices);
    assert!(a.contains(
        "a read-only data region, in a run that has one (#392): its place in the data memory"
    ));
    assert!(a.contains(
        "each read costs the `memory` class (K·E_CMOS, an upper bound); its leakage is left out"
    ));
    // a run with no ROM read has neither line
    let banked = run(0..0).expect("equal");
    let plain = markdown(
        &Workload {
            events: &banked.events,
            ..w
        },
        &Baseline::crc32_table().expect("row"),
        &prices,
    );
    assert!(!plain.contains("Read-only region") && !plain.contains("ROM word reads"));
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

/// A break-even as printed: none where the core alone loses.
fn be(x: (f64, f64)) -> String {
    match x.1 <= 0.0 {
        true => "none".into(),
        false if x.0 <= 0.0 => format!("none–{:.1}", x.1 * 1e12),
        false => f(x, 1e12, 1),
    }
}

/// No read or leakage figure is committed in recant-energy: no column of
/// any of its five measured tables (their header rows) names a read or a
/// leakage, and no class of its [I] class costs (`params/assumed.params`,
/// copied into every stage-2 set) is a read, a ROM or a leakage. #20's
/// register-file row measured a read (PR #294's body and recant-s2lal's
/// report, from its run cache), but only its hold energy is committed. If a
/// figure is committed, this fails, so the break-even's reference figures
/// are revisited.
fn no_committed_read_figure() {
    let tables = [
        recant_energy::DATAPATH_TSV,
        recant_energy::BASELINE_A_TSV,
        recant_energy::BASELINE_A_CRC32_TABLE_TSV,
        recant_core_model::energy::BANK_ETA_TSV,
        recant_energy::RESTART_TSV,
    ];
    let named = |x: &str| {
        ["read", "leak", "rom"]
            .iter()
            .any(|w| x.to_lowercase().contains(w))
    };
    for t in tables {
        let header = t.lines().find(|l| !l.starts_with('#')).expect("a header");
        assert!(!header.split('\t').any(named), "{header}");
    }
    let classes = recant_energy::params::classes(recant_energy::ASSUMED).expect("the class costs");
    assert!(classes.iter().all(|c| !named(&c.class)), "{classes:?}");
    // and the hold figure the model does use is there
    let t = Table::parse(recant_energy::DATAPATH_TSV, "unit").expect("the datapath table");
    let rf = [
        ("unit", "rf"),
        ("clock_hz", "10000000"),
        ("wire", "median"),
        ("corner", "TT"),
        ("temp_c", "25"),
    ];
    assert!(t.one(&rf).is_ok());
}

#[test]
#[ignore = "tier2"]
fn tier2_crc32_table_rom_on_core_against_baseline_a() {
    let _budget = recant_meter::budget!();
    let m = module();
    let c = wf::check(&m).expect("checked");
    let p = compiled(&c);
    let (ev_b, bits_b, per_b, words_b) = on_core(&p, &m, 0..0, false);
    let (ev, bits, per, words) = on_core(&p, &m, TABLES, false);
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
    restated::check(&w, &tb, &prices, &pins::ROM, pins::ROM_WINS);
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
            // the banks as the ledger holds them: the as-run configuration
            let as_run = banks_held(&ev, &words, bits.contexts, pr, eta, 0);
            assert!(
                near(as_run, l.hold_mem)
                    && near(
                        banks_held(&ev_b, &words_b, bits.contexts, pr, eta, 0),
                        lb_.hold_mem
                    )
            );
            m_rows.push((pr, eta));
        }
    }
    println!(
        "\nM against #341's measured row, on the whole run / on #341's loop basis (Recant's whole run against \
         RV32's byte loop at its run's mean energy per instruction). UNCALIBRATED, core only, plus as stated: \
         core only (#388's rows); with the ROM reads at the [I] `memory` class (an upper bound; the region's \
         place [I], its leakage left out); with the input's words held in the data banks (the tables in the \
         region; no ROM read priced, so these M hold at any read energy and fall with every pJ of it); with \
         #388's banks held (the tables in 2LAL data banks). The banks are held as each configuration holds its \
         contexts: as run, every cycle; idle stopped, each thread's bank until its context is released (its \
         stop charge left out); full barrel, N banks of the run's mean size per thread, one cycle per \
         instruction. The input's banks, nJ per run, in that configuration.\n\n\
         | pick | η | configuration | core only | + ROM reads at [I] class | input banks held, nJ | \
         + input banks held | + #388's banks held |\n|---|---|---|---|---|---|---|---|"
    );
    let mut got_m = Vec::new();
    let mut got_input = Vec::new();
    for (k, &(pr, eta)) in m_rows.iter().enumerate() {
        let mut row_m = Vec::new();
        let mut row_input = Vec::new();
        for (i, cfg) in CONFIGS.iter().enumerate() {
            let input = banks_held(&ev, &words, bits.contexts, pr, eta, i);
            let banks = banks_held(&ev_b, &words_b, bits.contexts, pr, eta, i);
            let per_base = [&tb, &lb].map(|b| {
                let r = &rows(&w, b, pr, eta)[i];
                [
                    r.m_run,
                    w.m_with_rom(b, r, pr.memory_class()),
                    m_plus(b, r.run, input),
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
                "| {} | {eta} | {cfg} | {} | {} | {} | {} | {} |",
                pr.name,
                two(0),
                two(1),
                f(input, 1e9, 2),
                two(2),
                two(3)
            );
            row_m.push([
                per_base[0][1],
                per_base[1][1],
                per_base[0][3],
                per_base[1][3],
            ]);
            // the break-even with the input's banks counted too
            let with = [&tb, &lb].map(|b| {
                let r = rows(&w, b, pr, eta)[i];
                let r = Row {
                    run: (r.run.0 + input.0, r.run.1 + input.1),
                    ..r
                };
                let x = w.rom_break_even(b, &r).expect("it reads the ROM");
                (x.0 * 1e12, x.1 * 1e12)
            });
            row_input.push([
                (input.0 * 1e9, input.1 * 1e9),
                per_base[0][2],
                per_base[1][2],
                with[0],
                with[1],
            ]);
        }
        got_m.push(row_m);
        got_input.push(row_input);
    }
    println!(
        "\nThe break-even ROM read energy with the input's banks counted too (held as each configuration holds \
         its contexts, as above), pJ per word read, whole run / #341's loop basis; none where the core and the \
         banks alone lose. The region's place [I]; its leakage left out (zero assumed).\n\n\
         | pick | η | as run | idle stopped | full barrel |\n|---|---|---|---|---|"
    );
    for (&(pr, eta), r) in m_rows.iter().zip(&got_input) {
        let pj = |x: (f64, f64)| be((x.0 * 1e-12, x.1 * 1e-12));
        let cell = |c: &[(f64, f64); 5]| format!("{} / {}", pj(c[3]), pj(c[4]));
        println!(
            "| {} | {eta} | {} | {} | {} |",
            pr.name,
            cell(&r[0]),
            cell(&r[1]),
            cell(&r[2])
        );
    }
    println!(
        "\nThe break-even ROM read energy, pJ per word read: the largest at which the table form's core with its \
         {n} ROM reads per run still has M ≥ 1 (whole run / #341's loop basis); none where the core alone \
         loses. Beside it: the [I] `memory` class used now (K·E_CMOS, an upper bound); and the read energy at \
         which the table form with the ROM costs what the step form (#338, no data memory; its rows pinned in \
         `tier2_crc32_optimized_on_core_against_baseline_a`) costs on the core, the same on either basis. The \
         region's place in the data memory is [I]; its leakage is left out, so the break-even assumes a ROM \
         with zero leakage; the data banks (the input's words) and the 52 bank MXORs are apart (the input's \
         banks are counted in the M table above). No ROM or SRAM read is simulated in the repo, and none is \
         committed: #20's register-file row measured the read of a 4-bit 2LAL row of live rings, with no \
         address decode or long bitline (quoted in PR #294's body, not committed data; only its hold energy is \
         in `lal2_datapath.tsv`), so no committed read figure is set beside it.\n\n\
         | pick | η | [I] memory class | as run | idle stopped | full barrel | = step form: as run | idle \
         stopped | full barrel |\n|---|---|---|---|---|---|---|---|---|"
    );
    let mut got_be = Vec::new();
    for (k, &(pr, eta)) in m_rows.iter().enumerate() {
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
    println!(
        "pinned apart: {apart:?}\npinned M: {got_m:?}\npinned input: {got_input:?}\npinned break-even: {got_be:?}"
    );
    check(&apart, &got_m, &got_be);
    check_input(&got_input);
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
    // stage2-10MHz, η 0.9468
    [
        (0.897499, 2.62954),
        (1.795, 5.25907),
        (14.7491, 15.7864),
        (433.114, 463.573),
    ],
    // stage2-10MHz, η 0.9795
    [
        (0.897499, 2.62954),
        (1.795, 5.25907),
        (6.3745, 6.77418),
        (187.19, 198.926),
    ],
    // stage2-10MHz, η 0.985
    [
        (0.897499, 2.62954),
        (1.795, 5.25907),
        (4.96592, 5.25837),
        (145.826, 154.414),
    ],
    // stage2-1MHz, η 0.9636
    [
        (0.897499, 2.62954),
        (1.795, 5.25907),
        (8.73238, 9.24453),
        (256.43, 271.469),
    ],
    // stage2-1MHz, η 0.9793
    [
        (0.897499, 2.62954),
        (1.795, 5.25907),
        (5.83069, 6.12194),
        (171.22, 179.773),
    ],
    // stage2-1MHz, η 0.984
    [
        (0.897499, 2.62954),
        (1.795, 5.25907),
        (4.96203, 5.18715),
        (145.712, 152.323),
    ],
];

/// By pick and η as [`APART`], in `CONFIGS`' order, M low and high: with
/// the ROM reads at the [I] memory class, whole run then loop basis; with
/// #388's banks held, whole run then loop basis.
const M_ROM_BANKED: [[[(f64, f64); 4]; 3]; 6] = [
    // stage2-10MHz, η 0.9468
    [
        [
            (0.134776, 0.152883),
            (0.108994, 0.123637),
            (0.0185214, 0.0198532),
            (0.0149784, 0.0160554),
        ],
        [
            (0.298158, 0.364568),
            (0.241123, 0.29483),
            (0.031546, 0.0338486),
            (0.0255115, 0.0273737),
        ],
        [
            (0.451557, 0.576696),
            (0.365178, 0.466379),
            (0.032876, 0.0352105),
            (0.0265872, 0.0284751),
        ],
    ],
    // stage2-10MHz, η 0.9795
    [
        [
            (0.286667, 0.341725),
            (0.231831, 0.276356),
            (0.043163, 0.0459446),
            (0.0349063, 0.0371558),
        ],
        [
            (0.571606, 0.774825),
            (0.462263, 0.626608),
            (0.0734861, 0.0783086),
            (0.0594289, 0.0633289),
        ],
        [
            (0.796668, 1.17375),
            (0.644273, 0.94922),
            (0.0766144, 0.0814759),
            (0.0619587, 0.0658903),
        ],
    ],
    // stage2-10MHz, η 0.985
    [
        [
            (0.353716, 0.43134),
            (0.286054, 0.348828),
            (0.0556062, 0.0589825),
            (0.0449692, 0.0476997),
        ],
        [
            (0.675863, 0.955718),
            (0.546576, 0.772898),
            (0.0946515, 0.100515),
            (0.0765456, 0.0812871),
        ],
        [
            (0.914183, 1.42123),
            (0.739308, 1.14936),
            (0.0987003, 0.104591),
            (0.0798198, 0.0845836),
        ],
    ],
    // stage2-1MHz, η 0.9636
    [
        [
            (0.219587, 0.253526),
            (0.177582, 0.205028),
            (0.0316404, 0.0335354),
            (0.0255879, 0.0271204),
        ],
        [
            (0.457626, 0.585553),
            (0.370086, 0.473542),
            (0.0538703, 0.0571403),
            (0.0435654, 0.0462099),
        ],
        [
            (0.65995, 0.908764),
            (0.533707, 0.734926),
            (0.0561502, 0.0594734),
            (0.0454092, 0.0480967),
        ],
    ],
    // stage2-1MHz, η 0.9793
    [
        [
            (0.313372, 0.371564),
            (0.253427, 0.300487),
            (0.047791, 0.050232),
            (0.038649, 0.0406231),
        ],
        [
            (0.614056, 0.830604),
            (0.496593, 0.671717),
            (0.0813416, 0.0855545),
            (0.0657817, 0.0691887),
        ],
        [
            (0.84553, 1.25845),
            (0.683788, 1.01772),
            (0.0847995, 0.0890767),
            (0.0685782, 0.0720371),
        ],
    ],
    // stage2-1MHz, η 0.984
    [
        [
            (0.359312, 0.431739),
            (0.290579, 0.349151),
            (0.0564109, 0.0590304),
            (0.04562, 0.0477384),
        ],
        [
            (0.684056, 0.949567),
            (0.553203, 0.767924),
            (0.0959965, 0.100518),
            (0.0776332, 0.0812899),
        ],
        [
            (0.923251, 1.42229),
            (0.746642, 1.15022),
            (0.100087, 0.104674),
            (0.0809414, 0.0846509),
        ],
    ],
];

/// By pick and η as [`APART`], in `CONFIGS`' order, pJ per ROM word read,
/// low and high: the break-even on the whole run, on the loop basis, and
/// the read energy at which the table form costs what the step form does.
const BREAK_EVEN: [[(f64, f64); 9]; 6] = [
    // stage2-10MHz, η 0.9468
    [
        (-556.899, -507.055),
        (-575.0, -525.156),
        (301.636, 326.619),
        (-172.172, -147.669),
        (-190.273, -165.77),
        (119.399, 131.56),
        (-64.3597, -52.1967),
        (-82.4606, -70.2976),
        (68.0393, 73.6761),
    ],
    // stage2-10MHz, η 0.9795
    [
        (-184.893, -165.019),
        (-202.994, -183.12),
        (130.164, 140.127),
        (-20.3493, -10.2398),
        (-38.4502, -28.3407),
        (51.4921, 56.5131),
        (26.417, 31.2667),
        (8.31614, 13.1659),
        (29.3614, 31.6086),
    ],
    // stage2-10MHz, η 0.985
    [
        (-122.324, -107.49),
        (-140.424, -125.591),
        (101.324, 108.759),
        (5.18675, 12.8752),
        (-12.9141, -5.22566),
        (40.0707, 43.8905),
        (41.6853, 45.3049),
        (23.5844, 27.2041),
        (22.8555, 24.5329),
    ],
    // stage2-1MHz, η 0.9636
    [
        (-285.73, -261.352),
        (-303.831, -279.453),
        (178.456, 190.679),
        (-61.5807, -49.7149),
        (-79.6816, -67.8158),
        (71.0944, 76.9826),
        (1.81086, 7.75963),
        (-16.29, -10.3413),
        (40.2547, 43.0113),
    ],
    // stage2-1MHz, η 0.9793
    [
        (-156.765, -142.782),
        (-174.866, -160.883),
        (119.016, 126.026),
        (-8.9053, -2.03857),
        (-27.0062, -20.1395),
        (47.5361, 50.9444),
        (33.281, 36.6929),
        (15.1801, 18.592),
        (26.8467, 28.4279),
    ],
    // stage2-1MHz, η 0.984
    [
        (-118.157, -107.287),
        (-136.258, -125.388),
        (101.222, 106.671),
        (6.86377, 12.234),
        (-11.2371, -5.86693),
        (40.4837, 43.1493),
        (42.7019, 45.3545),
        (24.6011, 27.2536),
        (22.8324, 24.062),
    ],
];

/// The input's banks held, against [`INPUT`], and where the table form
/// still wins with them (its ROM reads unpriced: any read energy only
/// lowers these M).
fn check_input(got: &[Vec<[(f64, f64); 5]>]) {
    assert_eq!(got.len(), INPUT.len());
    for (x, want) in got.iter().zip(INPUT) {
        for (a, b) in x.iter().flatten().zip(want.iter().flatten()) {
            assert!(near(*a, *b), "{got:?}");
        }
    }
    // with the input's banks: idle stopped, no win anywhere at any read
    // energy; a full barrel wins the whole run at each pick's top η, and
    // at the low-cost end at stage2-1MHz's second-highest η too; on the
    // loop basis, nowhere
    let top = [false, false, true, false, false, true];
    let low_cost = [false, false, true, false, true, true];
    for ((r, t), h) in INPUT.iter().zip(top).zip(low_cost) {
        assert!(r[0][1].1 < 1.0 && r[1][1].1 < 1.0 && r[1][2].1 < 1.0);
        assert_eq!((r[2][1].0 > 1.0, r[2][1].1 > 1.0), (t, h));
        assert!(r[2][2].1 < 1.0);
        assert_eq!(r[2][3].0 > 0.0, t);
    }
}

/// By pick and η as [`APART`], in `CONFIGS`' order, low and high: the
/// input's banks held in that configuration (nJ per run, `banks_held`),
/// then M with them added to the core, whole run and loop basis, then the
/// break-even ROM read energy with them counted (pJ), whole run and loop.
const INPUT: [[[(f64, f64); 5]; 3]; 6] = [
    // stage2-10MHz, η 0.9468
    [
        [
            (14.7491, 15.7864),
            (0.117793, 0.12727),
            (0.0952603, 0.102924),
            (-708.691, -648.873),
            (-726.792, -666.974),
        ],
        [
            (12.7621, 13.6595),
            (0.237668, 0.259242),
            (0.192204, 0.209652),
            (-303.514, -270.381),
            (-321.615, -288.482),
        ],
        [
            (8.9977, 9.63046),
            (0.376115, 0.405527),
            (0.304168, 0.327954),
            (-156.96, -138.713),
            (-175.061, -156.814),
        ],
    ],
    // stage2-10MHz, η 0.9795
    [
        [
            (6.3745, 6.77418),
            (0.27455, 0.29484),
            (0.222031, 0.238439),
            (-250.03, -226.312),
            (-268.131, -244.413),
        ],
        [
            (5.51569, 5.86153),
            (0.55228, 0.599271),
            (0.446634, 0.484636),
            (-76.7101, -63.2753),
            (-94.811, -81.3762),
        ],
        [
            (3.88876, 4.13258),
            (0.876609, 0.939204),
            (0.708922, 0.759543),
            (-13.3193, -6.12516),
            (-31.4202, -24.2261),
        ],
    ],
    // stage2-10MHz, η 0.985
    [
        [
            (4.96592, 5.25837),
            (0.353725, 0.378706),
            (0.286061, 0.306263),
            (-172.885, -155.239),
            (-190.986, -173.34),
        ],
        [
            (4.29689, 4.54993),
            (0.710464, 0.768897),
            (0.574559, 0.621814),
            (-38.5626, -28.441),
            (-56.6635, -46.5419),
        ],
        [
            (3.02946, 3.20786),
            (1.12938, 1.20619),
            (0.913344, 0.975458),
            (10.8404, 16.1756),
            (-7.26046, -1.92534),
        ],
    ],
    // stage2-1MHz, η 0.9636
    [
        [
            (8.73238, 9.24453),
            (0.201654, 0.215085),
            (0.163079, 0.173941),
            (-374.62, -345.317),
            (-392.721, -363.418),
        ],
        [
            (7.55591, 7.99905),
            (0.405907, 0.436074),
            (0.328261, 0.352657),
            (-138.495, -122.368),
            (-156.596, -140.469),
        ],
        [
            (5.32718, 5.63962),
            (0.643527, 0.68525),
            (0.520426, 0.554168),
            (-52.4162, -43.4633),
            (-70.5171, -61.5642),
        ],
    ],
    // stage2-1MHz, η 0.9793
    [
        [
            (5.83069, 6.12194),
            (0.304992, 0.322433),
            (0.246649, 0.260755),
            (-215.629, -198.847),
            (-233.73, -216.948),
        ],
        [
            (5.04515, 5.29716),
            (0.6126, 0.651801),
            (0.495416, 0.527118),
            (-59.8395, -50.5496),
            (-77.9404, -68.6505),
        ],
        [
            (3.55701, 3.73468),
            (0.972963, 1.02704),
            (0.786844, 0.830573),
            (-2.62945, 2.49092),
            (-20.7303, -15.61),
        ],
    ],
    // stage2-1MHz, η 0.984
    [
        [
            (4.96203, 5.18715),
            (0.360258, 0.37907),
            (0.291344, 0.306558),
            (-168.034, -154.999),
            (-186.135, -173.1),
        ],
        [
            (4.29352, 4.48831),
            (0.72278, 0.765111),
            (0.584519, 0.618752),
            (-36.293, -29.0499),
            (-54.3939, -47.1508),
        ],
        [
            (3.02708, 3.16442),
            (1.14906, 1.2073),
            (0.929253, 0.976358),
            (12.2749, 16.2479),
            (-5.82603, -1.85298),
        ],
    ],
];
