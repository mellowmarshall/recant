//! Recant's crc32 by table (#388), in place and garbage-free through the
//! CRC-32 table's top-byte permutation: the program
//! `programs/crc32_table.rc`, written in Recant, with its two tables in
//! data memory built here from `recant_workloads::crc32::TABLE`. It equals
//! `crc32::checksum` forward and gives back its start backward, on R-MIR,
//! the emulator and the core; it passes the park-flag check and the
//! backend's certificates for memory programs that take a loop; and its
//! energy on the core is read against Baseline A's measured table-driven
//! crc32 (#341), on the whole run and on the byte loop alone.

use crate::support;

use recant_backend::Compiled;
#[cfg(feature = "opt-in")]
use recant_core_model::energy::{Baseline, Gating, Hold, Ledger, Prices, Tables};
#[cfg(feature = "opt-in")]
use recant_core_model::report::{Workload, assumptions, markdown};
use recant_core_model::uop::Class;
use recant_emu::encoding::decode;
use recant_emu::machine::Dir as EmuDir;
use recant_mir::interp;
use recant_mir::ir::Dir;
use recant_mir::wf::{self, Checked};
use recant_smt::cert::Certificate;
#[cfg(feature = "opt-in")]
use recant_smt::cert::{self, Outcome};
use recant_smt::rmir::Target;
#[cfg(feature = "opt-in")]
use recant_smt::solver::Z3;
use recant_workloads::crc32::checksum;
#[cfg(feature = "opt-in")]
use support::crc_table::{AGAINST_TABLE, near, on_core};
use support::crc_table::{
    BUDGET, FUEL, LIMIT, MSIZE, SRC, T2, baseline_inputs, by_pc, compiled, module, store,
};
#[cfg(feature = "opt-in")]
use support::restated;
#[cfg(feature = "opt-in")]
use support::restated_pins_crc32 as pins;
#[cfg(feature = "opt-in")]
use support::{TABLE_LOOP_PER_BYTE, table_loop};

/// Baseline A's inputs, the standard vectors, and every byte value once.
fn inputs() -> Vec<Vec<u8>> {
    let mut out: Vec<Vec<u8>> = baseline_inputs().iter().map(|i| i.to_vec()).collect();
    out.push(b"123456789".to_vec());
    out.push(Vec::new());
    out.push(b"The quick brown fox jumps over the lazy dog".to_vec());
    out.push((0..=255u8).collect());
    out
}

#[test]
fn forward_equals_checksum_and_backward_gives_the_start() {
    let m = module();
    let c = wf::check(&m).expect("checked");
    recant_mir::park::check(&c).expect("no SParked possible");
    let p = compiled(&c);
    for input in inputs() {
        let what = format!("{} bytes", input.len());
        let start = store(&m, &input, 0);
        let end = store(&m, &input, checksum(&input));
        let fwd = interp::run(&c, Dir::Forward, FUEL, BUDGET, &start);
        assert_eq!(fwd.as_ref(), Ok(&end), "R-MIR forward, {what}");
        let back = interp::run(&c, Dir::Backward, FUEL, BUDGET, &end);
        assert_eq!(back.as_ref(), Ok(&start), "R-MIR backward, {what}");
        let emu = |s: &[u32], d| match p.run(p.load(s, d), LIMIT) {
            recant_backend::exec::Outcome::Done(w) => w,
            o => panic!("{what}: {o:?}"),
        };
        assert_eq!(
            emu(&start, EmuDir::Forward),
            end,
            "emulator forward, {what}"
        );
        assert_eq!(
            emu(&end, EmuDir::Backward),
            start,
            "emulator backward, {what}"
        );
    }
}

/// Every input length the program takes, 0 to 256, on R-MIR: forward
/// equal to the checksum, backward back to the start.
#[test]
fn every_length_runs_there_and_back_on_rmir() {
    let m = module();
    let c = wf::check(&m).expect("checked");
    let bytes: Vec<u8> = (0..T2).map(|k| (k * 167 + 13) as u8).collect();
    for n in 0..=T2 {
        let input = &bytes[..n];
        let (start, end) = (store(&m, input, 0), store(&m, input, checksum(input)));
        let fwd = interp::run(&c, Dir::Forward, FUEL, BUDGET, &start);
        assert_eq!(fwd.as_ref(), Ok(&end), "forward, {n} bytes");
        let back = interp::run(&c, Dir::Backward, FUEL, BUDGET, &end);
        assert_eq!(back.as_ref(), Ok(&start), "backward, {n} bytes");
    }
}

/// PISA-T instructions per byte by class (`Class::ALL`: Add, Logic,
/// Shift, Mul, Move, Control): one turn of the loop, as compiled (10 Add
/// before #784 branches directly on its resident loop variable).
const PER_BYTE: [u64; 6] = [8, 7, 5, 0, 3, 15];

/// Of [`PER_BYTE`], the three accesses' bounds guards by class: each
/// guarded access runs 9 instructions, the `MXOR` and 8 of the guard
/// (`XORI`, `SLTUX`, `BNZ`, `CBNZ` before it, `BNZ`, `CBNZ`, `SLTUX`,
/// `XORI` after).
const GUARD_BY_CLASS: [u64; 6] = [6, 6, 0, 0, 0, 12];

/// [`GUARD_BY_CLASS`] in all.
const GUARD_PER_BYTE: u64 = 24;

#[test]
fn the_loop_runs_its_pinned_instructions_per_byte() {
    let m = module();
    let c = wf::check(&m).expect("checked");
    let p = compiled(&c);
    let all: Vec<u8> = (0..=255u8).collect();
    let (empty, at0, _) = by_pc(p.load(&store(&m, &[], 0), EmuDir::Forward));
    let (full, at, _) = by_pc(p.load(&store(&m, &all, 0), EmuDir::Forward));
    let per: Vec<u64> = (0..6)
        .map(|k| {
            assert_eq!((full[k] - empty[k]) % 256, 0, "{full:?} {empty:?}");
            (full[k] - empty[k]) / 256
        })
        .collect();
    assert_eq!(per, PER_BYTE);
    // the guarded accesses: three per byte, all in the loop
    let guarded = p
        .steps
        .iter()
        .flat_map(|s| &s.insts)
        .filter(|i| i.rule == "mxor-guarded")
        .count();
    assert_eq!(guarded, 3);
    assert_eq!(per[Class::Move.index()], 3, "one MXOR per access");
    // the guards: what each guarded access's code runs per byte, from its
    // step's label to the next label, but its MXOR
    let labels = &p.program.labels;
    let mut guard = [0u64; 6];
    for st in p
        .steps
        .iter()
        .filter(|s| s.insts.iter().any(|i| i.rule == "mxor-guarded"))
    {
        assert_eq!(st.insts.len(), 1, "the access is the statement's only code");
        let from = labels[&st.target.step(st.block, st.at)] as usize;
        let to = labels
            .values()
            .map(|&v| v as usize)
            .filter(|&v| v > from)
            .min()
            .expect("a next label");
        for k in from..to {
            let i = decode(p.program.machine.prog[k]);
            if !matches!(i, recant_emu::isa::Instr::Mxor { .. }) {
                guard[Class::of(i).index()] += (at[k] - at0[k]) / 256;
            }
        }
    }
    println!("per byte {per:?}, of them the bounds guards {guard:?}");
    assert_eq!(guard, GUARD_BY_CLASS);
    assert_eq!(guard.iter().sum::<u64>(), GUARD_PER_BYTE);
}

/// The certificates the backend's memory programs get (#332, #334) that
/// take a program with a loop: `lower-sim`, `invert-sim`, `backend-sim`,
/// `backend-back-sim`, and the structural check with every lemma it
/// relies on (the rules', the placed flows' and the memory rules' at
/// `MSIZE`). The whole-run forms are refused: `lower` and `backend`
/// because the R-MIR encoder takes no loop, and `backend-back` because
/// its paths through the loop pass the PISA-T encoder's size limit.
fn certificates(c: &Checked, p: &Compiled) -> Vec<Certificate> {
    use recant_smt::backend_cert::{self, BackendError};
    use recant_smt::pisa::PisaError;
    use recant_smt::rmir::EncodeError;
    use recant_smt::sim_lower::LowerError;
    use recant_smt::{backend_rules, backend_rules_mem, backend_struct, sim_backend};
    let name = "crc32_table.rc";
    let terms = recant_ast::lower::lower(&recant_syntax::parse(SRC).expect("parsed"))
        .unwrap_or_else(|d| panic!("{d:?}"));
    let refused = recant_smt::lower_cert::lower(&terms, c, Target::Main, name);
    assert!(
        matches!(refused, Err(LowerError::Rmir(EncodeError::Loop { .. }))),
        "{refused:?}"
    );
    let refused = backend_cert::backend(c, p, name);
    assert!(
        matches!(refused, Err(BackendError::Rmir(EncodeError::Loop { .. }))),
        "{refused:?}"
    );
    let refused = backend_cert::backend_back(p, name);
    assert!(
        matches!(refused, Err(BackendError::Pisa(PisaError::TooLong { .. }))),
        "{refused:?}"
    );
    let r = backend_struct::check(c, p).unwrap_or_else(|e| panic!("{e}"));
    let mut out = vec![
        recant_smt::sim_lower::lower_sim(&terms, c, Target::Main, name).expect("lower-sim"),
        recant_smt::sim_invert::invert(c, Target::Main, name).expect("invert-sim"),
        sim_backend::backend(c, p, name).expect("backend-sim"),
        sim_backend::backend_back(c, p, &format!("{name} back")).expect("backend-back-sim"),
    ];
    for i in &r.lemmas {
        out.push(backend_rules::lemma(i).unwrap_or_else(|e| panic!("{i:?}: {e}")));
    }
    for pl in &r.flow_lemmas {
        out.push(backend_rules::flow_lemma(pl).unwrap_or_else(|e| panic!("{pl:?}: {e}")));
    }
    for i in &r.memory {
        assert_eq!(i.k, MSIZE, "{i:?}");
        out.push(backend_rules_mem::lemma(i).unwrap_or_else(|e| panic!("{i:?}: {e}")));
    }
    out
}

#[test]
fn its_certificates_build() {
    let _budget = recant_meter_budgets::budget!();
    let m = module();
    let c = wf::check(&m).expect("checked");
    let p = compiled(&c);
    assert!(p.uses_memory());
    let a = certificates(&c, &p);
    assert_eq!(a.len(), CERTIFICATES);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic table_crc32 certificate determinism check"]
fn its_certificates_build_deterministically() {
    let m = module();
    let c = wf::check(&m).expect("checked");
    let p = compiled(&c);
    let (a, b) = (certificates(&c, &p), certificates(&c, &p));
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(x.query, y.query, "{}", x.name);
    }
    assert_eq!(a.len(), CERTIFICATES);
}

/// The certificates [`certificates`] builds (since #689 leaf `main` omits
/// `main-start` and `main-end`, leaving 16 certificates; since #784 its
/// loop branches directly on a resident variable, which leaves 15).
const CERTIFICATES: usize = 15;

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic Z3 proof of table_crc32 certificates"]
fn the_table_crc32_certificates_prove() {
    let m = module();
    let c = wf::check(&m).expect("checked");
    let p = compiled(&c);
    let z3 = Z3::from_env().unwrap_or_else(|e| panic!("{e}"));
    // one at a time: a handful of queries, no helper threads
    for cert in certificates(&c, &p) {
        let v = cert::prove(&z3, &cert).unwrap_or_else(|e| panic!("{}: {e}", cert.name));
        assert_eq!(v.outcome, Outcome::Proved, "{}", cert.name);
        println!(
            "{:<60} {:?}: proved, rlimit {}",
            cert.name, cert.claim, v.rlimit
        );
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic Baseline A energy pins"]
fn crc32_table_on_core_against_baseline_a() {
    let m = module();
    let c = wf::check(&m).expect("checked");
    let p = compiled(&c);
    let (ev, bits, per_run, _) = on_core(&p, &m, 0..0, false);
    let t = Tables::committed().expect("the committed tables");
    let prices = Prices::all(&t).expect("prices at every pick");
    let tb = Baseline::crc32_table().expect("Baseline A's crc32_table row");
    let bytes: u64 = baseline_inputs().iter().map(|i| i.len() as u64).sum();
    let w = Workload {
        name: "crc32 by table, Recant (#388)",
        how: "one run: each input a whole run in a thread of its own",
        runs: 1.0,
        units: (bytes as f64, "byte"),
        events: &ev,
        bits,
    };
    let text = markdown(&w, &tb, &prices);
    restated::check(&w, &tb, &prices, &pins::TABLE, pins::TABLE_WINS);
    println!("{text}");
    assert!(text.contains("UNCALIBRATED"));
    println!("{}", assumptions(&prices));
    // the loop basis as #341 reads it: Recant's whole run against RV32's
    // byte loop alone (10 per byte at its run's mean energy per
    // instruction), so Recant's 24 instructions of setup and teardown per
    // input stay in
    let per_byte: u64 = PER_BYTE.iter().sum();
    let lb = table_loop(&tb, bytes as f64);
    println!(
        "crc32 by table in Recant: {} PISA-T per run ({per_run:?} by input), {per_byte} per byte ({:?} by \
         class, {GUARD_PER_BYTE} of them the bounds guards); against Baseline A's table-driven crc32: {} RV32 \
         per run ({:.2}×), against its byte loop {} ({:.2}×); per byte {per_byte} against {} ({:.2}×)\n\n\
         | pick | η | core nJ per run, clocked | M whole run: as run, clocked | idle stopped | full barrel | \
         M loop only: as run, clocked | idle stopped | full barrel |\n|---|---|---|---|---|---|---|---|---|",
        ev.retired,
        PER_BYTE,
        tb.retired,
        ev.retired as f64 / tb.retired,
        lb.retired,
        ev.retired as f64 / lb.retired,
        TABLE_LOOP_PER_BYTE,
        per_byte as f64 / TABLE_LOOP_PER_BYTE,
    );
    let mut got = Vec::new();
    for pr in &prices {
        for &eta in pr.etas() {
            let m = |b: &Baseline, h: Hold| w.row(b, pr, eta, Gating::Clocked, h).m_run;
            let ms = [&tb, &lb].map(|b| {
                (
                    m(b, Hold::All),
                    m(b, Hold::Stopped),
                    w.full_barrel(b, pr, eta).m_run,
                )
            });
            let run = w.row(&tb, pr, eta, Gating::Clocked, Hold::All).run;
            let f = |x: (f64, f64)| format!("{:.3}–{:.3}", x.0, x.1);
            println!(
                "| {} | {eta} | {:.2}–{:.2} | {} | {} | {} | {} | {} | {} |",
                pr.name,
                run.0 * 1e9,
                run.1 * 1e9,
                f(ms[0].0),
                f(ms[0].1),
                f(ms[0].2),
                f(ms[1].0),
                f(ms[1].1),
                f(ms[1].2),
            );
            got.push((run, ms));
        }
    }
    let apart = apart_rows(&w, &prices);
    println!("pinned: {got:?}\napart: {apart:?}");
    assert_eq!(apart.len(), APART.len());
    for (x, want) in apart.iter().zip(APART) {
        for (a, b) in x.iter().zip(want) {
            assert!(near(*a, b), "{apart:?}");
        }
    }
    assert_eq!(ev.retired, RETIRED);
    assert_eq!(per_run, PER_INPUT);
    assert_eq!(ev.mem_accesses, 3 * bytes);
    assert_eq!(got.len(), AGAINST_TABLE.len());
    for ((run, ms), want) in got.iter().zip(AGAINST_TABLE) {
        let flat = [ms[0].0, ms[0].1, ms[0].2, ms[1].0, ms[1].1, ms[1].2];
        assert!(near((run.0 * 1e9, run.1 * 1e9), want[0]), "{got:?}");
        for (x, w) in flat.iter().zip(&want[1..]) {
            assert!(near(*x, *w), "{got:?}");
        }
    }
    // where it wins at its low end: as run, clocked, nowhere; with the
    // idle contexts stopped, only the whole run at each pick's top η
    // (stage2-1MHz's alone before #784's direct branches); with a full
    // barrel, the whole run at every η but stage2-10MHz's lowest (and
    // stage2-1MHz's before #784), the loop at every η but each pick's
    // lowest
    let wins = |i: usize| AGAINST_TABLE.map(|r| r[i].0 > 1.0);
    let top = [false, false, true, false, false, true];
    let above_lo = [false, true, true, false, true, true];
    let above_10mhz_lo = [false, true, true, true, true, true];
    assert_eq!([wins(1), wins(4)], [[false; 6]; 2]);
    assert_eq!([wins(2), wins(5)], [top, [false; 6]]);
    assert_eq!([wins(3), wins(6)], [above_10mhz_lo, above_lo]);
}

/// Apart from the core figure, at every pick and η (nJ per run, low and
/// high): the MEM accesses at the memory class ([SIM on I] at 10 MHz, #996; [I] at 1 MHz); the data banks' words
/// if held every cycle (`Ledger::hold_mem`, the same at every hold); and
/// the banks over the core in each configuration: clocked with every
/// context held, idle stopped, and a full barrel. Printed as a table.
#[cfg(feature = "opt-in")]
fn apart_rows(w: &Workload, prices: &[Prices]) -> Vec<[(f64, f64); 5]> {
    let (ev, bits) = (w.events, &w.bits);
    println!(
        "\napart from the core figure ({} MEM accesses at the memory class ([SIM on I] at 10 MHz, #996; [I] at 1 MHz); data banks of {} bits held), nJ \
         per run, and the banks over the core\n\n\
         | pick | η | MEM | data banks held | banks / core, clocked | idle stopped | full barrel |\n\
         |---|---|---|---|---|---|---|",
        ev.mem_accesses, bits.mem,
    );
    let mut out = Vec::new();
    for pr in prices {
        for &eta in pr.etas() {
            let l = Ledger::of(ev, bits, pr, eta, Gating::Clocked, Hold::All);
            let stopped = Ledger::of(ev, bits, pr, eta, Gating::Clocked, Hold::Stopped);
            let barrel = Ledger::full_barrel(bits, pr, eta);
            let n = ev.retired as f64;
            let nj = |x: (f64, f64)| (x.0 * 1e9, x.1 * 1e9);
            let over = |c: (f64, f64)| (l.hold_mem.0 / c.0, l.hold_mem.1 / c.1);
            let row = [
                nj(l.memory),
                nj(l.hold_mem),
                over(l.core()),
                over(stopped.core()),
                over((barrel.0 * n, barrel.1 * n)),
            ];
            let f = |x: (f64, f64), p: usize| format!("{:.p$}–{:.p$}", x.0.min(x.1), x.0.max(x.1));
            println!(
                "| {} | {eta} | {} | {} | {}× | {}× | {}× |",
                pr.name,
                f(row[0], 2),
                f(row[1], 1),
                f(row[2], 1),
                f(row[3], 1),
                f(row[4], 1),
            );
            out.push(row);
        }
    }
    out
}

/// PISA-T instructions retired per run (both inputs), and by input.
#[cfg(feature = "opt-in")]
const RETIRED: u64 = 2_020;
#[cfg(feature = "opt-in")]
const PER_INPUT: [u64; 2] = [364, 1_656];

/// [`apart_rows`], pinned, by pick and η as [`AGAINST_TABLE`].
#[cfg(feature = "opt-in")]
const APART: [[(f64, f64); 5]; 6] = [
    [
        (0.05036708503630496, 0.12492380631427777),
        (418.74065207658856, 450.2531474068115),
        (6.9214036080169885, 6.841514852993841),
        (17.19431356806843, 16.71418050796893),
        (28.394886980018207, 28.067145339980176),
    ],
    [
        (0.05036708503630496, 0.12492380631427777),
        (194.8164205851379, 208.11527182541553),
        (6.930524337027583, 6.842791264894215),
        (17.170835177846172, 16.65111762593933),
        (28.43230454502356, 28.072381788207107),
    ],
    [
        (0.05036708503630496, 0.12492380631427777),
        (147.8989625583574, 157.3816217035988),
        (6.935946274152182, 6.8435566086750335),
        (17.15693767963474, 16.613543652301036),
        (28.454547907870854, 28.07552159212376),
    ],
    [
        (2.6942759999999994, 7.886595599999998),
        (248.73062550634228, 264.4212777398609),
        (6.926127489533757, 6.8620555796962845),
        (17.08989392543323, 16.716436720917628),
        (28.414266587012996, 28.151413162843124),
    ],
    [
        (2.6942759999999994, 7.886595599999998),
        (174.85843062950298, 184.53989690124854),
        (6.9329451024482776, 6.8731079364489265),
        (17.04651866968203, 16.703591323285085),
        (28.442235675242017, 28.19675518284765),
    ],
    [
        (2.6942759999999994, 7.886595599999998),
        (145.10435213744248, 152.36545184125166),
        (6.937659966700252, 6.880854666912758),
        (17.016699720033458, 16.694624143299016),
        (28.461578289131186, 28.228535952824767),
    ],
];
