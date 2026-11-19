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
    [
        (0.8974991999999999, 2.6295360000000003),
        (1.7949983999999999, 5.259072000000001),
        (15.151865800722542, 15.897264547894578),
        (444.94036687890997, 466.8292877814427),
    ],
    [
        (0.8974991999999999, 2.6295360000000003),
        (1.7949983999999999, 5.259072000000001),
        (6.844051524092328, 7.147987175614505),
        (200.97820533248048, 209.90339263775672),
    ],
    [
        (0.8974991999999999, 2.6295360000000003),
        (1.7949983999999999, 5.259072000000001),
        (5.135902794317881, 5.3490703327157885),
        (150.81776090237318, 157.07750765494248),
    ],
    [
        (0.8974991999999999, 2.6295360000000003),
        (1.7949983999999999, 5.259072000000001),
        (8.896828655461007, 9.26305197727024),
        (261.2587953247877, 272.0130840248396),
    ],
    [
        (0.8974991999999999, 2.6295360000000003),
        (1.7949983999999999, 5.259072000000001),
        (6.169938080392966, 6.391260033681473),
        (181.1826047838473, 187.68180906599247),
    ],
    [
        (0.8974991999999999, 2.6295360000000003),
        (1.7949983999999999, 5.259072000000001),
        (5.105330116154069, 5.27008098721188),
        (149.91998244937045, 154.75795514370273),
    ],
];

/// By pick and η as [`APART`], in `CONFIGS`' order, M low and high: with
/// the ROM reads at the [I] memory class, whole run then loop basis; with
/// #388's banks held, whole run then loop basis.
const M_ROM_BANKED: [[[(f64, f64); 4]; 3]; 6] = [
    [
        [
            (0.13390268588830714, 0.14892493007233867),
            (0.10828833073393423, 0.12043695744574821),
            (0.01839219621291346, 0.019325421194522498),
            (0.014873937839370138, 0.01562864544502597),
        ],
        [
            (0.2964128603447775, 0.35551598483510505),
            (0.23971179996778272, 0.2875090390579388),
            (0.031325972355448935, 0.03294906633316096),
            (0.02533360128278918, 0.026646212275651168),
        ],
        [
            (0.44916265696958846, 0.562926019903101),
            (0.3632419620904914, 0.45524343755771773),
            (0.03264669161662593, 0.03427458181551115),
            (0.02640167906787789, 0.027718168808811505),
        ],
    ],
    [
        [
            (0.2738654623807401, 0.31959166302203745),
            (0.22147751234523302, 0.25845671037552015),
            (0.040905648317948004, 0.04279149154703301),
            (0.033080773134265884, 0.03460587185763167),
        ],
        [
            (0.5506589230263848, 0.7288387958026626),
            (0.44532292375384147, 0.589418621799976),
            (0.06964549584496574, 0.07293711284884719),
            (0.05632295153869702, 0.058984912412753554),
        ],
        [
            (0.7721892191368022, 1.1093526129194753),
            (0.6244765069224527, 0.8971436371977094),
            (0.07260768677596145, 0.07588531323674502),
            (0.058718502524883295, 0.061369149118363),
        ],
    ],
    [
        [
            (0.34883442491397565, 0.41810817656810184),
            (0.2821056002414733, 0.3381279188420108),
            (0.05466325517070899, 0.05702952713190662),
            (0.04420667603229964, 0.04612030187961344),
        ],
        [
            (0.6685661683395009, 0.9295296287263048),
            (0.5406755949246351, 0.7517191398719728),
            (0.09304793912269667, 0.09718881799469582),
            (0.07524872215210306, 0.0785974888915114),
        ],
        [
            (0.9061847253739816, 1.3859650361625764),
            (0.7328399023242154, 1.1208426419977289),
            (0.09702663778540296, 0.10112861412497513),
            (0.07846633226813303, 0.08178363817260818),
        ],
    ],
    [
        [
            (0.21919750657607387, 0.24904195673755086),
            (0.17726703486712037, 0.2014025155575839),
            (0.03157713064760937, 0.032915330280128344),
            (0.025536715298222195, 0.026618929620010476),
        ],
        [
            (0.45693526612187285, 0.5759231962337006),
            (0.36952774243137465, 0.4657543733149678),
            (0.053762554986454526, 0.056084698519716154),
            (0.043478271528703503, 0.045356210311434525),
        ],
        [
            (0.6590914062535914, 0.894674893118136),
            (0.5330132678878189, 0.7235317953676994),
            (0.056037846549471734, 0.05837402699025993),
            (0.045318320693196426, 0.04720761125184318),
        ],
    ],
    [
        [
            (0.3022380862340116, 0.35238233831573396),
            (0.2444227135951571, 0.2849748303642016),
            (0.04577567836967915, 0.047468905775228866),
            (0.0370192111232242, 0.03838853966270453),
        ],
        [
            (0.5964704685944181, 0.7918597606934836),
            (0.48237114100948275, 0.6403842543710909),
            (0.0779146023392892, 0.08085385477521867),
            (0.06301025383581707, 0.06538725425056564),
        ],
        [
            (0.825508356734569, 1.204273168485293),
            (0.6675961827402425, 0.9739067614500037),
            (0.08122504795228372, 0.08417799189237589),
            (0.06568744157882976, 0.06807551443862435),
        ],
    ],
    [
        [
            (0.3546991241159576, 0.420504830885194),
            (0.28684843629906365, 0.3400661151793171),
            (0.05552247974012743, 0.0573726218898792),
            (0.044901538825608496, 0.046397765758533716),
        ],
        [
            (0.6772075192117697, 0.9276497112971294),
            (0.5476639346658169, 0.7501988333973674),
            (0.09448620250596593, 0.09769919601159134),
            (0.07641185894728192, 0.07901023627687014),
        ],
        [
            (0.9157831629753548, 1.3923842521622076),
            (0.7406022468852014, 1.1260339208776795),
            (0.09851157450357727, 0.10173542348731886),
            (0.07966721421751194, 0.08227437047185972),
        ],
    ],
];

/// By pick and η as [`APART`], in `CONFIGS`' order, pJ per ROM word read,
/// low and high: the break-even on the whole run, on the loop basis, and
/// the read energy at which the table form costs what the step form does.
const BREAK_EVEN: [[(f64, f64); 9]; 6] = [
    [
        (-561.476917576784, -523.5026380805346),
        (-579.5778118225071, -541.6035323262577),
        (309.87777548869445, 328.9143839875834),
        (-174.04078725853992, -154.27783442299463),
        (-192.14168150426312, -172.37872866871783),
        (122.66373342103583, 132.48307765444736),
        (-65.47678416775817, -56.21031239415124),
        (-83.57767841348134, -74.31120663987441),
        (69.89940471550113, 74.19332491410215),
    ],
    [
        (-200.323368429284, -184.19633998833487),
        (-218.42426267500713, -202.29723423405804),
        (139.777035606661, 147.86184440039617),
        (-26.646583530122975, -17.94520673495909),
        (-44.74747777584615, -36.04610098068227),
        (55.29956357839189, 59.62601265864903),
        (22.65179163428713, 26.587104056869645),
        (4.550897388563951, 8.486209811146468),
        (31.529741128755113, 33.35339593795724),
    ],
    [
        (-126.06749851110595, -114.43242823105972),
        (-144.16839275682918, -132.5333224767829),
        (104.80353426483565, 110.63681043312218),
        (3.658766769177878, 10.085800827067086),
        (-14.442127476545298, -8.015093418656091),
        (41.44890036066147, 44.64571523878718),
        (40.77168572442739, 43.61087192530396),
        (22.670791478704217, 25.509977679580786),
        (23.640704272443994, 24.95619366992495),
    ],
    [
        (-286.49530466216913, -268.071457363134),
        (-304.5961989078923, -286.1723516088571),
        (181.82637663005264, 191.06066476507547),
        (-61.89322646508927, -52.41682181945155),
        (-79.99412071081244, -70.51771606517472),
        (72.42986894174702, 77.13701815374095),
        (1.6241427790151384, 6.119924219045245),
        (-16.476751466708038, -11.980970026677932),
        (41.01459615273118, 43.09793647985238),
    ],
    [
        (-167.88799246875, -156.64474926385603),
        (-185.9888867144732, -174.7456435095792),
        (125.96575731808133, 131.60183707788784),
        (-13.448550558208986, -7.61256944466362),
        (-31.549444803932165, -25.7134636903868),
        (50.290405435167706, 53.1901089211118),
        (30.566661904157602, 33.31023458503593),
        (12.465767658434427, 15.20934033931275),
        (28.413749524774392, 29.68547010705041),
    ],
    [
        (-121.58239798227798, -113.14254130728847),
        (-139.68329222800116, -131.24343555301166),
        (104.15764279861939, 108.38773712133519),
        (5.464781816395059, 9.87950168795914),
        (-12.636112429328117, -8.221392557764036),
        (41.647158424871414, 43.84093437592055),
        (41.86613854890505, 43.92562972792273),
        (23.76524430318187, 25.82473548219956),
        (23.494785149486685, 24.44948072159064),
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
            (15.151865800722542, 15.897264547894578),
            (0.11697113952950491, 0.12388411742973754),
            (0.09459563383412527, 0.10018622249372243),
            (-714.3352305373088, -669.1936553951742),
            (-732.436124783032, -687.2945496408975),
        ],
        [
            (13.110524040664902, 13.75549861496548),
            (0.23601365201183247, 0.252356505997603),
            (0.19086640598157523, 0.20408302195762604),
            (-306.3051970178234, -280.3405655832341),
            (-324.4060912635466, -298.44145982895725),
        ],
        [
            (9.243383852335027, 9.698113773638331),
            (0.3734909218036403, 0.39474122789851246),
            (0.3020455355177184, 0.3192308530438981),
            (-158.7278781450498, -145.08900328198803),
            (-176.82877239077297, -163.18989752771122),
        ],
    ],
    [
        [
            (6.844051524092328, 7.147987175614505),
            (0.26018823266300506, 0.27457020478199384),
            (0.21041661117381436, 0.2220474439916591),
            (-269.0540143486542, -250.00452771999187),
            (-287.1549085943774, -268.10542196571504),
        ],
        [
            (5.921983683216286, 6.18497147089235),
            (0.5235349701396373, 0.5582188896192878),
            (0.42338753417202396, 0.4514367381058004),
            (-86.11746305793402, -74.8873575351157),
            (-104.2183573036572, -92.98825178083888),
        ],
        [
            (4.175208266385729, 4.3606239723046025),
            (0.8307559412115222, 0.8746661884253774),
            (0.6718399524572185, 0.7073505722880189),
            (-19.2772850224879, -13.559129273762354),
            (-37.37817926821108, -31.660023519485534),
        ],
    ],
    [
        [
            (5.135902794317881, 5.3490703327157885),
            (0.3477251207691948, 0.3661375714801543),
            (0.281208495800904, 0.296098813638694),
            (-177.5008670949116, -163.8161089456547),
            (-195.6017613406348, -181.9170031913779),
        ],
        [
            (4.44396603962871, 4.628414487998801),
            (0.6984930039486541, 0.7435001671714296),
            (0.5648777014825819, 0.6012754073548109),
            (-40.84521869234905, -32.64464186167051),
            (-58.94611293807223, -50.74553610739369),
        ],
        [
            (3.1331534730129684, 3.2631961626845776),
            (1.1102285280873263, 1.1661855544032942),
            (0.8978519978311192, 0.9431049584598957),
            (9.394799544767992, 13.484396223256194),
            (-8.706094700955184, -4.616498022466983),
        ],
    ],
    [
        [
            (8.896828655461007, 9.26305197727024),
            (0.2012492395227677, 0.21110206720211644),
            (0.16275210661250264, 0.17072017876376447),
            (-375.5631121359214, -353.6178867425668),
            (-393.6640063816446, -371.71878098828995),
        ],
        [
            (7.698199515965598, 8.01508324025275),
            (0.4050964718657223, 0.42804545495368423),
            (0.3276052338571937, 0.3461642870543014),
            (-138.96133454444268, -126.43797101142846),
            (-157.06222879016582, -144.53886525715163),
        ],
        [
            (5.427503345954809, 5.6509175962974005),
            (0.6422368770246085, 0.6725655411207457),
            (0.5193828554475839, 0.5439099243900276),
            (-52.711603339229086, -46.06760795359715),
            (-70.81249758495225, -64.16850219932033),
        ],
    ],
    [
        [
            (6.169938080392966, 6.391260033681473),
            (0.292081843311387, 0.30465613386418866),
            (0.23620926675259912, 0.24637821090105458),
            (-229.34241586953337, -215.97107695994222),
            (-247.44331011525654, -234.07197120566542),
        ],
        [
            (5.338690468638418, 5.5301947247794345),
            (0.5868271648844177, 0.6161639820425547),
            (0.4745725128147701, 0.4982974660375248),
            (-66.62349983493432, -58.94613164310994),
            (-84.72439408065752, -77.04702588883313),
        ],
        [
            (3.763965888576686, 3.8989831726590647),
            (0.9318201966838625, 0.970445684455136),
            (0.7535715431969028, 0.7848083295749155),
            (-6.923560909871867, -2.881745112816814),
            (-25.024455155595042, -20.982639358539988),
        ],
    ],
    [
        [
            (5.105330116154069, 5.27008098721188),
            (0.35455843643368873, 0.3683952800249592),
            (0.2867346608794994, 0.29792464325502144),
            (-172.25625362854603, -162.23225396261608),
            (-190.3571478742692, -180.33314820833925),
        ],
        [
            (4.417512278928489, 4.560067016683685),
            (0.7114286339641324, 0.7437810593863466),
            (0.5753388641700604, 0.6015025674664078),
            (-38.38201642094806, -32.59657791712249),
            (-56.48291066667124, -50.69747216284566),
        ],
        [
            (3.1145026346687863, 3.2150087743893008),
            (1.1308985003188012, 1.173330362818534),
            (0.9145679940369776, 0.9488830305841955),
            (10.952592641315613, 13.97848900995364),
            (-7.148301604407562, -4.122405235769538),
        ],
    ],
];
