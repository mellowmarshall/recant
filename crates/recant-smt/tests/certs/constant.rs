//! The PISA-T encoding against recant-emu from constant machines, without
//! the solver: every example procedure the backend compiles and every
//! lifted function (the backend spills [`SPILLED_LIFTED`] of them), loops and
//! recursion included (slice 1's R-MIR encoder refuses those, but a run
//! from a constant machine has a single path, so the PISA-T encoding runs
//! it exactly). Every word stays a constant, so the stop is compared word
//! for word: why, PC, BR, all registers, the whole data memory. Each start
//! runs as the backend loads it, and again with the stack pointer r30 two
//! words below the end of the data memory (a nested save stops with
//! `TMem`), with the link r31 set (a call jumps to a wrong place), and
//! with BR set; forward from index 0 and backward from `main_halt`.

use crate::support::{Built, SPILLED_LIFTED, compiled_examples, compiled_lifted};
use recant_emu::machine::{Dir as EmuDir, Machine, Res};
use recant_emu::step::run as emu_run;
use recant_mir::ir::Dir;
use recant_smt::backend_cert::image;
use recant_smt::pisa::{self, Mach};
use recant_smt::pisa_word::{Val, Words};
use recant_smt::smtlib::Script;
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;

/// The step limit of these runs: a run the emulator does not stop within
/// it (a loop that never exits) is not compared.
const STEPS: u64 = 20_000;

/// What a comparison saw.
#[derive(Default)]
struct Seen {
    stops: BTreeMap<String, usize>,
    /// Stops with a data word that is not 0.
    stack: usize,
    /// Runs the emulator does not stop within [`STEPS`].
    endless: usize,
}

/// Compare the encoded run from `m0` with the emulator's.
fn compare(b: &Built, dir: Dir, m0: &Machine, seen: &mut Seen) {
    let Res::Stop(trap, end) = emu_run(STEPS, Res::Run(m0.clone())) else {
        seen.endless += 1;
        return;
    };
    let what = format!(
        "{} {dir:?} from pc {} br {} regs {:x?}",
        b.name, m0.pc, m0.br, m0.regs
    );
    let mut start = Mach::new(m0.pc, m0.regs.iter().map(|r| Val::C(*r)).collect());
    start.br = m0.br;
    // the data words the start holds (a spilled layout's frame)
    for (a, w) in m0.mem.iter().enumerate().filter(|(_, w)| **w != 0) {
        start.mem.insert(a as u32, Val::C(*w));
    }
    let mut s = Script::new();
    let img = image(&b.compiled).expect("an image");
    let stops = pisa::run(
        &mut Words::new(&mut s),
        img,
        dir,
        vec![("true".to_string(), start)],
    )
    .unwrap_or_else(|e| panic!("{what}: {e}"));
    let [t] = stops.as_slice() else {
        panic!("{what}: {} stops from a constant machine", stops.len());
    };
    let word = |v: &Val| match v {
        Val::C(c) => *c,
        Val::T(t) => panic!("{what}: a term {t} from a constant machine"),
    };
    assert_eq!(t.guard, "true", "{what}");
    assert_eq!(t.why.name(), trap.to_string(), "{what}: the stop");
    assert_eq!((t.m.pc, t.m.br), (end.pc, end.br), "{what}: PC, BR");
    let regs: Vec<u32> = (0..32).map(|r| word(&t.m.reg(r))).collect();
    let mut emu_regs = end.regs.clone();
    emu_regs[0] = 0;
    assert_eq!(regs, emu_regs, "{what}: the registers");
    let mut mem = vec![0; end.mem.len()];
    for (k, v) in &t.m.mem {
        mem[*k as usize] = word(v);
    }
    assert_eq!(mem, end.mem, "{what}: the data memory");
    seen.stack += usize::from(mem.iter().any(|w| *w != 0));
    *seen.stops.entry(format!("{dir:?} {trap}")).or_default() += 1;
}

impl Seen {
    /// Count what `other` saw too.
    fn add(&mut self, other: Seen) {
        for (k, n) in other.stops {
            *self.stops.entry(k).or_default() += n;
        }
        self.stack += other.stack;
        self.endless += other.endless;
    }
}

/// Compare every run of `b` (each start, as loaded and with r30, r31 or BR
/// changed, forward and backward); gives how many.
fn runs_of(b: &Built, seen: &mut Seen) -> usize {
    let (p, mut runs) = (&b.compiled, 0);
    for st in &b.starts {
        for (dir, emu_dir) in [
            (Dir::Forward, EmuDir::Forward),
            (Dir::Backward, EmuDir::Backward),
        ] {
            let m = p.load(st, emu_dir);
            let mut below = m.clone();
            below.regs[30] = m.mem.len() as u32 - 2;
            let mut link = m.clone();
            link.regs[31] = 7;
            let mut br = m.clone();
            br.br = 3;
            for m0 in [m, below, link, br] {
                compare(b, dir, &m0, seen);
                runs += 1;
            }
        }
    }
    runs
}

fn check_constant_runs(all: &[Built], require_all_stops: bool) {
    // the programs on every core, one at a time from a shared index (the
    // runs of one program are independent of another's)
    let next = std::sync::atomic::AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let (seen, runs) = std::thread::scope(|s| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(recant_meter::carry(|| {
                    let (mut seen, mut runs) = (Seen::default(), 0);
                    while let Some(b) = all.get(next.fetch_add(1, Ordering::Relaxed)) {
                        runs += runs_of(b, &mut seen);
                    }
                    (seen, runs)
                }))
            })
            .collect();
        let mut total = (Seen::default(), 0);
        for w in workers {
            let (seen, runs) = w.join().expect("a worker");
            total.0.add(seen);
            total.1 += runs;
        }
        total
    });
    println!(
        "constant runs: {} programs, {runs} runs, {} not stopping within {STEPS} steps; {} stops with data on the stack; {:?}",
        all.len(),
        seen.endless,
        seen.stack,
        seen.stops
    );
    assert!(seen.stack > 0, "no stop with data on the stack");
    if require_all_stops {
        for k in [
            "Forward THalt",
            "Backward TPc",
            "Forward TMem",
            "Forward TCome",
            "Backward TCome",
        ] {
            assert!(
                seen.stops.contains_key(k),
                "no run ends with {k}: {:?}",
                seen.stops
            );
        }
    }
}

#[test]
#[ignore = "tier2"]
fn tier2_pisa_encoding_agrees_with_the_emulator_from_constant_machines() {
    let _budget = recant_meter_budgets::budget!();
    let lifted = compiled_lifted();
    let spilled = lifted
        .iter()
        .filter(|b| b.compiled.layout.is_spilled())
        .count();
    assert_eq!(spilled, SPILLED_LIFTED, "spilled lifted functions");
    let mut all = compiled_examples();
    all.extend(lifted);
    check_constant_runs(&all, true);
}

/// Tier 1 representative: first, last, and every 5th compiled example on constant machines.
#[test]
fn pisa_encoding_sample_agrees_with_the_emulator_from_constant_machines() {
    let exs = compiled_examples();
    let last = exs.len().saturating_sub(1);
    let sample: Vec<Built> = exs
        .into_iter()
        .enumerate()
        .filter(|(i, _)| *i == 0 || *i == last || *i % 5 == 0)
        .map(|(_, b)| b)
        .collect();
    assert!(!sample.is_empty());
    check_constant_runs(&sample, false);
}
