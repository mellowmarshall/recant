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
        (15.172711921402598, 16.13778706811025),
        (445.5525212304186, 473.8923240962376),
    ],
    [
        (0.8974991999999999, 2.6295360000000003),
        (1.7949983999999999, 5.259072000000001),
        (6.934788756703993, 7.333946675838593),
        (203.64273906705765, 215.36416488472173),
    ],
    [
        (0.8974991999999999, 2.6295360000000003),
        (1.7949983999999999, 5.259072000000001),
        (5.204566650011832, 5.484864211004128),
        (152.83410143400127, 161.06514711929432),
    ],
    [
        (0.8974991999999999, 2.6295360000000003),
        (1.7949983999999999, 5.259072000000001),
        (8.937521792363045, 9.413819870779562),
        (262.4537649411225, 276.4404412053922),
    ],
    [
        (0.8974991999999999, 2.6295360000000003),
        (1.7949983999999999, 5.259072000000001),
        (6.235287407195294, 6.525931664723654),
        (183.10161289975412, 191.6364933083273),
    ],
    [
        (0.8974991999999999, 2.6295360000000003),
        (1.7949983999999999, 5.259072000000001),
        (5.135757553920134, 5.350859911914691),
        (150.8134958622316, 157.13005933641793),
    ],
];

/// By pick and η as [`APART`], in `CONFIGS`' order, M low and high: with
/// the ROM reads at the [I] memory class, whole run then loop basis; with
/// #388's banks held, whole run then loop basis.
const M_ROM_BANKED: [[[(f64, f64); 4]; 3]; 6] = [
    [
        [
            (0.13204749328059856, 0.1487256436279118),
            (0.10678801944931765, 0.12027579266953987),
            (0.018118067674273944, 0.01929886577310824),
            (0.014652247574840512, 0.01560716983206265),
        ],
        [
            (0.29269772649712045, 0.3550596403331272),
            (0.23670733713608494, 0.2871399890718913),
            (0.030859210415910037, 0.03290380095445333),
            (0.024956126619398476, 0.026609605748547014),
        ],
        [
            (0.44405601024149033, 0.5622311306843693),
            (0.3591121700242223, 0.45468147427040745),
            (0.03216011101121531, 0.03422748829933378),
            (0.02600817686754582, 0.027680083850161064),
        ],
    ],
    [
        [
            (0.2679134481601937, 0.31564096726401225),
            (0.21666406383094977, 0.25526174646545313),
            (0.03986839824394224, 0.04223141704066384),
            (0.03224193948188175, 0.034152934465233584),
        ],
        [
            (0.5407997639806417, 0.7205745530375204),
            (0.4373497313684816, 0.582735252845273),
            (0.06788064627488458, 0.07198296525521945),
            (0.05489570149757384, 0.05821328449877779),
        ],
        [
            (0.7605635940896174, 1.0977148688818648),
            (0.6150747572730965, 0.8877320868095951),
            (0.07076661084449228, 0.07489226825805503),
            (0.057229607525872445, 0.06056606453217514),
        ],
    ],
    [
        [
            (0.3417720641282108, 0.412990694110386),
            (0.27639420427164796, 0.3339893638217741),
            (0.053309824630340286, 0.05627682227138026),
            (0.04311214433557846, 0.04551158255228263),
        ],
        [
            (0.6579318941002421, 0.9193535347705254),
            (0.5320755597700247, 0.7434896393167545),
            (0.09074615028012607, 0.09590694128728562),
            (0.0733872443945032, 0.07756082343606302),
        ],
        [
            (0.8944681554849839, 1.3722111470673561),
            (0.7233646047467989, 1.1097197456843315),
            (0.09462439648423036, 0.09979418305726971),
            (0.07652361768553621, 0.08070447152376399),
        ],
    ],
    [
        [
            (0.21608067734528671, 0.24795681756839105),
            (0.17474642646897215, 0.20052495355453087),
            (0.031071163238775262, 0.03276542059631671),
            (0.025127534812073304, 0.02649769628317992),
        ],
        [
            (0.4513915099467296, 0.573589027717917),
            (0.36504445594447804, 0.4638667098185332),
            (0.05290164028260056, 0.05582947102680745),
            (0.042782041908168415, 0.045149805496018464),
        ],
        [
            (0.6521889224287579, 0.8912556555243443),
            (0.5274311658832879, 0.7207666265515692),
            (0.055140182094462024, 0.05810821237561453),
            (0.04459237121169557, 0.04699264453393399),
        ],
    ],
    [
        [
            (0.29696239503904104, 0.348912672151843),
            (0.24015621371742044, 0.28216887950071284),
            (0.044830384434023235, 0.046971195613371035),
            (0.03625474324368908, 0.03798603688795169),
        ],
        [
            (0.5880494217494365, 0.7848079858467326),
            (0.4755609631566205, 0.6346814193472798),
            (0.07630706181281115, 0.08000707857520412),
            (0.061710221061682426, 0.0647024585678167),
        ],
        [
            (0.8158481946246675, 1.1943683849450513),
            (0.6597839210028414, 0.9658966721173043),
            (0.07954835768912723, 0.08329559849833461),
            (0.06433148677814332, 0.06736191480425194),
        ],
    ],
    [
        [
            (0.35031812275918667, 0.4181942026438858),
            (0.28330548030291924, 0.3381974889188501),
            (0.05468358513500803, 0.057032537008748684),
            (0.04422311706097072, 0.04612273599463346),
        ],
        [
            (0.6706669740392182, 0.9231253663097511),
            (0.5423745357704408, 0.7465399540918671),
            (0.09306015997735839, 0.0971208771577615),
            (0.07525860526940335, 0.07854254451327523),
        ],
        [
            (0.9086241612530842, 1.3861956923597893),
            (0.7348126965032717, 1.1210291757808561),
            (0.09702386064824318, 0.1011325460416086),
            (0.07846408637182964, 0.08178681794966791),
        ],
    ],
];

/// By pick and η as [`APART`], in `CONFIGS`' order, pJ per ROM word read,
/// low and high: the break-even on the whole run, on the loop basis, and
/// the read energy at which the table form costs what the step form does.
const BREAK_EVEN: [[(f64, f64); 9]; 6] = [
    [
        (-571.4052302967581, -524.3540316964738),
        (-589.5061245424813, -542.4549259421971),
        (279.8405831751257, 301.11244244846),
        (-178.09273621814896, -154.61992276473921),
        (-196.19363046387215, -172.72081701046238),
        (110.65797325002933, 121.15985585943187),
        (-67.89948792408018, -56.41806919730829),
        (-86.00038216980336, -74.51896344303147),
        (62.627614057420516, 67.38820230998446),
    ],
    [
        (-207.99942333599017, -187.90221417755453),
        (-226.10031758171337, -206.0031084232777),
        (127.73062790446838, 136.8165814555524),
        (-29.779339676145206, -19.43421996264842),
        (-47.88023392186838, -37.535114208371596),
        (50.481004281779136, 55.11246380825898),
        (20.778683123230962, 25.682797799410988),
        (2.6777888775077865, 7.58190355368781),
        (28.5857911563418, 30.619204558660343),
    ],
    [
        (-131.67281184266366, -117.23678541966324),
        (-149.77370608838683, -135.33767966538642),
        (95.78276896047495, 102.30930030657224),
        (1.3711229204508135, 8.959015422116353),
        (-16.729771325272363, -9.141878823606822),
        (37.84195437308726, 41.24044102635133),
        (39.403878923136205, 42.92655356361199),
        (21.30298467741303, 24.825659317888814),
        (21.43594120533161, 22.896562397724004),
    ],
    [
        (-292.7221396716224, -269.73426786557377),
        (-310.8230339173456, -287.83516211129694),
        (164.7269209189672, 175.11974381399892),
        (-64.4365519850762, -53.08543155111823),
        (-82.53744623079938, -71.1863257968414),
        (65.54861707957389, 70.62608271240535),
        (0.10467245279854756, 5.714165721711874),
        (-17.99622179292463, -12.386728524011302),
        (36.86546787148532, 39.19135532444938),
    ],
    [
        (-173.45003891932126, -159.3150655679511),
        (-191.55093316504443, -177.4159598136743),
        (114.80637049254968, 121.19679566571126),
        (-15.720345885950055, -8.686293398732037),
        (-33.82124013167323, -26.78718764445521),
        (45.78426885980919, 48.93118301544522),
        (29.209413073595872, 32.65862483794531),
        (11.108518827872697, 14.557730592222136),
        (25.693375067193415, 27.12353604265537),
    ],
    [
        (-124.91863240631567, -114.38587290891819),
        (-143.01952665203885, -132.48676715464134),
        (94.4938706638694, 99.25573400537333),
        (4.102110388866895, 9.379562814997595),
        (-13.998783856856281, -8.72133143072558),
        (37.74222372211177, 40.103603138751076),
        (41.05203167102381, 43.62223234041278),
        (22.95113742530064, 25.521338094689607),
        (21.147489029584953, 22.21318199006331),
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
            (15.172711921402598, 16.13778706811025),
            (0.11522753876838535, 0.12371375406742383),
            (0.09318556789978287, 0.10004844807940963),
            (-726.5762597978184, -670.2454924791911),
            (-744.6771540435415, -688.3463867249143),
        ],
        [
            (13.128561658600873, 13.96361663324007),
            (0.2325034085462016, 0.2520100262708617),
            (0.18802763988184265, 0.20380282062340294),
            (-312.35828076853426, -280.85609255897833),
            (-330.4591750142574, -298.95698680470156),
        ],
        [
            (9.256101011912081, 9.844844348520962),
            (0.3679237337922399, 0.3941984971442084),
            (0.2975432994898363, 0.3187919417029368),
            (-162.5614528137048, -145.4190404656937),
            (-180.66234705942796, -163.51993471141688),
        ],
    ],
    [
        [
            (6.934788756703993, 7.333946675838593),
            (0.2535890105117508, 0.27097040672060424),
            (0.2050797596673568, 0.21913625426860683),
            (-278.5181413728998, -254.58287529970826),
            (-296.61903561862295, -272.68376954543146),
        ],
        [
            (6.000496302400247, 6.3458774959550635),
            (0.5103213194104418, 0.5509259346749451),
            (0.41270153358231687, 0.44553885852406133),
            (-90.79739252186698, -77.13129979342003),
            (-108.89828676759016, -95.2321940391432),
        ],
        [
            (4.23056244400049, 4.4740684196199725),
            (0.8096865947972443, 0.8632038567104271),
            (0.6548009786851742, 0.6980808794547777),
            (-22.24120552696108, -14.995687239055263),
            (-40.34209977268426, -33.09658148477844),
        ],
    ],
    [
        [
            (5.204566650011832, 5.484864211004128),
            (0.3391128668705129, 0.36129416664115377),
            (0.2742436870492484, 0.2921819077035769),
            (-184.4118907946264, -167.28069551593086),
            (-202.5127850403496, -185.38158976165403),
        ],
        [
            (4.503379127273489, 4.745913476525316),
            (0.6813060257053538, 0.7337108043073165),
            (0.5509784344740031, 0.5933586597819667),
            (-44.262660507677225, -34.34270695551336),
            (-62.36355475340041, -52.44360120123654),
        ],
        [
            (3.1750418043450908, 3.3460371116689944),
            (1.0827333598767637, 1.1507680047700142),
            (0.8756164030107576, 0.9306366446040549),
            (7.2304451570881865, 12.397305444909192),
            (-10.87044908863499, -5.703588800813984),
        ],
    ],
    [
        [
            (8.937521792363045, 9.413819870779562),
            (0.198016325943389, 0.21013909652420967),
            (0.16013761973648877, 0.16994141554057393),
            (-383.2396384291182, -355.67197740752613),
            (-401.34053267484137, -373.7728716532493),
        ],
        [
            (7.733410252165411, 8.145538863237487),
            (0.3986156760142469, 0.4261041022910899),
            (0.32236415478601615, 0.34459429734271657),
            (-142.75904105466742, -127.44514551424717),
            (-160.85993530039062, -145.5460397599703),
        ],
        [
            (5.452328162217585, 5.7428934315274205),
            (0.6319267490400908, 0.669498824840549),
            (0.5110449603434638, 0.5414298427948452),
            (-55.115456696503564, -46.71206660730336),
            (-73.21635094222674, -64.81296085302654),
        ],
    ],
    [
        [
            (6.235287407195294, 6.525931664723654),
            (0.286027890299477, 0.3014545459717184),
            (0.23131337940237642, 0.24378905739547985),
            (-236.1993818493564, -219.26975217559817),
            (-254.30027609507957, -237.37064642132134),
        ],
        [
            (5.3952355787490385, 5.646722661311837),
            (0.5747361846891229, 0.6097421154396734),
            (0.46479442618716005, 0.4931040435904046),
            (-70.01575609087155, -60.56355857901125),
            (-88.11665033659474, -78.66445282473444),
        ],
        [
            (3.8038321941571387, 3.9811394955908295),
            (0.9125251299978996, 0.9602535238530073),
            (0.737967445721474, 0.7765658357753714),
            (-9.070774384008251, -3.916684721257952),
            (-27.171668629731425, -22.017578966981127),
        ],
    ],
    [
        [
            (5.135757553920134, 5.350859911914691),
            (0.34917720393326807, 0.36620551824541614),
            (0.2823828087796258, 0.29615376281122296),
            (-176.36920848241846, -163.76815708122712),
            (-194.47010272814165, -181.8690513269503),
        ],
        [
            (4.443840366807198, 4.629962965355878),
            (0.7007091510237623, 0.739404125088002),
            (0.5666699199570084, 0.597962900537731),
            (-40.41676427801654, -33.349671481225464),
            (-58.517658523739705, -51.45056572694864),
        ],
        [
            (3.1330648692221947, 3.2642878940717983),
            (1.1137548027416115, 1.16636110200924),
            (0.9007037285002146, 0.943246925419603),
            (9.664648074179599, 13.496608597891687),
            (-8.436246171543576, -4.60428564783149),
        ],
    ],
];
