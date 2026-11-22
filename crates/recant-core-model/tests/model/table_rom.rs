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
        (15.016303137583927, 16.119316440814714),
        (440.9595171363587, 473.34992702161674),
    ],
    [
        (0.8974991999999999, 2.6295360000000003),
        (1.7949983999999999, 5.259072000000001),
        (6.971499244759787, 7.435819183068337),
        (204.72075666823451, 218.35569024125675),
    ],
    [
        (0.8974991999999999, 2.6295360000000003),
        (1.7949983999999999, 5.259072000000001),
        (5.285921286263288, 5.616419757635748),
        (155.22311161777, 164.92832634441896),
    ],
    [
        (0.8974991999999999, 2.6295360000000003),
        (1.7949983999999999, 5.259072000000001),
        (8.895537934202501, 9.442832561110311),
        (261.22089279860035, 277.29241001568164),
    ],
    [
        (0.8974991999999999, 2.6295360000000003),
        (1.7949983999999999, 5.259072000000001),
        (6.260002142588256, 6.598037059207787),
        (183.8273706102359, 193.7538959501979),
    ],
    [
        (0.8974991999999999, 2.6295360000000003),
        (1.7949983999999999, 5.259072000000001),
        (5.1910435697656885, 5.444203918575985),
        (152.43699098138856, 159.87114199356787),
    ],
];

/// By pick and η as [`APART`], in `CONFIGS`' order, M low and high: with
/// the ROM reads at the [I] memory class, whole run then loop basis; with
/// #388's banks held, whole run then loop basis.
const M_ROM_BANKED: [[[(f64, f64); 4]; 3]; 6] = [
    [
        [
            (0.13218811366471375, 0.1502338451787096),
            (0.1069017404442475, 0.12149548910253344),
            (0.018138828608929923, 0.019499907294836052),
            (0.014669037133193716, 0.015769753955388408),
        ],
        [
            (0.29306422285637834, 0.3586294261357662),
            (0.23700372610469164, 0.2900269076059073),
            (0.03091586948150214, 0.03326947335708412),
            (0.025001947325631588, 0.02690532837586896),
        ],
        [
            (0.44469234127968277, 0.5678593507009644),
            (0.3596267767736159, 0.45923306744090436),
            (0.03222056234770256, 0.03460936906596654),
            (0.026057064418048725, 0.027988914330175117),
        ],
    ],
    [
        [
            (0.26476111461821433, 0.31406937058430145),
            (0.2141147427705621, 0.2539907818100105),
            (0.039322165341420134, 0.04200895072562065),
            (0.03180019592152172, 0.03397302391496538),
        ],
        [
            (0.5356774323714776, 0.7174998497126899),
            (0.43320725479497413, 0.5802487120538083),
            (0.0669973926410432, 0.07165346354268207),
            (0.05418140617938174, 0.057946813440427174),
        ],
        [
            (0.754671781924126, 1.0937144512439352),
            (0.6103099947131345, 0.8844969123590144),
            (0.06984823165850647, 0.07455244238046041),
            (0.056486905851358266, 0.060291244226810904),
        ],
    ],
    [
        [
            (0.3351974535200611, 0.4070857905957306),
            (0.2710772563459281, 0.32921401416762036),
            (0.0520610512408308, 0.05541029387530538),
            (0.04210224983706378, 0.044810813087338724),
        ],
        [
            (0.6480917143421303, 0.9078422370370938),
            (0.5241177161087213, 0.734180347215068),
            (0.08868336784640911, 0.09449646292099516),
            (0.07171905331280364, 0.07642015663906294),
        ],
        [
            (0.8837441138149318, 1.3570086625518276),
            (0.7146919738472233, 1.0974253569625976),
            (0.09247564798222363, 0.0983299980867012),
            (0.07478590505560853, 0.07952037170308651),
        ],
    ],
    [
        [
            (0.21549022386262917, 0.24907589514777076),
            (0.1742689213197001, 0.2014299618613387),
            (0.030975636255690296, 0.03292009651553299),
            (0.025050281264321857, 0.026622784118315947),
        ],
        [
            (0.45045569893852533, 0.5761780050992593),
            (0.36428765699538596, 0.4659604395826047),
            (0.052775482299694775, 0.056131597897717496),
            (0.04268001678979982, 0.045394138268760646),
        ],
        [
            (0.6511864586260998, 0.8953305305128053),
            (0.5266204642077323, 0.7240620153447259),
            (0.055011011497762156, 0.058425283269469386),
            (0.04448790976490874, 0.04724906267515409),
        ],
    ],
    [
        [
            (0.2942111887602159, 0.34761696676194326),
            (0.23793128795538457, 0.28112103066284677),
            (0.04434009643701316, 0.04678565134596876),
            (0.03585824284175247, 0.03783598553639775),
        ],
        [
            (0.5837727254756429, 0.7824081303685345),
            (0.47210235963815594, 0.6327406342016142),
            (0.07552534217492805, 0.07974650272660967),
            (0.06107803721767121, 0.06449172848808248),
        ],
        [
            (0.8111022108405547, 1.1913443317562227),
            (0.6559458003687223, 0.9634510925555767),
            (0.07873641684418717, 0.08302748110318234),
            (0.06367486276668324, 0.06714508580661713),
        ],
    ],
    [
        [
            (0.3453864527264407, 0.4140584263298479),
            (0.2793171934957218, 0.33485284866488474),
            (0.05374518012816913, 0.05642478552553296),
            (0.04346422032138094, 0.04563124179358809),
        ],
        [
            (0.6634081483412128, 0.9152829752057533),
            (0.5365042568233758, 0.7401977404463324),
            (0.09152801450116638, 0.09615380709094855),
            (0.07401954516424031, 0.07776046607666134),
        ],
        [
            (0.9008285576794732, 1.3758411184418469),
            (0.728508320362871, 1.1126553368425511),
            (0.0954295958854593, 0.10012853604882511),
            (0.07717478982960939, 0.08097486585597055),
        ],
    ],
];

/// By pick and η as [`APART`], in `CONFIGS`' order, pJ per ROM word read,
/// low and high: the break-even on the whole run, on the loop basis, and
/// the read energy at which the table form costs what the step form does.
const BREAK_EVEN: [[(f64, f64); 9]; 6] = [
    [
        (-570.642920315876, -517.9668152216466),
        (-588.7438145615993, -536.0677094673697),
        (277.97222278878445, 301.8747524293421),
        (-177.68844584053434, -151.9671452948154),
        (-195.7893400862575, -170.0680395405386),
        (110.00956826477575, 121.56414623704654),
        (-67.59456393172732, -54.7499722460942),
        (-85.69545817745049, -72.85086649181738),
        (62.333165110212285, 67.69312630233733),
    ],
    [
        (-212.20464933551253, -189.4023412383564),
        (-230.3055435812357, -207.5032354840796),
        (128.8814336317052, 139.22830427049723),
        (-31.452485289699773, -19.996960724912906),
        (-49.553379535422955, -38.097854970636085),
        (50.97830002052409, 56.12722776954089),
        (19.807365785955007, 25.36750233124529),
        (1.7064715402318331, 7.266608085522116),
        (28.90068511741268, 31.22089247277819),
    ],
    [
        (-137.10329732057863, -120.56026097519023),
        (-155.2041915663018, -138.6611552209134),
        (97.64336352260264, 105.15000084673902),
        (-0.8125697457151276, 7.653935089733555),
        (-18.913463991438306, -10.446959155989623),
        (38.609843816966524, 42.41663532873011),
        (38.12015106013621, 42.154020814116556),
        (20.019256814413033, 24.053126568393377),
        (21.895784547492724, 23.579091098965723),
    ],
    [
        (-293.92204802334606, -268.0196855747292),
        (-312.0229422690693, -286.12057982045235),
        (164.55516842854675, 176.30873268848984),
        (-64.87205239689216, -52.344161185874796),
        (-82.97294664261534, -70.44505543159796),
        (65.53502900219941, 71.16176996674216),
        (-0.11868261644099813, 6.197374137386978),
        (-18.219576862164175, -11.903520108336199),
        (36.90024989003777, 39.53589763317652),
    ],
    [
        (-176.42971053912913, -160.3259335692707),
        (-194.5306047848523, -178.42682781499389),
        (115.68760134459853, 122.99491849833294),
        (-16.89919079720109, -9.056116650565952),
        (-35.00008504292427, -27.15701089628913),
        (46.17161067110104, 49.694713436499875),
        (28.530760968572622, 32.45752129765006),
        (10.429866722849448, 14.356627051926887),
        (25.94206818030393, 27.580678693565556),
    ],
    [
        (-128.77547575532046, -116.64595023838517),
        (-146.87637000104365, -134.74684448410832),
        (95.86718952033972, 101.37113372190552),
        (2.5583334879884108, 8.501272042076884),
        (-15.542560757734764, -9.599622203646291),
        (38.31791652282332, 40.98779540325462),
        (40.150815010046756, 43.10849007593863),
        (22.049920764323584, 25.007595830215458),
        (21.49749098334891, 22.731708774003046),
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
            (15.016303137583927, 16.119316440814714),
            (0.11535957444933914, 0.1250034106956489),
            (0.0932923463664951, 0.10109140522820752),
            (-725.6363476314021, -662.3543453907228),
            (-743.7372418771254, -680.455239636446),
        ],
        [
            (12.990906934050297, 13.945146005944533),
            (0.23283631096303925, 0.2547074019563307),
            (0.18829686112096486, 0.20598421309065623),
            (-311.7763882053856, -276.879711968376),
            (-329.87728245110884, -294.98060621409917),
        ],
        [
            (9.153974182645408, 9.826373721225425),
            (0.3686153197580148, 0.39859902957961835),
            (0.29810259140617057, 0.3223506926615887),
            (-162.0789266358179, -142.76895477153082),
            (-180.1798208815411, -160.869849017254),
        ],
    ],
    [
        [
            (6.971499244759787, 7.435819183068337),
            (0.2501137170189921, 0.2695400607937115),
            (0.20226925793137776, 0.21797952039304816),
            (-283.70291071116964, -256.4359878225851),
            (-301.8038049568928, -274.5368820683083),
        ],
        [
            (6.031184709690678, 6.4328772601755695),
            (0.5035063883449649, 0.5481880580526618),
            (0.4071902362976388, 0.4433247125775802),
            (-93.30707432984948, -77.98912139501557),
            (-111.40796857557265, -96.09001564073876),
        ],
        [
            (4.249842555531347, 4.532893096588009),
            (0.7991764086441492, 0.8592791878554356),
            (0.6463012947044441, 0.69490696374001),
            (-23.77814475816047, -15.49636839501766),
            (-41.87903900388364, -33.59726264074084),
        ],
    ],
    [
        [
            (5.285921286263288, 5.616419757635748),
            (0.33116658117376885, 0.3557178012983508),
            (0.26781745289325004, 0.2876722498835807),
            (-191.10733345169157, -171.3864271892603),
            (-209.2082276974147, -189.48732143498344),
        ],
        [
            (4.572957196015318, 4.858878094395392),
            (0.6656347063738235, 0.722649259530839),
            (0.5383048947346628, 0.5844130870233846),
            (-47.53255142259389, -36.3168071796445),
            (-65.63344566831707, -54.417701425367675),
        ],
        [
            (3.2223102146122025, 3.4237828704734934),
            (1.0581393703727229, 1.1338482382400537),
            (0.855727018030818, 0.9169534741599189),
            (5.199161920967996, 11.170268750537677),
            (-12.90173232475518, -6.930625495185498),
        ],
    ],
    [
        [
            (8.895537934202501, 9.442832561110311),
            (0.19740540353084546, 0.21113229860986427),
            (0.15964356117580036, 0.17074462718060562),
            (-384.7185149570991, -353.5537041728302),
            (-402.81940920282227, -371.65459841855335),
        ],
        [
            (7.695709414809546, 8.169185043166438),
            (0.3975056872781382, 0.4282325914253058),
            (0.32146649671015837, 0.34631562603601707),
            (-143.42190858118485, -126.34136709750504),
            (-161.52280282690805, -144.4422613432282),
        ],
        [
            (5.422741126384475, 5.756373235373766),
            (0.630440672756959, 0.6731551952474122),
            (0.5098431568174474, 0.544386783092775),
            (-55.46842526426566, -45.94436746246374),
            (-73.56931950998883, -64.04526170818691),
        ],
    ],
    [
        [
            (6.260002142588256, 6.598037059207787),
            (0.2828871231699473, 0.30026026715754117),
            (0.22877341220586717, 0.2428232331600644),
            (-239.87237456997315, -220.51826186338852),
            (-257.9732688156963, -238.61915610911169),
        ],
        [
            (5.415654205713119, 5.708095034992377),
            (0.568626640387802, 0.6075257505506892),
            (0.4598535816510996, 0.49131164896789803),
            (-71.78471997982011, -61.12971478242288),
            (-89.88561422554328, -79.23060902814606),
        ],
        [
            (3.816112226259828, 4.022179117106156),
            (0.9031771370118078, 0.9571532631019048),
            (0.7304076380188803, 0.7740586264587721),
            (-10.14403823437119, -4.235865493309824),
            (-28.244932480094366, -22.336759739033),
        ],
    ],
    [
        [
            (5.1910435697656885, 5.444203918575985),
            (0.3431567859603151, 0.36229133116296547),
            (0.27751404152311643, 0.29298832380208717),
            (-181.12359035701263, -166.55983071690142),
            (-199.22448460273583, -184.66072496262458),
        ],
        [
            (4.49087656845722, 4.709890696012681),
            (0.6889129324144081, 0.731795593221062),
            (0.5571302097286037, 0.5918098110030361),
            (-42.72907705059507, -34.68023342385792),
            (-60.82997129631825, -52.781127669581096),
        ],
        [
            (3.1644725325029746, 3.3187996845220855),
            (1.0953777955671038, 1.1547501877770907),
            (0.8858420741755738, 0.9338570725413486),
            (8.239279581949775, 12.68086957110233),
            (-9.8616146637734, -5.420024674620845),
        ],
    ],
];
