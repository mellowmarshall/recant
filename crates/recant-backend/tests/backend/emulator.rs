//! Compiled programs on the emulator against R-MIR (crate README, Tests):
//! every run line of spec/lang/examples, and generated programs from
//! recant-mir's generator. Every emulator run has a hard step limit.

#[path = "../../../recant-mir/tests/support/mod.rs"]
mod support;

use recant_backend::exec::Outcome;
use recant_backend::{Compiled, compile};
use recant_emu::check::check;
use recant_emu::machine::{Dir as EmuDir, Trap};
use recant_mir::interp::{Stop, run};
use recant_mir::ir::{Dir, Module, Proc};
use recant_mir::{lower::lower, wf};
use recant_syntax::runs::Outcome as Want;
use support::{examples, outcome, programs};

/// The hard step limit of every emulator run.
const LIMIT: u64 = 2_000_000;
/// Fuel and budget for running again a run that stops with `SFuel`.
const GENEROUS: u32 = 64;

fn module(name: &str, src: &str) -> Module {
    let p = recant_syntax::parse(src).unwrap_or_else(|d| panic!("{name}: {d:?}"));
    lower(&p).unwrap_or_else(|ds| panic!("{name}: {ds:?}"))
}

fn module_file(name: &str, path: &std::path::Path, src: &str) -> Module {
    let p = recant_syntax::parse_file(path, src).unwrap_or_else(|d| panic!("{name}: {d:?}"));
    lower(&p).unwrap_or_else(|ds| panic!("{name}: {ds:?}"))
}

fn build(name: &str, m: &Module) -> Compiled {
    let checked = wf::check(m).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    compile(&checked).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// The emulator's direction for an R-MIR direction.
fn emu(dir: Dir) -> EmuDir {
    match dir {
        Dir::Forward => EmuDir::Forward,
        Dir::Backward => EmuDir::Backward,
    }
}

/// Running compiled programs in the tests.
trait Runs {
    fn go(&self, store: &[u32], dir: EmuDir) -> Outcome;
    fn there_and_back(&self, name: &str, from: &[u32], to: &[u32], dir: EmuDir);
    fn retraces(&self, name: &str, store: &[u32], dir: EmuDir, trap: Trap);
    fn agrees(&self, name: &str, store: &[u32], dir: Dir, mir: &Result<Vec<u32>, Stop>);
}

impl Runs for Compiled {
    /// Run `main` on `store` in direction `dir` (forward from index 0,
    /// backward from `main_halt`).
    fn go(&self, store: &[u32], dir: EmuDir) -> Outcome {
        self.run(self.load(store, dir), LIMIT)
    }

    /// A finished run in direction `dir` from `from` to `to`, then the run
    /// in the other direction from `to` back to `from`.
    fn there_and_back(&self, name: &str, from: &[u32], to: &[u32], dir: EmuDir) {
        assert_eq!(
            self.go(from, dir),
            Outcome::Done(to.to_vec()),
            "{name}: {dir:?} from {from:?}\n{}",
            self.asm
        );
        assert_eq!(
            self.go(to, dir.flip()),
            Outcome::Done(from.to_vec()),
            "{name}: back from {to:?}\n{}",
            self.asm
        );
    }

    /// recant_emu's check: the run from `store` in direction `dir` stops
    /// with `trap`, and its back run retraces it step for step to the
    /// exact start machine (then stops at the start: `TPc` before index 0,
    /// or `THalt` on `main_halt`).
    fn retraces(&self, name: &str, store: &[u32], dir: EmuDir, trap: Trap) {
        let mut p = self.program.clone();
        p.machine = self.load(store, dir);
        let r = check(&p, LIMIT).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(r.run.0, trap, "{name}: the run's stop");
        let at_start = match dir {
            EmuDir::Forward => Trap::TPc,
            EmuDir::Backward => Trap::THalt,
        };
        assert_eq!(r.back, (at_start, r.run.1), "{name}: back to the start");
        assert_eq!(r.end, p.machine.with_dir(dir.flip()), "{name}: start");
    }

    /// The emulator agrees with the R-MIR run `mir` from `store` in
    /// direction `dir`: the same store, then back to the start; or an
    /// assertion stop, from which the run retraces to the start.
    fn agrees(&self, name: &str, store: &[u32], dir: Dir, mir: &Result<Vec<u32>, Stop>) {
        let d = emu(dir);
        match mir {
            Ok(end) => {
                self.there_and_back(name, store, end, d);
                self.retraces(name, store, d, [Trap::THalt, Trap::TPc][dir as usize]);
            }
            Err(Stop::Assert) => {
                let got = self.go(store, d);
                assert!(matches!(got, Outcome::Assert(_)), "{name}: {got:?}");
                self.retraces(name, store, d, Trap::TCome);
            }
            Err(why) => panic!("{name}: R-MIR stops with {why}"),
        }
    }
}

#[test]
fn every_example_run_line_holds_on_the_emulator() {
    let (mut finished, mut asserts, mut fuel) = (0, 0, 0);
    for ex in examples() {
        let m = module_file(&ex.file, &ex.path, &ex.src);
        let b = build(&ex.file, &m);
        let c = wf::check(&m).expect("checked");
        for r in &ex.runs {
            let name = format!("{} {:?}", ex.file, r.start);
            let mir = run(&c, Dir::Forward, r.fuel, r.budget, &r.start);
            assert_eq!(outcome(mir.clone()), r.want, "{name}: R-MIR");
            // a run that stops for lack of fuel has the outcome of the same
            // run with more fuel
            let mir = match &r.want {
                Want::Stop(why) if why == Stop::Fuel.name() => {
                    fuel += 1;
                    run(&c, Dir::Forward, GENEROUS, GENEROUS, &r.start)
                }
                _ => mir,
            };
            match &mir {
                Ok(_) => finished += 1,
                Err(Stop::Assert) => asserts += 1,
                Err(why) => panic!("{name}: {why} at fuel {GENEROUS}"),
            }
            b.agrees(&name, &r.start, Dir::Forward, &mir);
        }
    }
    // finished lines (4 of them SFuel lines that finish with more fuel),
    // and SAssert lines (one an SFuel line)
    assert_eq!((finished, asserts, fuel), (23, 6, 4));
}

/// The selection the spec/lang README states shows in the compiled
/// examples: MAC, the inverted procedure for `uncall`, the rotation, the
/// unsigned compare, and the loop top's `CBNZ`.
#[test]
fn the_examples_use_the_stated_instructions() {
    let asm = |file: &str| {
        let ex = examples().into_iter().find(|e| e.file == file).expect(file);
        build(file, &module_file(file, &ex.path, &ex.src)).asm
    };
    let dot = asm("dot_product.rc");
    assert!(dot.contains("MAC r7, r1, r4"), "{dot}");
    assert!(dot.contains("p0_inv_entry: SWAPBR r31"), "{dot}");
    assert!(
        dot.contains("NEG r7\n    MAC r7, r1, r4\n    NEG r7"),
        "{dot}"
    );
    let qr = asm("chacha_quarter_round.rc");
    assert!(
        qr.contains("ROTL r4, 16") && qr.contains("ROTL r2, 7"),
        "{qr}"
    );
    let ex = asm("expressions.rc");
    assert!(ex.contains("SLTUX r6, r1, r2"), "{ex}");
    let sum = asm("sum_loop.rc");
    // #692: `from x0 == 0` in words-only mode branches directly on `x0` (r1)
    assert!(sum.contains(": CBNZ r1, "), "{sum}");
}

/// The same module with the blocks of every procedure in another order
/// (R-MIR block order is layout only): a deterministic shuffle, so labels
/// that fall through in the lowered order need a `BRA`/`CBRA` pair, and a
/// conditional entry that neither predecessor falls into gets its `CBRA`
/// stub.
fn shuffled(m: &Module, seed: u64) -> Module {
    let mut x = seed | 1;
    let mut shuffle = |p: &mut Proc| {
        for k in (1..p.blocks.len()).rev() {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            p.blocks.swap(k, (x % (k as u64 + 1)) as usize);
        }
    };
    let mut out = m.clone();
    out.procs.iter_mut().for_each(&mut shuffle);
    shuffle(&mut out.main);
    out
}

/// R-MIR and the emulator on generated programs, as laid out by the
/// lowering and shuffled.
fn check_generated_programs(step: usize, min_finished: usize, min_assert: usize, min_tails: usize) {
    // [finished, SAssert, SFuel] for forward and backward runs
    let mut seen = [[0usize; 3]; 2];
    // the SFuel runs again at fuel and budget GENEROUS
    let mut more = [0usize; 3];
    let (mut stubs, mut bras) = (0, 0);
    let all = programs(0x5eed_0115, 500);
    for (i, case) in all
        .iter()
        .enumerate()
        .filter(|(i, _)| *i == 0 || *i + 1 == all.len() || i % step == 0)
    {
        let name = format!("program {i}:\n{}", case.src);
        let m = module(&name, &case.src);
        let c = wf::check(&m).expect("checked");
        let mixed = shuffled(&m, i as u64 + 1);
        let built = [build(&name, &m), build(&name, &mixed)];
        let asm = &built[1].asm;
        let pairs = |x: &str, y: &str| {
            let next = asm.lines().zip(asm.lines().skip(1));
            next.filter(|(a, b)| a.contains(x) && b.contains(y)).count()
        };
        stubs += pairs(": CBRA ", ": CBNZ ");
        bras += pairs(": BNZ ", ": BRA ");
        let (fuel, budget) = (case.fuel + 12, case.budget + 12);
        for s in [&case.start, &case.other] {
            for dir in [Dir::Forward, Dir::Backward] {
                let mut mir = run(&c, dir, fuel, budget, s);
                seen[dir as usize][stop_index(&mir)] += 1;
                if mir == Err(Stop::Fuel) {
                    // the same run with more fuel, which may finish
                    mir = run(&c, dir, GENEROUS, GENEROUS, s);
                    more[stop_index(&mir)] += 1;
                }
                if mir != Err(Stop::Fuel) {
                    built.iter().for_each(|b| b.agrees(&name, s, dir, &mir));
                }
            }
        }
    }
    eprintln!(
        "[finished, SAssert, SFuel] forward, backward: {seen:?}; SFuel runs at fuel {GENEROUS}: {more:?}; {bras} BNZ+BRA tails, {stubs} CBRA stubs"
    );
    for counts in seen {
        assert!(
            counts[0] > min_finished && counts[1] > min_assert,
            "{seen:?}"
        );
    }
    assert!(more[0] + more[1] > 0, "{more:?}");
    assert!(bras > min_tails && stubs > min_tails, "{bras} {stubs}");
}

#[test]
fn generated_programs_sample_agrees_with_r_mir() {
    check_generated_programs(7, 25, 10, 8);
}

#[test]
#[ignore = "tier2"]
fn tier2_generated_programs_agree_with_r_mir() {
    let _budget = recant_meter_budgets::budget!();
    check_generated_programs(1, 300, 100, 50);
}

/// The generated programs again with 30 variables in front of the
/// generator's, so every variable the program uses lives in the frame of
/// the spilled layout (moved in and out with `EXCH`), and the unused ones
/// hold words that must come back unchanged: R-MIR and the emulator agree
/// as in [`generated_programs_agree_with_r_mir`], loops, calls, recursion
/// and `uncall` included.
/// Never-taken deeply-nested block touching `w0..w20` so the weighted
/// allocator keeps the 21 padding variables in registers and forces the
/// generated program's variables into the spill frame (#624). Its loops'
/// conditions are not literals: a loop on literals runs once and adds no
/// weight (#743).
fn pin_pad_resident() -> &'static str {
    "if 0 then from 1 == 1 do from 1 == 1 do from 1 == 1 do a+=b+c+d+e+f+g+h+i+j+k+l+n+o+p+q+r+s+t+u+z loop skip until 1 == 1 loop skip until 1 == 1 loop skip until 1 == 1 else skip fi 0;\n"
}

fn check_spilled_programs(step: usize, count: usize, min_runs: usize, min_moves: usize) {
    let pad: Vec<String> = "abcdefghijklnopqrstuz"
        .chars()
        .map(|c| c.to_string())
        .chain((0..9).map(|i| format!("w{i}")))
        .collect();
    let front: Vec<u32> = (0..30)
        .map(|i| 0x9e37_79b9u32.wrapping_mul(i + 1))
        .collect();
    let (mut runs, mut moves) = (0, 0);
    let pin = pin_pad_resident();
    for (i, case) in programs(0x5eed_0141, count).iter().enumerate() {
        if i % step != 0 {
            continue;
        }
        let pinned = case
            .src
            .replacen("procedure main\n", &format!("procedure main\n{pin}"), 1);
        assert_ne!(pinned, case.src, "program {i} missing `procedure main`");
        let src = format!("{} {}", pad.join(" "), pinned);
        let name = format!("padded program {i}:\n{src}");
        let m = module(&name, &src);
        let c = wf::check(&m).expect("checked");
        let b = build(&name, &m);
        assert!(b.layout.is_spilled(), "{name}");
        moves += b.asm.matches("EXCH").count();
        let (fuel, budget) = (case.fuel + 12, case.budget + 12);
        for s in [&case.start, &case.other] {
            let store: Vec<u32> = front.iter().chain(s.iter()).copied().collect();
            for dir in [Dir::Forward, Dir::Backward] {
                let mut mir = run(&c, dir, fuel, budget, &store);
                if mir == Err(Stop::Fuel) {
                    mir = run(&c, dir, GENEROUS, GENEROUS, &store);
                }
                if mir != Err(Stop::Fuel) {
                    b.agrees(&name, &store, dir, &mir);
                    runs += 1;
                }
            }
        }
    }
    eprintln!("padded programs: {runs} runs agree, {moves} EXCH in all");
    assert!(runs > min_runs && moves > min_moves, "{runs} {moves}");
}

#[test]
fn generated_programs_with_spilled_variables_sample_agrees_with_r_mir() {
    check_spilled_programs(5, 50, 25, 40);
}

#[test]
#[ignore = "tier2"]
fn tier2_generated_programs_with_spilled_variables_agree_with_r_mir() {
    let _budget = recant_meter_budgets::budget!();
    check_spilled_programs(1, 200, 600, 1000);
}

/// 0 for a finished run, 1 for `SAssert`, 2 for `SFuel` or `SCheck`.
fn stop_index(r: &Result<Vec<u32>, Stop>) -> usize {
    match r {
        Ok(_) => 0,
        Err(Stop::Assert) => 1,
        Err(_) => 2,
    }
}

/// Literals at the edges of the immediates (`ADDI` ±32767, `XORI` below
/// 2^16, and the values just past them), in updates and inside
/// temporaries that are uncomputed, and shifts by 31 and 32, forward and
/// backward.
#[test]
fn immediate_edges_agree_with_r_mir() {
    let src = "x y z
procedure main
  x += 32767; x += 0xffff8001; x += 0xffff8000; x -= 32767; x -= 32768;
  x ^= 0xffff; x ^= 0x10000; x ^= 0xffffffff;
  z ^= y + 0xffff8000; z ^= y - 32768; z ^= y + 32767; z ^= y - 0xffff8001;
  z += (y ^ 0x8000) * (y + 0x12345678);
  x ^= y << 31; z ^= y >> 31; x ^= y << 32; z ^= y >> 32
";
    let m = module("edges", src);
    let b = build("edges", &m);
    let c = wf::check(&m).expect("checked");
    for s in [
        [0, 0, 0],
        [5, 0x8000, 7],
        [0xffff_ffff, 0x7fff_ffff, 1],
        [3, 0x8000_0001, 9],
    ] {
        for dir in [Dir::Forward, Dir::Backward] {
            let end = run(&c, dir, 4, 0, &s);
            assert!(end.is_ok(), "edges: {end:?}");
            b.agrees("edges", &s, dir, &end);
        }
    }
}

/// A rotation by a variable amount (24 instructions, 1 temporary, a
/// `BGTZ`/`CBGTZ` pair around each `ROTL x, 2^i`), for amounts that set no
/// bit, each bit, every bit, and bits above the low five.
#[test]
fn rotation_by_a_variable_agrees_with_r_mir() {
    let src = "x k y\nprocedure main\n  x rotl= k;\n  y rotr= k + x\n";
    let m = module("rotation", src);
    let b = build("rotation", &m);
    for (i, sh) in [1u32, 2, 4, 8, 16].iter().enumerate() {
        let skip = format!("BGTZ r5, 2\n    ROTL r1, {sh}\n    CBGTZ r5, 2");
        assert!(b.asm.contains(&skip), "bit {i}:\n{}", b.asm);
    }
    let c = wf::check(&m).expect("checked");
    for k in [0, 1, 2, 4, 8, 16, 31, 32, 37, 0xffff_ffff] {
        let s = [0x8000_0001, k, 0x1234_5678];
        for dir in [Dir::Forward, Dir::Backward] {
            let end = run(&c, dir, 4, 0, &s);
            assert!(end.is_ok(), "rotation: {end:?}");
            b.agrees("rotation", &s, dir, &end);
        }
    }
}

/// `0 - e` lowers via `NEG`, boolean select `b ^ (c * (a ^ b))` lowers via
/// `CSWAP` (including `a == 0` and nested `Mode::Keep`), non-boolean `c`
/// falls back to `MAC`, and boolean product `c * x` lowers via `NEG` + `ANDX`.
#[test]
fn negation_and_boolean_peepholes_agree_with_r_mir() {
    // 1. 0 - complex_expr uses NEG
    let neg_src = "a b d\nprocedure main\n  d ^= (0 - (a & b)) ^ 5\n";
    let m = module("neg_temp", neg_src);
    let b = build("neg_temp", &m);
    assert!(b.asm.contains("NEG "), "expected NEG:\n{}", b.asm);
    let c = wf::check(&m).expect("checked");
    for s in [[0, 0, 0], [0x1234_5678, 0x8765_4321, 9], [u32::MAX, 1, 7]] {
        for dir in [Dir::Forward, Dir::Backward] {
            let end = run(&c, dir, 4, 0, &s);
            assert!(end.is_ok(), "neg_temp: {end:?}");
            b.agrees("neg_temp", &s, dir, &end);
        }
    }

    // 2. Boolean select (distinct vars, a == 0, nested inside temp) uses CSWAP;
    //    standalone boolean product uses NEG + ANDX without MAC.
    let sel_src = "a b x y z w\nprocedure main\n  x ^= b ^ ((a < b) * (a ^ b));\n  y ^= b ^ ((a == b) * (0 ^ b));\n  z ^= (a < b) * (a + 3);\n  w += (b ^ ((a >> 31) * (a ^ b))) + 1\n";
    let m = module("bool_sel", sel_src);
    let b = build("bool_sel", &m);
    assert!(b.asm.contains("CSWAP "), "expected CSWAP:\n{}", b.asm);
    assert!(b.asm.contains("ANDX "), "expected ANDX:\n{}", b.asm);
    assert!(!b.asm.contains("MAC "), "unexpected MAC:\n{}", b.asm);
    let c = wf::check(&m).expect("checked");
    for (a, bv) in [
        (0u32, 0u32),
        (3, 9),
        (9, 3),
        (0x8000_0001, 5),
        (u32::MAX, u32::MAX),
    ] {
        let s = [a, bv, 11, 22, 33, 44];
        for dir in [Dir::Forward, Dir::Backward] {
            let end = run(&c, dir, 4, 0, &s);
            assert!(end.is_ok(), "bool_sel: {end:?}");
            b.agrees("bool_sel", &s, dir, &end);
        }
    }

    // 3. Non-boolean variable c must NOT emit CSWAP or ANDX (stays sound with MAC).
    let non_bool = "a b c d\nprocedure main\n  d ^= b ^ (c * (a ^ b))\n";
    let m = module("non_bool", non_bool);
    let b = build("non_bool", &m);
    assert!(!b.asm.contains("CSWAP "), "must not emit CSWAP:\n{}", b.asm);
    assert!(b.asm.contains("MAC "), "expected MAC:\n{}", b.asm);
    let c = wf::check(&m).expect("checked");
    for s in [[3, 9, 0, 1], [3, 9, 1, 1], [3, 9, 2, 1], [3, 9, 7, 1]] {
        for dir in [Dir::Forward, Dir::Backward] {
            let end = run(&c, dir, 4, 0, &s);
            assert!(end.is_ok(), "non_bool: {end:?}");
            b.agrees("non_bool", &s, dir, &end);
        }
    }

    // 4. Spilled Mode::Keep (> 6 live temps in a spilled layout) exercising
    //    CSWAP (general, a == 0, nested and top-level), ANDX, and NEG.
    let pad: Vec<String> = (0..30).map(|i| format!("w{i}")).collect();
    let keep_cond = "((0 - (a & b)) & ((b ^ ((a < b) * (a ^ b))) & ((b ^ ((a == b) * (0 ^ b))) & ((((a < b) * (a + 3)) ^ 1) & ((a + 1) & ((b + 2) & ((a ^ 3) & (b ^ 4))))))))";
    let keep_src = format!(
        "{} a b d\nprocedure main\n  d ^= {keep_cond};\n  d ^= b ^ (({keep_cond} == 0) * (a ^ b))\n",
        pad.join(" ")
    );
    let m = module("keep_peepholes", &keep_src);
    let b = build("keep_peepholes", &m);
    assert!(b.layout.is_spilled(), "expected spilled layout:\n{}", b.asm);
    assert!(
        b.asm.contains("temporary slots"),
        "expected Mode::Keep temporary slots:\n{}",
        b.asm
    );
    assert!(b.asm.contains("CSWAP "), "expected CSWAP:\n{}", b.asm);
    assert!(b.asm.contains("ANDX "), "expected ANDX:\n{}", b.asm);
    assert!(b.asm.contains("NEG "), "expected NEG:\n{}", b.asm);
    assert!(!b.asm.contains("MAC "), "unexpected MAC:\n{}", b.asm);
    let c = wf::check(&m).expect("checked");
    for (a, bv, dv) in [
        (0u32, 0u32, 0u32),
        (3, 9, 17),
        (9, 3, 42),
        (0x8000_0001, 5, 0x1234_5678),
        (u32::MAX, u32::MAX, 1),
    ] {
        let mut s: Vec<u32> = (0..30).map(|i| 100 + i).collect();
        s.extend_from_slice(&[a, bv, dv]);
        for dir in [Dir::Forward, Dir::Backward] {
            let end = run(&c, dir, 4, 0, &s);
            assert!(end.is_ok(), "keep_peepholes: {end:?}");
            b.agrees("keep_peepholes", &s, dir, &end);
        }
    }
}

#[test]
fn tagged_payloads_invert_and_bad_tags_trap_on_pisa() {
    let file = "scoped/tagged_state.rc";
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/examples")
        .join(file);
    let src = std::fs::read_to_string(&path).expect("tagged example");
    let m = module_file(file, &path, &src);
    let b = build(file, &m);
    let checked = wf::check(&m).expect("checked");
    for trial in recant_syntax::runs::runs(&src).expect("run vectors") {
        let mir = run(
            &checked,
            Dir::Forward,
            trial.fuel,
            trial.budget,
            &trial.start,
        );
        assert_eq!(outcome(mir.clone()), trial.want, "{:?}", trial.start);
        b.agrees(file, &trial.start, Dir::Forward, &mir);
    }
}
