//! The PISA-T worst case counts the word a run stops on (#940; the module
//! doc of `recant_backend::worst`, The stop). Each cost fixture
//! (crates/recant-cli/tests/cost) is compiled and run on the emulator
//! forward from each of its run lines, backward from where a halted one
//! ends, and backward from seeded stores. Each run's retired instructions
//! and the operand reads of every word it decodes (the stop word too)
//! are at most `main`'s worst case in the run's own direction.

use recant_backend::exec::Outcome;
use recant_backend::worst;
use recant_backend::{Compiled, Target, compile_mem};
use recant_emu::isa::Instr;
use recant_emu::machine::{Dir as EmuDir, Machine};
use recant_emu::trace::step_pc;
use recant_mir::cost::Unbounded;
use recant_mir::interp::Site;
use recant_mir::ir::{Dir, Module};
use recant_mir::{lower::lower, wf};
use std::path::Path;

/// The step limit of each run.
const LIMIT: u64 = 60_000;

/// A retired instruction: one retirement, and the registers ID reads.
fn weigh(i: Instr) -> [u64; 2] {
    [1, i.operands().len() as u64]
}

/// The word a run stops on: decoded, so ID reads its registers, and not
/// retired.
fn stopped(i: Instr) -> [u64; 2] {
    [0, i.operands().len() as u64]
}

/// The cost fixtures' directory.
fn fixtures() -> &'static Path {
    Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../recant-cli/tests/cost"
    ))
}

/// The fixture `name`'s source and module.
fn fixture(name: &str) -> (String, Module) {
    let src = std::fs::read_to_string(fixtures().join(name)).expect("the fixture");
    let p = recant_syntax::parse(&src).unwrap_or_else(|d| panic!("{name}: {d:?}"));
    let m = lower(&p).unwrap_or_else(|d| panic!("{name}: {d:?}"));
    (src, m)
}

/// Run `m` on the emulator: its retired instructions and the operand reads
/// of every word it decodes, with how it ended.
fn counts(p: &Compiled, m: Machine) -> ([u64; 2], Outcome) {
    let mut seen: Vec<Option<Instr>> = Vec::new();
    let out = p.run_seen(m, LIMIT, |mm| {
        let word = mm.prog.get(step_pc(mm) as usize);
        seen.push(word.map(|w| recant_emu::encoding::decode(*w)));
    });
    // every step but a stopped run's last retires; that last decodes its
    // word, if there is one (a backward run's end at index 0 has none)
    let stop = match out {
        Outcome::Limit => None,
        _ => seen.pop().flatten(),
    };
    let mut n = seen.iter().flatten().fold([0; 2], |a, i| {
        let w = weigh(*i);
        [a[0] + w[0], a[1] + w[1]]
    });
    n[1] += stop.map_or(0, |i| stopped(i)[1]);
    (n, out)
}

/// Deterministic stores of `n` words: all 0, all 1 bits, all 1, then five
/// xorshift ones.
fn seeds(n: usize) -> Vec<Vec<u32>> {
    let mut x = 0x9e37_79b9u32;
    let mut word = || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x
    };
    let mut out = vec![vec![0; n], vec![u32::MAX; n], vec![1; n]];
    out.extend((0..5).map(|_| (0..n).map(|_| word()).collect()));
    out
}

/// `step_even.rc` backward from the store the tier-2 core test met: two
/// passes of its loop (the entry guard's bound: `k` steps by 2^31 from
/// 1), and the third pass's landing `BNZ` is decoded and stops the run.
/// Its operand read is the 40th, one past the passes' 39; the worst case
/// counts it. Forward, the loop has no bound (the fixture's doc).
#[test]
fn a_run_s_stop_word_is_in_the_worst_case() {
    let (_, m) = fixture("step_even.rc");
    let c = wf::check(&m).expect("well formed");
    let p = compile_mem(&c, 0).expect("compiles");
    let forward = worst::main_in(&p, &m, &weigh, &stopped, Dir::Forward);
    assert_eq!(
        forward,
        Err(Unbounded::Loop {
            site: Site::Tail(2)
        })
    );
    let back = worst::main_in(&p, &m, &weigh, &stopped, Dir::Backward);
    assert_eq!(back, Ok([35, 40]));
    let start = p.load(&[1, 1_359_758_873, 3_761_132_862], EmuDir::Backward);
    let (n, out) = counts(&p, start);
    assert!(matches!(out, Outcome::Assert(_)), "{out:?}");
    assert_eq!(n, [34, 40]);
    let all = worst::targets(&p, &m, &weigh, &stopped);
    assert_eq!(all.len(), 1);
    assert!(all[0].1.is_err(), "{all:?}");
}

/// Every cost fixture's runs, both ways, within the worst case of their
/// direction (module doc).
#[test]
fn every_cost_fixture_run_is_within_its_direction_s_worst_case() {
    let (mut programs, mut runs, mut stops) = (0, 0, 0);
    let mut names: Vec<String> = std::fs::read_dir(fixtures())
        .expect("the fixtures")
        .map(|e| {
            e.expect("an entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .filter(|f| f.ends_with(".rc"))
        .collect();
    names.sort();
    for name in &names {
        let (src, m) = fixture(name);
        let c = wf::check(&m).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let n = m.vars.len();
        for run in recant_syntax::runs::runs(&src).expect("run lines") {
            let msize = (run.start.len() - n) as u32;
            let Ok(p) = compile_mem(&c, msize) else {
                continue;
            };
            let dirs =
                [Dir::Forward, Dir::Backward].map(|d| worst::main_in(&p, &m, &weigh, &stopped, d));
            let mut check = |start: Machine, dir: Dir| {
                let (got, out) = counts(&p, start);
                runs += 1;
                stops += usize::from(!matches!(out, Outcome::Limit | Outcome::Done(_)));
                if let Ok(w) = &dirs[usize::from(dir == Dir::Backward)] {
                    assert!(
                        got[0] <= w[0] && got[1] <= w[1],
                        "{name} {dir:?}: {got:?} over {w:?}"
                    );
                }
                out
            };
            let out = check(p.load(&run.start, EmuDir::Forward), Dir::Forward);
            if let Outcome::Done(end) = out {
                check(p.load(&end, EmuDir::Backward), Dir::Backward);
            }
            for s in seeds(run.start.len()) {
                check(p.load(&s, EmuDir::Backward), Dir::Backward);
            }
        }
        programs += 1;
    }
    eprintln!("cost fixtures on the emulator: {programs} programs, {runs} runs, {stops} stopped");
    assert!(
        programs >= 33 && runs >= 300 && stops >= 30,
        "{programs} {runs} {stops}"
    );
}

/// The stop added past 2^64 − 1 is an overflow, not a saturated count
/// below the runs' (as `worst_dir` reads a sum that saturated). Each
/// operand read weighs `u64::MAX / n`, `n` the reads of the paths alone:
/// step_even backward (39) for `main_in`, `count_to.rc` (55, bounded both
/// ways) for `targets`; the paths fit, and the stop's read passes.
#[test]
fn a_stop_past_the_largest_count_is_an_overflow() {
    let overflow = Err(Unbounded::Overflow {
        site: Site::Head(0),
    });
    let scaled = |n: u64| move |i: Instr| [i.operands().len() as u64 * (u64::MAX / n)];
    let none = |_: Instr| [0];
    let (_, m) = fixture("step_even.rc");
    let p = compile_mem(&wf::check(&m).expect("well formed"), 0).expect("compiles");
    let back = |stopped: &dyn Fn(Instr) -> [u64; 1]| {
        worst::main_in(&p, &m, &scaled(39), stopped, Dir::Backward)
    };
    assert_eq!(back(&none), Ok([39 * (u64::MAX / 39)]));
    assert_eq!(back(&scaled(39)), overflow);
    let (_, m) = fixture("count_to.rc");
    let p = compile_mem(&wf::check(&m).expect("well formed"), 0).expect("compiles");
    let main = |stopped: &dyn Fn(Instr) -> [u64; 1]| {
        let all = worst::targets(&p, &m, &scaled(55), stopped);
        all.into_iter()
            .find(|(t, _)| *t == Target::Main)
            .expect("main")
            .1
    };
    assert_eq!(main(&none), Ok([55 * (u64::MAX / 55)]));
    assert_eq!(main(&scaled(55)), overflow);
}
