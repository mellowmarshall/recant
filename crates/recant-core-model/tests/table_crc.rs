//! Recant's crc32 by table (#388), in place and garbage-free through the
//! CRC-32 table's top-byte permutation: the program
//! `programs/crc32_table.rc`, written in Recant, with its two tables in
//! data memory built here from `recant_workloads::crc32::TABLE`. It equals
//! `crc32::checksum` forward and gives back its start backward, on R-MIR,
//! the emulator and the core; it passes the park-flag check and the
//! backend's certificates for memory programs that take a loop; and its
//! energy on the core is read against Baseline A's measured table-driven
//! crc32 (#341), on the whole run and on the byte loop alone.

mod support;

use recant_backend::{Compiled, compile_mem};
use recant_core_model::energy::{Baseline, Gating, Hold, Ledger, Prices, Tables};
use recant_core_model::events::{Bits, Events};
use recant_core_model::lockstep::there_and_back;
use recant_core_model::pipeline::{Core, UnFetch};
use recant_core_model::report::{Workload, assumptions, markdown};
use recant_core_model::uop::Class;
use recant_emu::encoding::decode;
use recant_emu::machine::{Dir as EmuDir, Machine, Res, Trap};
use recant_emu::step::run_seen;
use recant_mir::interp;
use recant_mir::ir::{Dir, Module};
use recant_mir::wf::{self, Checked};
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::rmir::Target;
use recant_smt::solver::Z3;
use recant_workloads::crc32::{TABLE, checksum};
use support::{TABLE_LOOP_PER_BYTE, table_loop, timing};

/// The program (its layout and contract are in its header).
const SRC: &str = include_str!("programs/crc32_table.rc");

/// The program's data memory: the input's 256 words, then T2 at 256 and
/// INV at 512 (the bases the program holds in `t` and `u`).
const MSIZE: u32 = 768;
const T2: usize = 256;
const INV: usize = 512;

/// The R-MIR runs' fuel and loop budget (one return to the loop's top per
/// byte, at most 256 bytes).
const FUEL: u32 = 4;
const BUDGET: u32 = 256;

/// The step limit of each run.
const LIMIT: u64 = 100_000;

fn module() -> Module {
    let p = recant_syntax::parse(SRC).unwrap_or_else(|d| panic!("{d:?}"));
    recant_mir::lower::lower(&p).unwrap_or_else(|d| panic!("{d:?}"))
}

fn compiled(c: &Checked) -> Compiled {
    compile_mem(c, MSIZE).unwrap_or_else(|e| panic!("{e}"))
}

/// The data memory for `input`: the bytes, T2 and INV, from `TABLE`.
fn memory(input: &[u8]) -> Vec<u32> {
    assert!(input.len() <= T2, "at most {T2} bytes");
    let mut m = vec![0u32; MSIZE as usize];
    for (w, b) in m.iter_mut().zip(input) {
        *w = u32::from(*b);
    }
    // the top byte is a permutation of the index: each slot once
    let mut seen = [false; 256];
    for (x, t) in (0u32..).zip(TABLE) {
        m[T2 + x as usize] = t ^ (x << 24);
        let top = (t >> 24) as usize;
        assert!(!seen[top], "TABLE's top byte repeats at {x}");
        seen[top] = true;
        m[INV + top] = x;
    }
    m
}

/// The store with `n` and `crc` set, every other variable 0, and the
/// memory for `input`.
fn store(m: &Module, input: &[u8], crc: u32) -> Vec<u32> {
    let mut s: Vec<u32> = m
        .vars
        .iter()
        .map(|v| match v.as_str() {
            "n" => input.len() as u32,
            "crc" => crc,
            _ => 0,
        })
        .collect();
    s.extend(memory(input));
    s
}

/// Baseline A's crc32 inputs (`recant_baseline::suite`).
fn baseline_inputs() -> Vec<&'static [u8]> {
    recant_baseline::suite::checksum::CRC32.to_vec()
}

/// Baseline A's inputs, the standard vectors, and every byte value once.
fn inputs() -> Vec<Vec<u8>> {
    let mut out: Vec<Vec<u8>> = baseline_inputs().iter().map(|i| i.to_vec()).collect();
    out.push(b"123456789".to_vec());
    out.push(Vec::new());
    out.push(b"The quick brown fox jumps over the lazy dog".to_vec());
    out.push((0..=255u8).collect());
    out
}

/// The emulator's run of `m`: its steps by class and the end machine.
fn tally(m: Machine) -> ([u64; 6], Res) {
    let (by, _, end) = by_pc(m);
    (by, end)
}

/// The emulator's run of `m`: its steps by class, by program index, and
/// the end machine.
fn by_pc(m: Machine) -> ([u64; 6], Vec<u64>, Res) {
    let mut by = [0u64; 6];
    let mut at = vec![0u64; m.prog.len()];
    let end = run_seen(LIMIT, Res::Run(m), |m| {
        by[Class::of(decode(m.prog[m.pc as usize])).index()] += 1;
        at[m.pc as usize] += 1;
    });
    (by, at, end)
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
/// Shift, Mul, Move, Control): one turn of the loop, as compiled.
const PER_BYTE: [u64; 6] = [10, 7, 5, 0, 3, 15];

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
    let terms = recant_syntax::lower::lower(&recant_syntax::parse(SRC).expect("parsed"))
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
    let _budget = recant_meter::budget!();
    let m = module();
    let c = wf::check(&m).expect("checked");
    let p = compiled(&c);
    assert!(p.uses_memory());
    let (a, b) = (certificates(&c, &p), certificates(&c, &p));
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(x.query, y.query, "{}", x.name);
    }
    assert_eq!(a.len(), CERTIFICATES);
}

/// The certificates [`certificates`] builds.
const CERTIFICATES: usize = 16;

#[test]
#[ignore = "needs Z3 (scripts/smt/setup.sh): the table crc32's 16 certificates proved"]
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

/// Baseline A's crc32 inputs through the program on a core of shape
/// `timing()`, each input a whole run in a thread of its own; the host
/// takes each result as its thread halts. Every run's stop and machine
/// equal to the emulator's, its `crc` the checksum; then the same runs
/// there and back in lockstep with the emulator. The core's events, the
/// bits it held, and the instructions retired per run.
fn on_core(p: &Compiled, m: &Module) -> (Events, Bits, Vec<u64>) {
    let t = timing();
    let chains = baseline_inputs();
    assert!(chains.len() <= t.threads);
    let starts: Vec<Machine> = chains
        .iter()
        .map(|i| p.load(&store(m, i, 0), EmuDir::Forward))
        .collect();
    let emus: Vec<(u64, Res)> = starts
        .iter()
        .map(|s| {
            // the steps but the one that halts
            let (by, end) = tally(s.clone());
            (by.iter().sum::<u64>() - 1, end)
        })
        .collect();
    let mut core = Core::new(t, UnFetch::Carried, starts.clone());
    // run to each halt in turn, so a finished run's context is released
    let mut order: Vec<usize> = (0..chains.len()).collect();
    order.sort_by_key(|&k| emus[k].0);
    let mut done = 0;
    for &k in &order {
        // the halt too
        core.run(emus[k].0 + 1 - done, |_, _| {})
            .expect("no invariant fails");
        done = emus[k].0 + 1;
        let model = core.take(k);
        assert_eq!(model.trap(), Some(Trap::THalt), "input {k}");
        assert_eq!(model, emus[k].1, "input {k}");
        let crc = p.store(model.machine())[0];
        assert_eq!(crc, checksum(chains[k]), "input {k}");
    }
    let r = there_and_back(t, UnFetch::Carried, starts.clone(), LIMIT).expect("there and back");
    assert_eq!(r.events.passes, r.emu_classes);
    for (k, leg) in r.legs.iter().enumerate() {
        assert_eq!(leg[0].retired, emus[k].0, "input {k}");
        assert_eq!(
            leg[1].retired, leg[0].retired,
            "input {k} back to its start"
        );
    }
    let touched: Vec<usize> = core.threads.iter().map(|t| t.touched).collect();
    let bits = Bits::of(&t, starts[0].regs.len(), &touched, starts[0].prog.len());
    (
        core.events.clone(),
        bits,
        emus.iter().map(|e| e.0).collect(),
    )
}

/// `x` is `want` within one part in 10^4, at both ends.
fn near(x: (f64, f64), want: (f64, f64)) -> bool {
    let close = |a: f64, b: f64| ((a - b) / b).abs() < 1e-4;
    close(x.0, want.0) && close(x.1, want.1)
}

#[test]
#[ignore = "tier2"]
fn tier2_crc32_table_on_core_against_baseline_a() {
    let _budget = recant_meter::budget!();
    let m = module();
    let c = wf::check(&m).expect("checked");
    let p = compiled(&c);
    let (ev, bits, per_run) = on_core(&p, &m);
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
    println!("{text}");
    assert!(text.contains("UNCALIBRATED"));
    println!("{}", assumptions(&prices));
    // the loop basis as #341 reads it: Recant's whole run against RV32's
    // byte loop alone (10 per byte at its run's mean energy per
    // instruction), so Recant's 26 instructions of setup and teardown per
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
    // idle contexts stopped, only the whole run at the top η of each pick;
    // with a full barrel, the whole run at every η but stage2-10MHz's
    // lowest, the loop at every η but each pick's lowest
    let wins = |i: usize| AGAINST_TABLE.map(|r| r[i].0 > 1.0);
    let top = [false, false, true, false, false, true];
    assert_eq!([wins(1), wins(4)], [[false; 6]; 2]);
    assert_eq!([wins(2), wins(5)], [top, [false; 6]]);
    assert_eq!(wins(3), [false, true, true, true, true, true]);
    assert_eq!(wins(6), [false, true, true, false, true, true]);
}

/// Apart from the core figure, at every pick and η (nJ per run, low and
/// high): the MEM accesses at the [I] memory class; the data banks' words
/// if held every cycle (`Ledger::hold_mem`, the same at every hold); and
/// the banks over the core in each configuration: clocked with every
/// context held, idle stopped, and a full barrel. Printed as a table.
fn apart_rows(w: &Workload, prices: &[Prices]) -> Vec<[(f64, f64); 5]> {
    let (ev, bits) = (w.events, &w.bits);
    println!(
        "\napart from the core figure ({} MEM accesses at the [I] memory class; data banks of {} bits held), nJ \
         per run, and the banks over the core\n\n\
         | pick | η | MEM [I] | data banks held | banks / core, clocked | idle stopped | full barrel |\n\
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
const RETIRED: u64 = 2_132;
const PER_INPUT: [u64; 2] = [386, 1_746];

/// crc32 by table in Recant against Baseline A's table-driven crc32
/// (#341), by pick (stage2-10MHz, then stage2-1MHz) and η in the sets'
/// order, low and high: core nJ per run (clocked, every context held);
/// then on the whole run, and then against RV32's byte loop alone (as
/// #341 reads it: Recant's whole run), M as run (clocked), M as run with
/// the idle contexts stopped, and M with a full barrel.
const AGAINST_TABLE: [[(f64, f64); 7]; 6] = [
    // stage2-10MHz, η 0.9457
    [
        (63.7796, 67.7777),
        (0.145195, 0.154297),
        (0.35457, 0.383176),
        (0.595014, 0.632314),
        (0.117421, 0.124781),
        (0.286744, 0.309878),
        (0.481194, 0.511358),
    ],
    // stage2-10MHz, η 0.9779
    [
        (28.7468, 30.4411),
        (0.323281, 0.342333),
        (0.786216, 0.847878),
        (1.32481, 1.40289),
        (0.26144, 0.276848),
        (0.63582, 0.685687),
        (1.07139, 1.13453),
    ],
    // stage2-10MHz, η 0.9858
    [
        (20.1519, 21.2808),
        (0.462435, 0.488342),
        (1.12104, 1.20701),
        (1.89507, 2.00124),
        (0.373976, 0.394926),
        (0.906597, 0.976124),
        (1.53256, 1.61842),
    ],
    // stage2-1MHz, η 0.9631
    [
        (37.4184, 39.3549),
        (0.250058, 0.262999),
        (0.608864, 0.648677),
        (1.02474, 1.07778),
        (0.202224, 0.21269),
        (0.492394, 0.524591),
        (0.82872, 0.87161),
    ],
    // stage2-1MHz, η 0.9777
    [
        (25.9495, 27.1312),
        (0.362719, 0.379237),
        (0.88101, 0.931974),
        (1.48643, 1.55412),
        (0.293334, 0.306692),
        (0.712481, 0.753696),
        (1.20209, 1.25683),
    ],
    // stage2-1MHz, η 0.9847
    [
        (20.4507, 21.2705),
        (0.46266, 0.481205),
        (1.12131, 1.17881),
        (1.896, 1.97199),
        (0.374158, 0.389155),
        (0.906812, 0.953312),
        (1.53331, 1.59477),
    ],
];

/// [`apart_rows`], pinned, by pick and η as [`AGAINST_TABLE`].
const APART: [[(f64, f64); 5]; 6] = [
    // stage2-10MHz, η 0.9457
    [
        (2.6925, 7.88861),
        (441.444, 463.704),
        (6.9214, 6.84154),
        (17.1884, 16.7072),
        (28.3641, 28.0368),
    ],
    // stage2-10MHz, η 0.9779
    [
        (2.6925, 7.88861),
        (199.246, 208.306),
        (6.93105, 6.84292),
        (17.1666, 16.6419),
        (28.4037, 28.0425),
    ],
    // stage2-10MHz, η 0.9858
    [
        (2.6925, 7.88861),
        (139.825, 145.646),
        (6.93854, 6.84399),
        (17.1497, 16.5913),
        (28.4344, 28.0469),
    ],
    // stage2-1MHz, η 0.9631
    [
        (2.6925, 7.88861),
        (259.171, 270.088),
        (6.92632, 6.86288),
        (17.0835, 16.7104),
        (28.3843, 28.1243),
    ],
    // stage2-1MHz, η 0.9777
    [
        (2.6925, 7.88861),
        (179.921, 186.518),
        (6.93351, 6.87469),
        (17.0391, 16.6979),
        (28.4137, 28.1727),
    ],
    // stage2-1MHz, η 0.9847
    [
        (2.6925, 7.88861),
        (141.924, 146.451),
        (6.93982, 6.88517),
        (17.0005, 16.687),
        (28.4396, 28.2156),
    ],
];
