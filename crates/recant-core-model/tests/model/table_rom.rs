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
#[cfg(feature = "opt-in")]
use recant_core_model::report::Row;
use recant_core_model::report::{Workload, assumptions, markdown};
use recant_emu::asm::assemble;
use recant_emu::machine::{Dir, Machine, Res, Trap};
use recant_emu::step::run as run_steps;
use recant_energy::calibrate::TYPICAL;
#[cfg(feature = "opt-in")]
use recant_energy::measured::Table;
#[cfg(feature = "opt-in")]
use recant_mir::wf;
#[cfg(feature = "opt-in")]
use support::configs::{CONFIGS, banks_held, f, m_plus, rows};
#[cfg(feature = "opt-in")]
use support::crc_table::{
    AGAINST_TABLE, STEP_AGAINST_TABLE, TABLES, baseline_inputs, compiled, module, near, on_core,
};
#[cfg(feature = "opt-in")]
use support::restated;
#[cfg(feature = "opt-in")]
use support::restated_pins_crc32 as pins;
#[cfg(feature = "opt-in")]
use support::table_loop;
use support::timing;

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
        "each read at the memory class (standing in [I] for a ROM read), apart; its leakage left out (no figure exists)"
    ));
    // one line per pick, with its memory class's tag: the measured EXCH-RAM
    // word at 10 MHz (#996), the [I] class at 1 MHz
    let line = |tag: &str| {
        format!(
            "ROM word reads (the read-only region, its place in the data memory [I]; its words not held, its leakage left out: no figure exists) at the [{tag}] memory class (standing in [I] for a ROM read)"
        )
    };
    assert_eq!(
        (
            text.matches(&line("SIM on I")).count(),
            text.matches(&line("I")).count()
        ),
        (1, 1),
        "one line per pick"
    );
    assert_eq!(prices.len(), 2);
    let a = assumptions(&prices);
    assert!(a.contains(
        "a read-only data region, in a run that has one (#392): its place in the data memory"
    ));
    assert!(a.contains(
        "each read costs the `memory` class, which stands for a ROM read; its leakage is left out"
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
    let p = Prices::at(&t, 10e6, TYPICAL, "stage2-10MHz").expect("the 10 MHz prices");
    let rom = run(2..4).expect("equal");
    let e = &rom.events;
    let bits = Bits::of(&timing(), 32, &[2], 8);
    // the measured EXCH-RAM word at 10 MHz (#996), as literals
    // (crates/recant-core-model/tests/model/energy.rs states the sum)
    let word = (3.2286592971990357e-13, 8.007936302197293e-13);
    let class = |n: u64| (n as f64 * word.0, n as f64 * word.1);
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
#[cfg(feature = "opt-in")]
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
#[cfg(feature = "opt-in")]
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

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic Baseline A energy pins"]
fn crc32_table_rom_on_core_against_baseline_a() {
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
         Apart from the core, nJ per run. MEM and ROM reads at the `memory` class ([SIM on I] at 10 MHz, #996; [I] at 1 MHz) (an upper bound), \
         clocked; the banks held every cycle, as `Ledger::hold_mem`.\n\n\
         | pick | η | core: as run | idle stopped | full barrel | MEM, {} reads | ROM reads [I], {n} | \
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
         core only (#388's rows); with the ROM reads at the `memory` class ([SIM on I] at 10 MHz, #996; [I] at 1 MHz) (an upper bound; the region's \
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
         loses. Beside it: the `memory` class ([SIM on I] at 10 MHz, #996; [I] at 1 MHz) used now (K·E_CMOS, an upper bound); and the read energy at \
         which the table form with the ROM costs what the step form (#338, no data memory; its rows pinned in \
         `tier2_crc32_optimized_on_core_against_baseline_a`) costs on the core, the same on either basis. The \
         region's place in the data memory is [I]; its leakage is left out, so the break-even assumes a ROM \
         with zero leakage; the data banks (the input's words) and the 52 bank MXORs are apart (the input's \
         banks are counted in the M table above). No ROM or SRAM read is simulated in the repo, and none is \
         committed: #20's register-file row measured the read of a 4-bit 2LAL row of live rings, with no \
         address decode or long bitline (quoted in PR #294's body, not committed data; only its hold energy is \
         in `lal2_datapath.tsv`), so no committed read figure is set beside it.\n\n\
         | pick | η | memory class | as run | idle stopped | full barrel | = step form: as run | idle \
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
                // idle stopped: under the [I] class's low end at every pick
                // that has it; with the measured EXCH-RAM word at 10 MHz
                // (#996) either the core alone loses (a break-even below 0)
                // or the break-even is above the word's high end
                let measured = whole.1 < 0.0 || whole.0 > pr.memory_class().1;
                match pr.memory_tag {
                    recant_energy::Tag::I => assert!(whole.1 < pr.memory_class().0, "{whole:?}"),
                    _ => assert!(measured, "{whole:?}"),
                }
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
#[cfg(feature = "opt-in")]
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
    // with the ROM reads at the [I] class (1 MHz), no win at the class's
    // high end (M's low end); at the measured EXCH-RAM word (10 MHz, #996)
    // a win at its high end where the core keeps a wide one: a full barrel
    // at the two upper η (both bases), idle stopped at the top η (the whole
    // run); with #388's banks held, none at all
    for (k, row) in M_ROM_BANKED.iter().enumerate() {
        for (cfg, c) in row.iter().enumerate() {
            assert!(c[2].1 < 1.0 && c[3].1 < 1.0, "{k} {cfg}");
            let want = match (k, cfg) {
                (1, 2) | (2, 2) => [true, true],
                (2, 1) => [true, false],
                _ => [false, false],
            };
            assert_eq!([c[0].0 > 1.0, c[1].0 > 1.0], want, "{k} {cfg}");
        }
    }
}

/// Apart from the core, nJ per run, low and high, by pick (stage2-10MHz,
/// then stage2-1MHz) and η in the sets' order, clocked: the data-bank
/// MXORs at the memory class ([SIM on I] at 10 MHz, #996; [I] at 1 MHz); the ROM reads at the memory class ([SIM on I] at 10 MHz, #996; [I] at 1 MHz);
/// the banks held (the input's words); #388's banks held (both tables).
#[cfg(feature = "opt-in")]
const APART: [[(f64, f64); 4]; 6] = [
    [
        (0.016789028345434984, 0.041641268771425925),
        (0.03357805669086997, 0.08328253754285185),
        (14.259668571042964, 15.332785635333464),
        (418.74065207658856, 450.2531474068115),
    ],
    [
        (0.016789028345434984, 0.041641268771425925),
        (0.03357805669086997, 0.08328253754285185),
        (6.634219954438226, 7.087095045790181),
        (194.8164205851379, 208.11527182541553),
    ],
    [
        (0.016789028345434984, 0.041641268771425925),
        (0.03357805669086997, 0.08328253754285185),
        (5.036506910959125, 5.359426541314432),
        (147.8989625583574, 157.3816217035988),
    ],
    [
        (0.8980919999999999, 2.6288651999999995),
        (1.7961839999999998, 5.257730399999999),
        (8.47019811809417, 9.004522883086292),
        (248.73062550634228, 264.4212777398609),
    ],
    [
        (0.8980919999999999, 2.6288651999999995),
        (1.7961839999999998, 5.257730399999999),
        (5.954576550579015, 6.2842662991911755),
        (174.85843062950298, 184.53989690124854),
    ],
    [
        (0.8980919999999999, 2.6288651999999995),
        (1.7961839999999998, 5.257730399999999),
        (4.941340085885402, 5.188607397344523),
        (145.10435213744248, 152.36545184125166),
    ],
];

/// By pick and η as [`APART`], in `CONFIGS`' order, M low and high: with
/// the ROM reads at the memory class ([SIM on I] at 10 MHz, #996; [I] at 1 MHz), whole run then loop basis; with
/// #388's banks held, whole run then loop basis.
#[cfg(feature = "opt-in")]
const M_ROM_BANKED: [[[(f64, f64); 4]; 3]; 6] = [
    [
        [
            (0.1493432205125549, 0.16257258404789168),
            (0.12077523276287487, 0.13147394044308502),
            (0.019069301230947567, 0.020534594914794826),
            (0.015421518880393054, 0.016606515327672332),
        ],
        [
            (0.36418912403765563, 0.4035344018747238),
            (0.29452308631350066, 0.3263419735223272),
            (0.03251019835681638, 0.03504385079992956),
            (0.026291295716243415, 0.02834028369512188),
        ],
        [
            (0.6102838779154997, 0.6658041765031303),
            (0.49354217187567617, 0.5384419467832469),
            (0.033885295986919424, 0.036458592088065137),
            (0.027403349787244322, 0.02948439795613355),
        ],
    ],
    [
        [
            (0.3226866244616139, 0.34967235464501334),
            (0.2609596340902632, 0.28278324170358776),
            (0.041257025837372854, 0.044144628142084814),
            (0.033364935358373066, 0.03570016583807792),
        ],
        [
            (0.782157848494234, 0.8648119581631544),
            (0.6325382289533462, 0.699381365855117),
            (0.07031145347739126, 0.07531472463915623),
            (0.05686151758669277, 0.060907708883921045),
        ],
        [
            (1.3126922979438698, 1.4292317784105784),
            (1.0615863062687594, 1.1558328534580105),
            (0.07331090235727537, 0.0783701514158826),
            (0.05928719941801429, 0.06337866055405747),
        ],
    ],
    [
        [
            (0.4263803163730578, 0.46078303569414625),
            (0.3448176742052722, 0.37263946899060035),
            (0.05455744762790525, 0.058154202661667695),
            (0.044121108501571894, 0.04702983730026003),
        ],
        [
            (1.029783870275437, 1.137170273800562),
            (0.8327956649194824, 0.9196400347998324),
            (0.09295832884710171, 0.0991995677082839),
            (0.07517625349998894, 0.08022360063500408),
        ],
        [
            (1.729849206335442, 1.8811750630411075),
            (1.3989449258078224, 1.5213235346522174),
            (0.09694405509291068, 0.10323563733341526),
            (0.07839954688695731, 0.08348760717476816),
        ],
    ],
    [
        [
            (0.22472367021330966, 0.2609782936635283),
            (0.18173609410718664, 0.21105554075433083),
            (0.032483360650585505, 0.03457318559764829),
            (0.026269591816958728, 0.027959652427336095),
        ],
        [
            (0.4669342780471756, 0.60187996859761),
            (0.37761403512368785, 0.4867458532982226),
            (0.05535861213138408, 0.058965450859817664),
            (0.044769017586811385, 0.047685901161905415),
        ],
        [
            (0.6717151806890234, 0.932804410957561),
            (0.5432222301062086, 0.7543674863109358),
            (0.05770898766167456, 0.061380714549800104),
            (0.04666978784458907, 0.04963914706982279),
        ],
    ],
    [
        [
            (0.30650363461270846, 0.3642445576215218),
            (0.2478723017085667, 0.2945679159614173),
            (0.04655388365771779, 0.04918537285911269),
            (0.037648552880269436, 0.03977666234329486),
        ],
        [
            (0.6035332132971668, 0.8164159325343495),
            (0.4880828474564957, 0.660243055859816),
            (0.07931614579564222, 0.08385789387149284),
            (0.06414369488916634, 0.06781664823200043),
        ],
        [
            (0.8338098275715791, 1.2387921949637906),
            (0.6743096583782598, 1.0018226149007325),
            (0.08269667541458377, 0.08731682667548576),
            (0.06687756021086089, 0.07061391892885319),
        ],
    ],
    [
        [
            (0.35914589177063255, 0.433301958984934),
            (0.2904445781037775, 0.3504152700966807),
            (0.05639255792514971, 0.05927605778489919),
            (0.04560517903744611, 0.04793709183226684),
        ],
        [
            (0.6841464031829004, 0.9532751269386728),
            (0.5532754738026566, 0.7709223421588022),
            (0.09606044655485231, 0.10103772823150417),
            (0.07768496455446844, 0.08171013791661301),
        ],
        [
            (0.9235780472679608, 1.4273825018890285),
            (0.7469060413364534, 1.1543373265665549),
            (0.10016562644382314, 0.10522530223037362),
            (0.08100486119873722, 0.08509666743358364),
        ],
    ],
];

/// By pick and η as [`APART`], in `CONFIGS`' order, pJ per ROM word read,
/// low and high: the break-even on the whole run, on the loop basis, and
/// the read energy at which the table form costs what the step form does.
#[cfg(feature = "opt-in")]
const BREAK_EVEN: [[(f64, f64); 9]; 6] = [
    [
        (-538.1818095488287, -487.0998425087752),
        (-556.2827037945519, -505.2007367544984),
        (308.8680230528071, 335.9901004000057),
        (-164.39800053178317, -139.54267455553983),
        (-182.49889477750637, -157.643568801263),
        (122.44556636400286, 135.52656893950652),
        (-59.625000638184396, -47.17350149242502),
        (-77.72589488390759, -65.2743957381482),
        (69.91648885468085, 76.05594090872856),
    ],
    [
        (-197.81536614167035, -175.66260339395055),
        (-215.9162603873935, -193.76349763967374),
        (143.50976890712948, 155.27182466795585),
        (-25.5536227141495, -14.4689837181294),
        (-43.65451695987267, -32.569877963852576),
        (56.86160316602868, 62.69806773880009),
        (23.341116856983927, 28.740969728999623),
        (5.240222611260754, 10.640075483276446),
        (32.48539314352297, 35.14789485665545),
    ],
    [
        (-126.50049228493182, -110.40908662703438),
        (-144.60138653065505, -128.50998087275755),
        (108.8632775623207, 117.40704308600219),
        (3.537580257164477, 11.736932457328217),
        (-14.563313988558699, -6.36396178839496),
        (43.12020135311968, 47.43876272531865),
        (40.72449385597172, 44.64685893729824),
        (22.62359961024855, 26.545964691575065),
        (24.64268737547078, 26.57668520764958),
    ],
    [
        (-275.8925885609386, -250.6820469007022),
        (-293.99348280666175, -268.7829411464254),
        (183.34149950079524, 196.7270893771122),
        (-57.47154595699224, -45.31973226714586),
        (-75.57244020271541, -63.42062651286904),
        (73.13918411715558, 79.5334640727949),
        (4.309381695052987, 10.454584320089493),
        (-13.79151255067019, -7.646309925633682),
        (41.50184852336183, 44.53185932263723),
    ],
    [
        (-163.54380834635992, -147.88825214611626),
        (-181.6447025920831, -165.98914639183943),
        (128.76291896258132, 137.07526930420948),
        (-11.60497481477855, -4.006931617541409),
        (-29.70586906050173, -22.107825863264583),
        (51.4759598827038, 55.474523251998804),
        (31.6949900012493, 35.511114476269476),
        (13.594095755526126, 17.410220230546297),
        (29.14724256516614, 31.028856415225597),
    ],
    [
        (-118.29221631548766, -106.48519592551882),
        (-136.39311056121085, -124.58609017124199),
        (106.77987957913393, 113.04884177484561),
        (6.86906078416879, 12.63294642188274),
        (-11.231833461554386, -5.467947823840436),
        (42.75049456604949, 45.78411653251141),
        (42.72530445791178, 45.60332801139761),
        (24.624410212188604, 27.502433765674436),
        (24.171081832003953, 25.590146910851413),
    ],
];

/// The input's banks held, against [`INPUT`], and where the table form
/// still wins with them (its ROM reads unpriced: any read energy only
/// lowers these M).
#[cfg(feature = "opt-in")]
fn check_input(got: &[Vec<[(f64, f64); 5]>]) {
    assert_eq!(got.len(), INPUT.len());
    for (x, want) in got.iter().zip(INPUT) {
        for (a, b) in x.iter().flatten().zip(want.iter().flatten()) {
            assert!(near(*a, *b), "{got:?}");
        }
    }
    // with the input's banks: idle stopped, no win anywhere at any read
    // energy; a full barrel wins the whole run at each pick's top η, and
    // at the low-cost end at stage2-1MHz's second-highest η too (since
    // #784's direct branches); on the loop basis, nowhere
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
#[cfg(feature = "opt-in")]
const INPUT: [[[(f64, f64); 5]; 3]; 6] = [
    [
        [
            (14.259668571042964, 15.332785635333464),
            (0.1212771844430118, 0.13163623282344042),
            (0.09807797186682136, 0.10645542934399536),
            (-685.6124406578042, -624.2120403072653),
            (-703.7133349035274, -642.3129345529885),
        ],
        [
            (12.335465074051434, 13.263775434209817),
            (0.2447877966422217, 0.2682282416263634),
            (0.19796213725342968, 0.21691864019550383),
            (-291.93430278380066, -258.15291565218826),
            (-310.03519702952383, -276.2538098979115),
        ],
        [
            (8.689673740046695, 9.343618614508745),
            (0.38766043576523496, 0.4198966785358104),
            (0.31350455147421796, 0.3395742967941235),
            (-149.46748731615315, -130.72805668518168),
            (-167.5683815618763, -148.82895093090488),
        ],
    ],
    [
        [
            (6.634219954438226, 7.087095045790181),
            (0.26242041669040755, 0.2832420843357418),
            (0.21222179887871215, 0.2290604725576761),
            (-265.96051081272975, -239.45317987893353),
            (-284.0614050584529, -257.5540741246567),
        ],
        [
            (5.738996536548695, 6.130760541753152),
            (0.5282528218475029, 0.5760100671117399),
            (0.4272029041379494, 0.4658246265911426),
            (-84.50324330792982, -69.65164272340532),
            (-102.60413755365299, -87.7525369691285),
        ],
        [
            (4.042815345711722, 4.318792081723231),
            (0.8387943232940975, 0.9032787297330866),
            (0.6783406658054909, 0.7304897969847668),
            (-18.185730082662523, -10.132254748997704),
            (-36.2866243283857, -28.233148994720878),
        ],
    ],
    [
        [
            (5.036506910959125, 5.359426541314432),
            (0.34704592335470086, 0.37333006891650583),
            (0.28065922261966475, 0.3019154523119487),
            (-178.0334397975706, -158.83703769394901),
            (-196.13433404329376, -176.9379319396722),
        ],
        [
            (4.356879319167157, 4.636224088095552),
            (0.697482442125722, 0.7583277535200306),
            (0.5640604508637254, 0.6132666124889827),
            (-41.041497512985046, -30.15613791927907),
            (-59.14239175870822, -48.25703216500225),
        ],
        [
            (3.0691878726129582, 3.265971284377686),
            (1.1092670389342434, 1.1904078539403085),
            (0.8970744327306478, 0.962693754352971),
            (9.320923813878592, 15.135437085250564),
            (-8.779970431844584, -2.9654571604726114),
        ],
    ],
    [
        [
            (8.47019811809417, 9.004522883086292),
            (0.20701180345208747, 0.22173338186349262),
            (0.16741234493792456, 0.179317820480585),
            (-362.4745393598452, -332.1262595746846),
            (-380.5754336055684, -350.22715382040775),
        ],
        [
            (7.327227314961696, 7.789450153025807),
            (0.4168592091432293, 0.4497410704407458),
            (0.33711786742531763, 0.3637097303719873),
            (-132.3701051207019, -115.77384106485448),
            (-150.47099936642508, -133.87473531057765),
        ],
        [
            (5.161638771132565, 5.487249977022538),
            (0.6613542254113374, 0.7072040237757696),
            (0.5348432305037254, 0.5719223831468121),
            (-48.45263731477912, -39.17655771003133),
            (-66.5535315605023, -57.2774519557545),
        ],
    ],
    [
        [
            (5.954576550579015, 6.2842662991911755),
            (0.29700768872770045, 0.31565993957234467),
            (0.24019284313904235, 0.2552770895452865),
            (-223.96944583858274, -205.1437959016837),
            (-242.0703400843059, -223.24469014740686),
        ],
        [
            (5.1510643956755535, 5.436265721289579),
            (0.5969965232180755, 0.6386616348196208),
            (0.4827965662105743, 0.5164915242709219),
            (-63.876760596409106, -53.53639696057559),
            (-81.97765484213228, -71.63729120629876),
        ],
        [
            (3.6286486762910615, 3.8295577182231724),
            (0.9485960643117267, 1.006598197406119),
            (0.7671383412785348, 0.8140451985243887),
            (-5.127680366281203, 0.6202618196246603),
            (-23.22857461200438, -17.480632426098516),
        ],
    ],
    [
        [
            (4.941340085885402, 5.188607397344523),
            (0.3600541767239207, 0.3805961999981249),
            (0.29117911647968703, 0.3077916391897744),
            (-168.182672059185, -153.99808136672465),
            (-186.28356630490816, -172.0989756124478),
        ],
        [
            (4.274554330963072, 4.48845532517359),
            (0.7228018533123862, 0.7687243530325888),
            (0.5845364910146825, 0.6216744379112693),
            (-36.28916349634651, -28.46853752968527),
            (-54.39005774206968, -46.56943177540845),
        ],
        [
            (3.011194332535451, 3.1618761139845346),
            (1.149724150564951, 1.213522761822218),
            (0.9297924701302868, 0.9813869924534266),
            (12.322649515752786, 16.649536352402894),
            (-5.77824472997039, -1.4513578933202829),
        ],
    ],
];
