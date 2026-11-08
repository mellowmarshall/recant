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
use support::{table_loop, timing};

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
    for (x, t) in (0u32..).zip(TABLE) {
        m[T2 + x as usize] = t ^ (x << 24);
        let top = INV + (t >> 24) as usize;
        // the top byte is a permutation of the index: each slot once
        assert_eq!(m[top], 0, "TABLE's top byte repeats at {x}");
        m[top] = x;
    }
    assert!(m[INV..].iter().filter(|&&x| x == 0).count() == 1);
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

/// The emulator's run of `m`: its retired instructions by class and the
/// end machine.
fn tally(m: Machine) -> ([u64; 6], Res) {
    let mut by = [0u64; 6];
    let end = run_seen(LIMIT, Res::Run(m), |m| {
        by[Class::of(decode(m.prog[m.pc as usize])).index()] += 1;
    });
    (by, end)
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

/// PISA-T instructions per byte by class (`Class::ALL`: Add, Logic,
/// Shift, Mul, Move, Control): one turn of the loop, as compiled.
const PER_BYTE: [u64; 6] = [10, 7, 5, 0, 3, 15];

/// Of [`PER_BYTE`], the three accesses' bounds guards: each guarded
/// access runs 9 instructions, the `MXOR` and 8 of the guard.
const GUARD_PER_BYTE: u64 = 24;

#[test]
fn the_loop_runs_its_pinned_instructions_per_byte() {
    let m = module();
    let c = wf::check(&m).expect("checked");
    let p = compiled(&c);
    let all: Vec<u8> = (0..=255u8).collect();
    let (empty, _) = tally(p.load(&store(&m, &[], 0), EmuDir::Forward));
    let (full, _) = tally(p.load(&store(&m, &all, 0), EmuDir::Forward));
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
    assert!(GUARD_PER_BYTE < PER_BYTE.iter().sum());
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
#[ignore = "tier2"]
fn tier2_crc32_table_certificates_prove() {
    let _budget = recant_meter::budget!();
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

/// `b` with its energy scaled by `k`.
fn scaled(b: &Baseline, k: f64) -> Baseline {
    Baseline {
        energy: b.energy * k,
        ..*b
    }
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
    // the loop alone on both sides, each at its run's mean energy per
    // instruction: RV32's 10 per byte (#341), Recant's PER_BYTE
    let per_byte: u64 = PER_BYTE.iter().sum();
    let recant_loop = (per_byte * bytes) as f64 / ev.retired as f64;
    let rv_loop = table_loop(&tb, bytes as f64);
    let lb = scaled(&rv_loop, 1.0 / recant_loop);
    println!(
        "crc32 by table in Recant: {} PISA-T per run ({per_run:?} by input), {per_byte} per byte ({:?} by \
         class, {GUARD_PER_BYTE} of them the bounds guards); against Baseline A's table-driven crc32: {} RV32 \
         per run ({:.2}×), byte loop {} against {} ({:.2}×)\n\n\
         | pick | η | core nJ per run, clocked | M whole run: as run, clocked | idle stopped | full barrel | \
         M loop only: as run, clocked | idle stopped | full barrel |\n|---|---|---|---|---|---|---|---|---|",
        ev.retired,
        PER_BYTE,
        tb.retired,
        ev.retired as f64 / tb.retired,
        per_byte * bytes,
        rv_loop.retired,
        (per_byte * bytes) as f64 / rv_loop.retired,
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
    // apart, at the top η of the first pick: the MEM accesses at the [I]
    // memory class, and the data banks' words if held every cycle
    let pr = &prices[0];
    let top = pr.etas().iter().copied().fold(0.0, f64::max);
    let l = Ledger::of(&ev, &bits, pr, top, Gating::Clocked, Hold::All);
    println!(
        "\napart ({} η {top}, nJ per run): core {:.2}–{:.2}; MEM accesses ({} at the [I] memory class) \
         {:.2}–{:.2}; data banks held ({} bits) {:.2}–{:.2}; Baseline A's table run {:.3} (no memory)",
        pr.name,
        l.core().0 * 1e9,
        l.core().1 * 1e9,
        ev.mem_accesses,
        l.memory.0 * 1e9,
        l.memory.1 * 1e9,
        bits.mem,
        l.hold_mem.0 * 1e9,
        l.hold_mem.1 * 1e9,
        tb.energy * 1e9,
    );
    println!("pinned: {got:?}");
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

/// PISA-T instructions retired per run (both inputs), and by input.
const RETIRED: u64 = 2_132;
const PER_INPUT: [u64; 2] = [386, 1_746];

/// crc32 by table in Recant against Baseline A's table-driven crc32
/// (#341), by pick (stage2-10MHz, then stage2-1MHz) and η in the sets'
/// order, low and high: core nJ per run (clocked, every context held);
/// then on the whole run, and then on the byte loop alone, M as run
/// (clocked), M as run with the idle contexts stopped, and M with a full
/// barrel.
const AGAINST_TABLE: [[(f64, f64); 7]; 6] = [
    // stage2-10MHz, η 0.9457
    [
        (63.7796, 67.7777),
        (0.145195, 0.154297),
        (0.35457, 0.383176),
        (0.595014, 0.632314),
        (0.120356, 0.127901),
        (0.293912, 0.317625),
        (0.493224, 0.524142),
    ],
    // stage2-10MHz, η 0.9779
    [
        (28.7468, 30.4411),
        (0.323281, 0.342333),
        (0.786216, 0.847878),
        (1.32481, 1.40289),
        (0.267976, 0.283769),
        (0.651716, 0.702829),
        (1.09817, 1.16289),
    ],
    // stage2-10MHz, η 0.9858
    [
        (20.1519, 21.2808),
        (0.462435, 0.488342),
        (1.12104, 1.20701),
        (1.89507, 2.00124),
        (0.383325, 0.4048),
        (0.929262, 1.00053),
        (1.57088, 1.65888),
    ],
    // stage2-1MHz, η 0.9631
    [
        (37.4184, 39.3549),
        (0.250058, 0.262999),
        (0.608864, 0.648677),
        (1.02474, 1.07778),
        (0.20728, 0.218007),
        (0.504704, 0.537705),
        (0.849438, 0.8934),
    ],
    // stage2-1MHz, η 0.9777
    [
        (25.9495, 27.1312),
        (0.362719, 0.379237),
        (0.88101, 0.931974),
        (1.48643, 1.55412),
        (0.300668, 0.314359),
        (0.730293, 0.772539),
        (1.23215, 1.28825),
    ],
    // stage2-1MHz, η 0.9847
    [
        (20.4507, 21.2705),
        (0.46266, 0.481205),
        (1.12131, 1.17881),
        (1.896, 1.97199),
        (0.383511, 0.398884),
        (0.929482, 0.977145),
        (1.57164, 1.63464),
    ],
];
