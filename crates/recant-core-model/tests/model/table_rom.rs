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

use crate::support;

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
    [
        (0.8974991999999999, 2.6295360000000003),
        (1.7949983999999999, 5.259072000000001),
        (15.016788659284654, 16.14688309877581),
        (440.9737746678398, 474.15943253520504),
    ],
    [
        (0.8974991999999999, 2.6295360000000003),
        (1.7949983999999999, 5.259072000000001),
        (6.986465251886377, 7.463385841029433),
        (205.16023922366338, 219.1651957548451),
    ],
    [
        (0.8974991999999999, 2.6295360000000003),
        (1.7949983999999999, 5.259072000000001),
        (5.303921299860057, 5.643986415596844),
        (155.75168894012128, 165.73783185800733),
    ],
    [
        (0.8974991999999999, 2.6295360000000003),
        (1.7949983999999999, 5.259072000000001),
        (8.919925060529483, 9.482619910787266),
        (261.9370301428562, 278.4607808417722),
    ],
    [
        (0.8974991999999999, 2.6295360000000003),
        (1.7949983999999999, 5.259072000000001),
        (6.270736039206355, 6.617930734046263),
        (184.14257561284813, 194.33808136324316),
    ],
    [
        (0.8974991999999999, 2.6295360000000003),
        (1.7949983999999999, 5.259072000000001),
        (5.203701572284531, 5.464097593414462),
        (152.80869809381687, 160.45532740661315),
    ],
];

/// By pick and η as [`APART`], in `CONFIGS`' order, M low and high: with
/// the ROM reads at the [I] memory class, whole run then loop basis; with
/// #388's banks held, whole run then loop basis.
const M_ROM_BANKED: [[[(f64, f64); 4]; 3]; 6] = [
    [
        [
            (0.1319783197303712, 0.1502291155201635),
            (0.10673207816453036, 0.12149166418426907),
            (0.018107860582200354, 0.019499276734147444),
            (0.01464399300582299, 0.01576924401517367),
        ],
        [
            (0.29264345809674785, 0.35861860078821167),
            (0.23666344978275097, 0.29001815304800943),
            (0.030863103259616873, 0.03326839778876572),
            (0.024959274797823908, 0.026904458553900737),
        ],
        [
            (0.4441132354442923, 0.5678428734975233),
            (0.3591584485708118, 0.459219742175291),
            (0.032165553521417874, 0.03460825000840769),
            (0.026012578275485684, 0.027988009338059096),
        ],
    ],
    [
        [
            (0.26392083119025384, 0.3134334891014478),
            (0.2134351978521493, 0.2534765386201444),
            (0.039176919114736884, 0.04191893358696653),
            (0.031682733965261556, 0.03390022622896204),
        ],
        [
            (0.5342733112689821, 0.7161666465875459),
            (0.43207172917553766, 0.5791705384533808),
            (0.06675008095370216, 0.07150000158621155),
            (0.053981402948561616, 0.05782270734810265),
        ],
        [
            (0.7530054527130777, 1.091833523035805),
            (0.6089624189903583, 0.8829757884581938),
            (0.06959023626019561, 0.07439271891921187),
            (0.056278262605445904, 0.060162074398118465),
        ],
    ],
    [
        [
            (0.3338517410293298, 0.4058023593929005),
            (0.26998896630676744, 0.3281760915774623),
            (0.051806757017583444, 0.055222169984787454),
            (0.041896599765386296, 0.0446586755709012),
        ],
        [
            (0.6460375651802871, 0.9052776379707833),
            (0.5224565068332025, 0.7321063324180518),
            (0.08825056053128322, 0.09417585113488938),
            (0.07136903806573448, 0.07616087494578923),
        ],
        [
            (0.8814599161822462, 1.3535290656434324),
            (0.7128447222624696, 1.0946113750149065),
            (0.092023962071278, 0.09799623468679455),
            (0.0744206225148749, 0.07925045417905624),
        ],
    ],
    [
        [
            (0.21468682617436122, 0.24842426369895323),
            (0.17361920623743052, 0.20090298152948005),
            (0.030845606704641003, 0.0328300663512904),
            (0.024945125173271104, 0.026549975898399702),
        ],
        [
            (0.4490215213437626, 0.5747761304426284),
            (0.3631278244148624, 0.46482673068455177),
            (0.05255407782064832, 0.05597821205177528),
            (0.042500964956045294, 0.04527009372771873),
        ],
        [
            (0.6493957741177047, 0.8932767576990415),
            (0.5251723212149401, 0.7224011104253523),
            (0.05478014806230387, 0.05826552790911476),
            (0.04430120838631106, 0.04711986704936186),
        ],
    ],
    [
        [
            (0.2934615052820682, 0.3470577556087747),
            (0.23732501204770678, 0.280668791472104),
            (0.04420671867440212, 0.04670553281579774),
            (0.03575037902128943, 0.03777119294590175),
        ],
        [
            (0.5825670140235235, 0.7812692328640408),
            (0.47112728972353374, 0.6318195973395042),
            (0.07529835778961433, 0.07961009611152672),
            (0.06089447286251858, 0.06438141520683344),
        ],
        [
            (0.8097116811973785, 1.1897423042820352),
            (0.654821266287149, 0.9621555182374157),
            (0.07849966369241504, 0.08288533359233141),
            (0.06348339832046006, 0.06703012981028356),
        ],
    ],
    [
        [
            (0.34435374429516624, 0.41312340331638786),
            (0.27848203271148747, 0.3340966869743727),
            (0.05354934427933031, 0.056287463144661355),
            (0.043305846073486406, 0.045520187924142926),
        ],
        [
            (0.6618514837623479, 0.9134460282714171),
            (0.5352453678949003, 0.7387121846051895),
            (0.09119486268034203, 0.09592011737909581),
            (0.07375012222982559, 0.0775714790624103),
        ],
        [
            (0.8991136884138382, 1.3733226970208796),
            (0.7271214898525596, 1.110618666331038),
            (0.0950820326205464, 0.09988492035026067),
            (0.07689371222812462, 0.08077785160518747),
        ],
    ],
];

/// By pick and η as [`APART`], in `CONFIGS`' order, pJ per ROM word read,
/// low and high: the break-even on the whole run, on the loop basis, and
/// the read energy at which the table form costs what the step form does.
const BREAK_EVEN: [[(f64, f64); 9]; 6] = [
    [
        (-571.7808195888294, -517.986644814056),
        (-589.8817138345526, -536.0875390597793),
        (277.9812207475262, 302.391090360005),
        (-178.15268698514006, -151.97510998721958),
        (-196.25358123086323, -170.07600423294275),
        (110.01313093232314, 121.77188248614965),
        (-67.87203037527543, -54.75480751281211),
        (-85.97292462099861, -72.85570175853529),
        (62.335182834293754, 67.80891117163752),
    ],
    [
        (-213.34254860846593, -190.01358028466353),
        (-231.4434428541891, -208.1144745303867),
        (129.15879201641653, 139.74464220116027),
        (-31.916726434305527, -20.242469098899758),
        (-50.017620680028706, -38.34336334462293),
        (51.088117785258326, 56.334964018644065),
        (19.52989934240683, 25.218457219460987),
        (1.4290050966836545, 7.117562973737811),
        (28.962880633984337, 31.33667734207835),
    ],
    [
        (-138.241196593532, -121.29541438326645),
        (-156.34209083925518, -139.39630862898963),
        (97.97694980608863, 105.66633877740199),
        (-1.2768108903208988, 7.358655658653189),
        (-19.377705136044074, -10.742238587069988),
        (38.74192455444466, 42.62437157783327),
        (37.842684616588045, 41.9747603062231),
        (19.741790370864866, 23.873866060499918),
        (21.97058874439563, 23.694875968265897),
    ],
    [
        (-295.5652974986498, -269.0161968507817),
        (-313.6661917443729, -287.1170910965049),
        (165.00734955071573, 177.054380439401),
        (-65.54300151017448, -52.7447138984919),
        (-83.64389575589765, -70.84560814421508),
        (65.71420248580954, 71.46200851961265),
        (-0.519374135112485, 5.954383877797249),
        (-18.62026838083566, -12.146510367925925),
        (37.00164808106958, 39.70310349247176),
    ],
    [
        (-177.2513352767809, -160.7645440423744),
        (-195.35222952250405, -178.86543828809755),
        (115.88662706632317, 123.36774237378853),
        (-17.234665353842253, -9.232418333252307),
        (-35.33555959956543, -27.333312578975484),
        (46.2504731669929, 49.84483271293511),
        (28.33041520923689, 32.35057010173339),
        (10.229520963513712, 14.249675856010215),
        (25.986698190630054, 27.664281623213185),
    ],
    [
        (-129.59710049297226, -117.1631838834322),
        (-147.6979947386954, -135.2640781291554),
        (96.10189162122055, 101.74395759736103),
        (2.222858931347282, 8.293367380524895),
        (-15.878035314375893, -9.80752686519828),
        (38.410915524691646, 41.13791467968991),
        (39.95046925071102, 42.98236733081887),
        (21.849575004987848, 24.881473085095692),
        (21.55012115142521, 22.81531170365066),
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
    let low_cost = [false, false, true, false, false, true];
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
    [
        [
            (15.016788659284654, 16.14688309877581),
            (0.11516260197997462, 0.12499936534981673),
            (0.0931330529231521, 0.101088133719914),
            (-727.0393109232122, -662.378843461024),
            (-745.1402051689354, -680.4797377067471),
        ],
        [
            (12.99132696867339, 13.968994478153318),
            (0.2324396359043469, 0.2546991725097821),
            (0.18797606636121367, 0.20597755786172112),
            (-312.4699415827681, -276.8917154552329),
            (-330.5708358284913, -294.9926097009561),
        ],
        [
            (9.15427015783137, 9.843178421621097),
            (0.36798593996511963, 0.39858613282064703),
            (0.29759360619263175, 0.3223402629342713),
            (-162.51797673701677, -142.77663595349838),
            (-180.61887098273994, -160.87753019922155),
        ],
    ],
    [
        [
            (6.986465251886377, 7.463385841029433),
            (0.2491896405538452, 0.2689615163160642),
            (0.20152194881492924, 0.2175116461654018),
            (-285.1058740029797, -257.191130783571),
            (-303.2067682487029, -275.29202502929417),
        ],
        [
            (6.044132104530441, 6.456725732384356),
            (0.5016550568985702, 0.5470155170266754),
            (0.4056930475696057, 0.442376467890935),
            (-94.00062770723203, -78.359123950154),
            (-112.10152195295521, -96.46001819587718),
        ],
        [
            (4.258965869145814, 4.549697796983682),
            (0.7962239347058632, 0.8574356363067833),
            (0.6439136019394228, 0.6934160666866677),
            (-24.21719485935934, -15.733137676171843),
            (-42.318089105082514, -33.83403192189502),
        ],
    ],
    [
        [
            (5.303921299860057, 5.643986415596844),
            (0.32954847792373165, 0.3545074230676159),
            (0.2665088779476523, 0.286693405902271),
            (-192.51029674350167, -172.2946576511516),
            (-210.61119098922484, -190.39555189687476),
        ],
        [
            (4.588529371090953, 4.8827265666041795),
            (0.662402997390158, 0.7202016204864286),
            (0.5356913820262553, 0.5824336588692735),
            (-48.22610479997647, -36.76181906337519),
            (-66.32699904569965, -54.86271330909837),
        ],
        [
            (3.2332830658021656, 3.440587570869166),
            (1.0529696516199116, 1.1299924177440899),
            (0.8515462190394308, 0.9138352367448316),
            (4.760111819769141, 10.885500058125356),
            (-13.340782425954036, -7.215394187597821),
        ],
    ],
    [
        [
            (8.919925060529483, 9.482619910787266),
            (0.19657463219977644, 0.2105539745047282),
            (0.15897170877742417, 0.1702769311702312),
            (-386.74433510237344, -354.7847070481806),
            (-404.8452293480966, -372.8856012939038),
        ],
        [
            (7.716807210025853, 8.203605882441597),
            (0.3958396327128066, 0.42706635635251167),
            (0.32011914309589334, 0.3453724810315802),
            (-144.42382730288216, -126.94478322566356),
            (-162.5247215486053, -145.04567747138674),
        ],
        [
            (5.43760757671787, 5.780627698566318),
            (0.6277892553246718, 0.6713120902382775),
            (0.5076989312112431, 0.5428962471600378),
            (-56.10233277517324, -46.330304359874575),
            (-74.2032270208964, -64.43119860559776),
        ],
    ],
    [
        [
            (6.270736039206355, 6.617930734046263),
            (0.28203308313125397, 0.2997449202745526),
            (0.2280827421901276, 0.24240646740710314),
            (-240.88528464261032, -221.06008288089706),
            (-258.98617888833354, -239.16097712662022),
        ],
        [
            (5.42494031633088, 5.725305454629956),
            (0.5669199860295822, 0.6064915678725504),
            (0.4584733946117927, 0.4904752959466971),
            (-72.28567934066876, -61.395305990280015),
            (-90.38657358639193, -79.49620023600319),
        ],
        [
            (3.8226556352214747, 4.034306348702431),
            (0.9004530309725977, 0.9555114467858837),
            (0.7282046284692858, 0.7727308745391284),
            (-10.46099198982496, -4.405734083088478),
            (-28.561886235548137, -22.506628328811654),
        ],
    ],
    [
        [
            (5.203701572284531, 5.464097593414462),
            (0.34190087802350533, 0.361407208592238),
            (0.27649837725073523, 0.29227332576666215),
            (-182.13650042964977, -167.19877592462964),
            (-200.23739467537294, -185.2996701703528),
        ],
        [
            (4.501827261925953, 4.72710111565026),
            (0.686409452010017, 0.730027339885406),
            (0.5551056221542905, 0.5903798083054606),
            (-43.23003641144369, -34.99343321491697),
            (-61.33093065716686, -53.09432746064015),
        ],
        [
            (3.172188881007643, 3.330926916118361),
            (1.0913734887881583, 1.1519342006019173),
            (0.8826037545409677, 0.9315797578740233),
            (7.922325826496004, 12.480551167283833),
            (-10.178568419227172, -5.620343078439344),
        ],
    ],
];
