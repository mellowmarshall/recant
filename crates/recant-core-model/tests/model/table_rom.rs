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
        (15.14832486294988, 16.202016414698),
        (444.83638587931665, 475.7784435623817),
    ],
    [
        (0.8974991999999999, 2.6295360000000003),
        (1.7949983999999999, 5.259072000000001),
        (7.020334548703896, 7.463385841029433),
        (206.15482415136248, 219.1651957548451),
    ],
    [
        (0.8974991999999999, 2.6295360000000003),
        (1.7949983999999999, 5.259072000000001),
        (5.276790885080143, 5.588853099674652),
        (154.95499387533417, 164.11882083083063),
    ],
    [
        (0.8974991999999999, 2.6295360000000003),
        (1.7949983999999999, 5.259072000000001),
        (8.978385290001837, 9.502513585625742),
        (263.65373726601547, 279.0449662548175),
    ],
    [
        (0.8974991999999999, 2.6295360000000003),
        (1.7949983999999999, 5.259072000000001),
        (6.295390244431551, 6.617930734046263),
        (184.86655583167266, 194.33808136324316),
    ],
    [
        (0.8974991999999999, 2.6295360000000003),
        (1.7949983999999999, 5.259072000000001),
        (5.203688812096049, 5.444203918575985),
        (152.80832338597438, 159.87114199356787),
    ],
];

/// By pick and η as [`APART`], in `CONFIGS`' order, M low and high: with
/// the ROM reads at the [I] memory class, whole run then loop basis; with
/// #388's banks held, whole run then loop basis.
const M_ROM_BANKED: [[[(f64, f64); 4]; 3]; 6] = [
    [
        [
            (0.13156072330687565, 0.14895864562716135),
            (0.10639436410509384, 0.12046422352429845),
            (0.01804624067546273, 0.01932993600752871),
            (0.01459416042183611, 0.015632296615730838),
        ],
        [
            (0.29180554285821847, 0.3557097040938853),
            (0.23598582004086097, 0.2876657016000317),
            (0.030758109335835615, 0.03297954709178495),
            (0.024874365248265192, 0.026670862344833866),
        ],
        [
            (0.4429595369032992, 0.563413860986233),
            (0.3582254419746743, 0.45563795911794897),
            (0.032056097437054655, 0.03430772040201906),
            (0.025924060135720715, 0.027744968287791463),
        ],
    ],
    [
        [
            (0.26392083119025384, 0.31200390124334854),
            (0.2134351978521493, 0.25232041780177483),
            (0.039176919114736884, 0.04171663498953868),
            (0.031682733965261556, 0.03373662549698307),
        ],
        [
            (0.5342733112689821, 0.7131677159845325),
            (0.43207172917553766, 0.5767452757573203),
            (0.06675008095370216, 0.07115512006065373),
            (0.053981402948561616, 0.057543798493841274),
        ],
        [
            (0.7530054527130777, 1.0876006236129787),
            (0.6089624189903583, 0.8795526038549749),
            (0.06959023626019561, 0.07403376647556052),
            (0.056278262605445904, 0.05987178626328379),
        ],
    ],
    [
        [
            (0.3365540586981561, 0.40773991187587405),
            (0.2721743554013082, 0.3297430080489183),
            (0.05231785419202136, 0.055506209438360946),
            (0.04230992874004837, 0.0448883808832779),
        ],
        [
            (0.6501589679680767, 0.9091486775091407),
            (0.5257895230846032, 0.7352368776123688),
            (0.08912044131877923, 0.09465992729797922),
            (0.07207251864038133, 0.07655235178063638),
        ],
        [
            (0.8860401806535456, 1.358780515551063),
            (0.7165488241677196, 1.0988582707411396),
            (0.09293178983050535, 0.09850016821299806),
            (0.07515479115375237, 0.07965798984565939),
        ],
    ],
    [
        [
            (0.21428736959051223, 0.24687598524512688),
            (0.1732961620327626, 0.19965087453727212),
            (0.030781000450287414, 0.0326162402449278),
            (0.024892877502565247, 0.02637705276417178),
        ],
        [
            (0.44830785174424054, 0.571443205983929),
            (0.36255067326128315, 0.46213136409275746),
            (0.052444070752422224, 0.055613910349429946),
            (0.04241200123057474, 0.04497547959829482),
        ],
        [
            (0.6485041199180631, 0.8883916587300974),
            (0.5244512322821039, 0.7184504860647755),
            (0.05466544146743849, 0.05788610041818199),
            (0.044208444110525685, 0.046813020555917004),
        ],
    ],
    [
        [
            (0.2934615052820682, 0.3457801156889962),
            (0.23732501204770678, 0.279635552345689),
            (0.04420671867440212, 0.04652254702156942),
            (0.03575037902128943, 0.03762321065507947),
        ],
        [
            (0.5825670140235235, 0.778665862118939),
            (0.47112728972353374, 0.6297142275300905),
            (0.07529835778961433, 0.07929854978877734),
            (0.06089447286251858, 0.06412946483695835),
        ],
        [
            (0.8097116811973785, 1.1860789421565183),
            (0.654821266287149, 0.9591929236724565),
            (0.07849966369241504, 0.0825606769888308),
            (0.06348339832046006, 0.06676757703606845),
        ],
    ],
    [
        [
            (0.3453864527264407, 0.4131243437613224),
            (0.2793171934957218, 0.3340974475208206),
            (0.05374518012816913, 0.056287601239059085),
            (0.04346422032138094, 0.04552029960234949),
        ],
        [
            (0.6634081483412128, 0.9134478763349969),
            (0.5365042568233758, 0.7387136791511639),
            (0.09152801450116638, 0.09592035238338346),
            (0.07401954516424031, 0.07757166911253406),
        ],
        [
            (0.9008285576794732, 1.3733252311306936),
            (0.728508320362871, 1.1106207156888968),
            (0.0954295958854593, 0.0998851653357202),
            (0.07717478982960939, 0.08077804972717652),
        ],
    ],
];

/// By pick and η as [`APART`], in `CONFIGS`' order, pJ per ROM word read,
/// low and high: the break-even on the whole run, on the loop basis, and
/// the read energy at which the table form costs what the step form does.
const BREAK_EVEN: [[(f64, f64); 9]; 6] = [
    [
        (-574.056618134736, -523.3588234454796),
        (-592.1575123804593, -541.4597176912029),
        (280.41892297972953, 303.42376622133094),
        (-179.08116927435162, -154.13288254533103),
        (-197.18206352007482, -172.23377679105423),
        (110.97831902464175, 122.18735498435598),
        (-68.42696326237179, -56.06476467193545),
        (-86.52785750809498, -74.16565891765862),
        (62.8818190924242, 68.04048091023785),
    ],
    [
        (-213.34254860846593, -191.39686418334978),
        (-231.4434428541891, -209.49775842907297),
        (129.7864767005918, 139.74464220116027),
        (-31.916726434305527, -20.7980746067292),
        (-50.017620680028706, -38.89896885245238),
        (51.33664435872304, 56.334964018644065),
        (19.52989934240683, 24.881155954833478),
        (1.4290050966836545, 6.7802617091103),
        (29.103634169223632, 31.33667734207835),
    ],
    [
        (-135.96539804762523, -120.18735872648875),
        (-154.06629229334837, -138.28825297221192),
        (97.47415383945177, 104.63366291607606),
        (-0.3483286011093566, 7.803713846977327),
        (-18.449222846832534, -10.29718039874585),
        (38.542846638589, 42.20889907962693),
        (38.39761750368437, 42.24494965395117),
        (20.296723257961197, 24.14405540822799),
        (21.85784055793767, 23.463306229665545),
    ],
    [
        (-296.3869222363015, -271.40500958290625),
        (-314.48781648202464, -289.50590382862947),
        (166.0913072015937, 177.42720431485668),
        (-65.87847606681564, -53.70490917453239),
        (-83.9793703125388, -71.80580342025557),
        (66.14371282773203, 71.61212779604789),
        (-0.7197198944482205, 5.371893503790031),
        (-18.820614140171394, -12.729000741933145),
        (37.24471737247861, 39.78670642211937),
    ],
    [
        (-177.2513352767809, -161.77196874586804),
        (-195.35222952250405, -179.8728629915912),
        (116.34376031094736, 123.36774237378853),
        (-17.234665353842253, -9.637357752844583),
        (-35.33555959956543, -27.73825199856776),
        (46.431608893138275, 49.84483271293511),
        (28.33041520923689, 32.10491870159194),
        (10.229520963513712, 14.004024455868759),
        (26.089206857606378, 27.664281623213185),
    ],
    [
        (-128.77547575532046, -117.16266247424541),
        (-146.87637000104365, -135.2635567199686),
        (96.10165502440833, 101.37113372190552),
        (2.5583334879884108, 8.293576963566418),
        (-15.542560757734764, -9.807317282156758),
        (38.41082177492421, 40.98779540325462),
        (40.150815010046756, 42.98249447173207),
        (22.049920764323584, 24.881600226008896),
        (21.550068096382486, 22.731708774003046),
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
            (15.14832486294988, 16.202016414698),
            (0.11477066811549504, 0.123912971691016),
            (0.09281609241066473, 0.10020955719957748),
            (-729.8452375068322, -669.0157932815363),
            (-747.9461317525553, -687.1166875272594),
        ],
        [
            (13.105121593396726, 14.016691422570895),
            (0.2316503268261383, 0.2524890907580925),
            (0.18733774486717247, 0.20419024446999703),
            (-313.8570483375333, -280.14366709722265),
            (-331.95794258325645, -298.2445613429458),
        ],
        [
            (9.234454941090107, 9.87678782241244),
            (0.36673360611628925, 0.3951226508546279),
            (0.2965808323179944, 0.31953931328834606),
            (-163.3960769394145, -144.8576006439557),
            (-181.49697118513768, -162.95849488967886),
        ],
    ],
    [
        [
            (7.020334548703896, 7.463385841029433),
            (0.2491896405538452, 0.26766134875897557),
            (0.20152194881492924, 0.21646018873198647),
            (-285.1058740029797, -258.9000809978103),
            (-303.2067682487029, -277.0009752435335),
        ],
        [
            (6.07343311682666, 6.456725732384356),
            (0.5016550568985702, 0.5443803922571961),
            (0.4056930475696057, 0.44024541831064073),
            (-94.00062770723203, -79.1964699608317),
            (-112.10152195295521, -97.29736420655487),
        ],
        [
            (4.279612673210121, 4.549697796983682),
            (0.7962239347058632, 0.8532925955845677),
            (0.6439136019394228, 0.6900655516391527),
            (-24.21719485935934, -16.268965902956143),
            (-42.318089105082514, -34.36986014867932),
        ],
    ],
    [
        [
            (5.276790885080143, 5.588853099674652),
            (0.33280065280203497, 0.3563349235224152),
            (0.2691389416128432, 0.2881713222887339),
            (-189.70437015988153, -170.92573262149014),
            (-207.8052644056047, -189.0266268672133),
        ],
        [
            (4.565058301663358, 4.835029622186604),
            (0.6688981034578017, 0.7238971808117347),
            (0.5409440339005549, 0.5854222924138446),
            (-46.838998045211305, -36.09107751517034),
            (-64.9398922909345, -54.19197176089352),
        ],
        [
            (3.2167443002894873, 3.406978170077821),
            (1.0633601026657054, 1.1358141570728255),
            (0.8599490721402283, 0.9185433307587392),
            (5.638212022166867, 11.314715997321487),
            (-12.462682223556309, -6.786178248401689),
        ],
    ],
    [
        [
            (8.978385290001837, 9.502513585625742),
            (0.19616186322460852, 0.20918044626927482),
            (0.1586378987197456, 0.16916614628308382),
            (-387.75724517501055, -357.73563737138545),
            (-405.8581394207338, -375.8365316171086),
        ],
        [
            (7.767382334506244, 8.220816302079175),
            (0.39501183164412634, 0.42429638295385613),
            (0.3194496927759653, 0.3431323781275353),
            (-144.92478666373077, -128.39127777555396),
            (-163.02568090945394, -146.49217202127713),
        ],
        [
            (5.473245071938784, 5.792754930162594),
            (0.6264718922738798, 0.6669346718199786),
            (0.5066335676242885, 0.5393561887191117),
            (-56.41928653062701, -47.25546295715981),
            (-74.52018077635019, -65.35635720288298),
        ],
    ],
    [
        [
            (6.295390244431551, 6.617930734046263),
            (0.28203308313125397, 0.29856791469807165),
            (0.2280827421901276, 0.24145461219750738),
            (-240.88528464261032, -222.30456725001756),
            (-258.98617888833354, -240.40546149574075),
        ],
        [
            (5.446269166892765, 5.725305454629956),
            (0.5669199860295822, 0.6041294792077037),
            (0.4584733946117927, 0.48856505316952703),
            (-72.28567934066876, -62.005330511428845),
            (-90.38657358639193, -80.10622475715203),
        ],
        [
            (3.8376848974877786, 4.034306348702431),
            (0.9004530309725977, 0.9517616745051235),
            (0.7282046284692858, 0.7696983992887468),
            (-10.46099198982496, -4.795897620405936),
            (-28.561886235548137, -22.89679186612911),
        ],
    ],
    [
        [
            (5.203688812096049, 5.444203918575985),
            (0.3431567859603151, 0.36140809767937304),
            (0.27751404152311643, 0.2922740447795863),
            (-181.12359035701263, -167.1981318213228),
            (-199.22448460273583, -185.29902606704596),
        ],
        [
            (4.501816222829346, 4.709890696012681),
            (0.6889129324144081, 0.7300291181107292),
            (0.5571302097286037, 0.5903812463725959),
            (-42.72907705059507, -34.99311748671576),
            (-60.82997129631825, -53.09401173243894),
        ],
        [
            (3.172181102366332, 3.3187996845220855),
            (1.0953777955671038, 1.1519370324065172),
            (0.8858420741755738, 0.9315820479803872),
            (8.239279581949775, 12.48075310282503),
            (-9.8616146637734, -5.620141142898144),
        ],
    ],
];
