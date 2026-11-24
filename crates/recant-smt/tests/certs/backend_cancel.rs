//! Exit zeros (#786): an update of `main` that undoes its frame variable's
//! last update in the block, which found it 0, leaves it 0 again, and the
//! spilled store after it skips the `EXCH` (a cancel, `Compiled::cancels`).
//!
//! Tier 1: four programs (words alone, register pressure, a call, the
//! data memory) compiled under a contract take their cancels (`Add`/`Sub`
//! with a wrapping word, `Xor`, a `rotl=`/`rotr=` pair at depth 2, an
//! operand restored under a new name, a variable evicted and reloaded
//! before its uncompute, a cancel right before a call), pass the
//! structural check, and run like the plain program both ways; a swap
//! drops the stack, a reused variable starts 0. Near misses are refused:
//! a cancel removed, one on a resident variable, one on a swap, an
//! access or a call, malformed lists (unsorted, duplicate, out of range,
//! no contract). Tier 3: Z3 proves `backend-sim` and `backend-back-sim`
//! of the four programs with no fallback, the monolithic `backend` and
//! `backend-back` of the scalar one, and the three kernels' simulation
//! certificates (`q16::wrap_angle` here; `pid::PidQ15::step` and
//! `sha256::compress` in `backend_zero_kernels`); it finds a model of a
//! hand-built program that claims a false cancel and skips its store
//! (`backend_struct` takes it; the monolithic `backend` refutes it, and
//! `backend-back`, a claim of reversibility alone, proves it), and of a
//! false cancel with its store. A backward run from a
//! non-image store ends as `Contract` or `Unclean`, not `Done`.

use crate::backend_zero_kernels::{self as kernels, PATHS};
use crate::support::{prove, z3};
use recant_backend::exec::Outcome as EmuOutcome;
use recant_backend::regs::Home;
use recant_backend::{At, Compiled, Step, Target, compile_mem, compile_mem_under};
use recant_emu::isa::Instr;
use recant_emu::machine::Dir as EmuDir;
use recant_mir::ir::{Instr as MirInstr, Module};
use recant_mir::lower::lower;
use recant_mir::wf;
use recant_smt::backend_cert;
use recant_smt::backend_struct::{self, Effect, Report, Span};
use recant_smt::cert::{Certificate, Outcome};
use recant_smt::sim_backend::{self, Fallbacks};

/// The statements before each program's own, `HOT` twice: `v0..v20`
/// each updated eight times, so they take the registers and `v21..v29`
/// live in the frame.
const HOT_N: usize = 168;

/// Words alone. Cancels at offsets 2 (`Sub` undoes `Add`), 7 (`Xor`, with
/// a `rotl=`/`rotr=` pair popped at depth 2) and 12 (`v6` restored under
/// a new name); 13 reuses `v21` from 0; 17 restores `v27` across a swap,
/// which drops the stack: no cancel.
const SCALAR: &str = "procedure main
  HOT;
  HOT;
  v21 += v1;
  v22 ^= v21;
  v21 -= v1;
  v24 ^= v5;
  v24 rotl= v3;
  v28 += v24;
  v24 rotr= v3;
  v24 ^= v5;
  v25 += v6;
  v6 += 7;
  v6 -= 7;
  v27 ^= v25;
  v25 -= v6;
  v21 += v2;
  v22 += v21;
  v26 += v1;
  v26 <=> v27;
  v27 -= v1;
  if v1 == 8 then
    v26 += 3
  else
    v26 += 4
  fi v1 == 8;
  v28 ^= v22
";

/// Register pressure: six frame variables written (no longer 0, so not
/// free to evict) and read by `v29`'s operand, which needs the pool:
/// `v21`, used furthest ahead, is evicted, then reloaded by its cancel
/// (offset 8).
const EVICT: &str = "procedure main
  HOT;
  HOT;
  v22 += v1;
  v24 += v2;
  v25 += v3;
  v26 += v4;
  v27 += v5;
  v28 += v6;
  v21 += v1;
  v29 += (v22 + v23) ^ ((v24 + v25) ^ ((v26 + v27) ^ v28));
  v21 -= v1;
  v28 += v29
";

/// A cancel right before a call (offset 2), which drops every zero.
const CALL: &str = "procedure f
  v29 += v4
procedure main
  HOT;
  HOT;
  v21 += v1;
  v22 ^= v21;
  v21 -= v1;
  call f;
  v21 += v2;
  v22 += v21
";

/// The data memory, with its stops: a cancel of an address operand
/// (offset 2), and one after an exchange of another variable (6).
const MEMORY: &str = "procedure main
  HOT;
  HOT;
  v21 += v1;
  v22 ^= m[v21 & 7];
  v21 -= v1;
  v23 <=> m[3];
  v24 ^= v5;
  v25 += v24;
  v24 ^= v5;
  if v1 == 8 then
    v26 += 3
  else
    v26 += 4
  fi v1 == 8
";

/// The memory program's data memory.
const MSIZE: u32 = 16;

/// The variables the contract makes 0.
const ZERO: [usize; 9] = [0, 21, 22, 24, 25, 26, 27, 28, 29];

/// A program, its data memory and its cancels (offsets from [`HOT_N`]).
type Program = (&'static str, &'static str, u32, &'static [usize]);

const PROGRAMS: [Program; 4] = [
    ("scalar", SCALAR, 0, &[2, 7, 12]),
    ("evict", EVICT, 0, &[8]),
    ("call", CALL, 0, &[2]),
    ("memory", MEMORY, MSIZE, &[2, 6]),
];

fn module(body: &str) -> Module {
    let vars: Vec<String> = (0..30).map(|i| format!("v{i}")).collect();
    let hot: Vec<String> = (0..84).map(|i| format!("v{} += 1", i % 21)).collect();
    let src = format!(
        "{}\n{}",
        vars.join(" "),
        body.replace("HOT", &hot.join("; "))
    );
    lower(&recant_syntax::parse(&src).expect("parses")).expect("lowers")
}

fn contract(zero: &[usize]) -> Vec<u32> {
    (0..30)
        .map(|i| if zero.contains(&i) { u32::MAX } else { 0 })
        .collect()
}

/// A program's module, and its code compiled under the contract.
fn under(src: &str, msize: u32) -> (Module, Compiled) {
    let m = module(src);
    let c = wf::check(&m).expect("checked");
    let p = compile_mem_under(&c, msize, &contract(&ZERO)).expect("compiles");
    (m, p)
}

/// A start store that meets the contract; `v21 += v1` wraps with a large
/// `v1`, and `v21 += v2` does.
fn start(msize: u32, v1: u32) -> Vec<u32> {
    let mut s: Vec<u32> = (0..30).map(|i| i * 19 + 7).collect();
    for i in ZERO {
        s[i] = 0;
    }
    s[1] = v1;
    s[2] = 0xffff_fff0;
    s.extend((0..msize).map(|a| a * 31 + 3));
    s
}

fn exchs(p: &Compiled) -> usize {
    p.program
        .machine
        .prog
        .iter()
        .filter(|w| matches!(recant_emu::encoding::decode(**w), Instr::Exch { .. }))
        .count()
}

fn done(p: &Compiled, from: &[u32], dir: EmuDir) -> Vec<u32> {
    let m = p.try_load(from, dir).expect("meets the contract");
    match p.run(m, 1_000_000) {
        EmuOutcome::Done(s) => s,
        o => panic!("{o:?}"),
    }
}

/// The span of statement `j` of `main`'s block 0.
fn span(r: &Report, p: &Compiled, j: usize) -> Span {
    let at = p.program.labels[&Target::Main.step(0, At::Stmt(j))];
    r.spans[&at].clone()
}

#[test]
fn cancel_programs_pass_the_structural_check_and_run_alike() {
    for (name, src, msize, want) in PROGRAMS {
        let (m, p) = under(src, msize);
        let c = wf::check(&m).expect("checked");
        assert!(p.layout.is_spilled(), "{name}");
        for i in 21..30 {
            assert!(matches!(p.layout.home(i), Home::Word(_)), "{name}: v{i}");
        }
        let want: Vec<(usize, usize)> = want.iter().map(|j| (0, HOT_N + j)).collect();
        assert_eq!(p.cancels, want, "{name}");
        let r = backend_struct::check(&c, &p).unwrap_or_else(|e| panic!("{name}: {e}"));
        let outs: Vec<usize> = r
            .spans
            .values()
            .flat_map(|sp| sp.zero_out.clone())
            .collect();
        assert_eq!(outs.len(), want.len(), "{name}: {outs:?}");
        let plain = compile_mem(&c, msize).expect("compiles");
        assert!(exchs(&p) < exchs(&plain), "{name}");
        for v1 in [5, 8, 0xffff_fffd] {
            let s = start(msize, v1);
            let e = done(&plain, &s, EmuDir::Forward);
            assert_eq!(done(&p, &s, EmuDir::Forward), e, "{name} forward");
            assert_eq!(done(&p, &e, EmuDir::Backward), s, "{name} backward");
        }
    }
}

/// The cases each program is there for, read off the structural check's
/// spans.
#[test]
fn each_case_is_where_it_should_be() {
    let (m, p) = under(SCALAR, 0);
    let c = wf::check(&m).expect("checked");
    let r = backend_struct::check(&c, &p).expect("checks");
    // the reuse: `v21 += v2` starts with v21 0 and writes it
    let sp = span(&r, &p, HOT_N + 13);
    assert!(sp.zero_in.contains(&21), "{:?}", sp.zero_in);
    assert!(matches!(sp.effect, Effect::Update(_, 21, _)));
    // `v27 -= v1` after the swap: no cancel, v27 not 0 after it
    assert!(span(&r, &p, HOT_N + 17).zero_out.is_empty());
    // the evicted variable: not cached at its cancel's start, so the
    // cancel's own last frame `EXCH` loads it
    let (m, p) = under(EVICT, 0);
    let c = wf::check(&m).expect("checked");
    let r = backend_struct::check(&c, &p).expect("checks");
    let sp = span(&r, &p, HOT_N + 8);
    assert_eq!(sp.zero_out, [21]);
    assert!(!sp.in_cache.held.contains(&Some(21)), "{:?}", sp.in_cache);
    assert!(!sp.zero_in.contains(&21));
    // the call drops every zero: v21 is not 0 after it
    let (m, p) = under(CALL, 0);
    let c = wf::check(&m).expect("checked");
    let r = backend_struct::check(&c, &p).expect("checks");
    assert!(!span(&r, &p, HOT_N + 4).zero_in.contains(&21));
    // the memory program's cancel of an address operand has stops
    let (m, p) = under(MEMORY, MSIZE);
    let c = wf::check(&m).expect("checked");
    let r = backend_struct::check(&c, &p).expect("checks");
    let sp = span(&r, &p, HOT_N + 2);
    assert_eq!(sp.zero_out, [21]);
    assert!(!sp.stops.named.is_empty(), "{:?}", sp.stops);
}

/// `p` with its cancels changed by `f`, refused by the structural check
/// with `want` in the reason (empty: any).
fn refused(c: &wf::Checked, p: &Compiled, f: impl Fn(&mut Compiled), want: &str) {
    let mut q = p.clone();
    f(&mut q);
    let e = backend_struct::check(c, &q).expect_err(want);
    assert!(e.contains(want), "{want}: {e}");
}

/// The first statement of `main`'s block 0 that `f` picks.
fn find(c: &wf::Checked, f: impl Fn(&MirInstr) -> bool) -> (usize, usize) {
    let j = c.module().main.blocks[0].body.iter().position(f);
    (0, j.expect("a statement"))
}

#[test]
fn near_misses_are_refused() {
    let (m, p) = under(SCALAR, 0);
    let c = wf::check(&m).expect("checked");
    backend_struct::check(&c, &p).expect("the program itself");
    // a cancel removed whose register was freed with no store: its
    // variable's word is nowhere (`v24`, `v25`)
    for k in 1..p.cancels.len() {
        refused(&c, &p, |q| _ = q.cancels.remove(k), "");
    }
    // `v21` is used again in the stretch, so it stays in its register:
    // with no cancel, the check follows its word there as a term
    let mut q = p.clone();
    q.cancels.remove(0);
    backend_struct::check(&c, &q).expect("v21 kept in its register");
    // on a resident variable (`v0 += 1`)
    refused(
        &c,
        &p,
        |q| q.cancels.insert(0, (0, 0)),
        "not where it lives",
    );
    let swap = find(&c, |i| matches!(i, MirInstr::Swap { .. }));
    refused(&c, &p, |q| q.cancels.push(swap), "not an update of main");
    refused(&c, &p, |q| q.cancels.reverse(), "not sorted");
    refused(&c, &p, |q| q.cancels.push(q.cancels[2]), "not sorted");
    let blocks = c.module().main.blocks.len();
    refused(
        &c,
        &p,
        |q| q.cancels.push((blocks, 0)),
        "not an update of main",
    );
    refused(
        &c,
        &p,
        |q| q.cancels.push((0, 9999)),
        "not an update of main",
    );
    refused(
        &c,
        &p,
        |q| {
            q.zero.clear();
            q.zeros.clear();
        },
        "cancels without a zero contract",
    );
    // an access, and a call: cancels name updates of main only
    let (m, p) = under(MEMORY, MSIZE);
    let c = wf::check(&m).expect("checked");
    let mem = find(&c, |i| matches!(i, MirInstr::Mem { .. }));
    refused(
        &c,
        &p,
        |q| q.cancels.insert(0, mem),
        "not an update of main",
    );
    let (m, p) = under(CALL, 0);
    let c = wf::check(&m).expect("checked");
    let call = find(&c, |i| matches!(i, MirInstr::Call { .. }));
    refused(&c, &p, |q| q.cancels.push(call), "not an update of main");
}

/// A false cancel on `v22 += v21` (`v22` is not 0 after it) with its
/// store kept: the structural check takes the word from the frame; the
/// simulation must refute it.
fn false_cancel() -> (Module, Compiled) {
    let (m, mut p) = under(SCALAR, 0);
    p.cancels.push((0, HOT_N + 14));
    p.cancels.sort_unstable();
    (m, p)
}

#[test]
fn a_false_cancel_with_its_store_passes_the_structural_check() {
    let (m, p) = false_cancel();
    let c = wf::check(&m).expect("checked");
    let r = backend_struct::check(&c, &p).expect("the frame word is taken");
    assert_eq!(span(&r, &p, HOT_N + 14).zero_out, [22]);
}

/// The step of statement `j` of `main`'s block 0.
fn step_at(p: &Compiled, j: usize) -> usize {
    let at = At::Stmt(j);
    let s = p
        .steps
        .iter()
        .position(|s| s.target == Target::Main && s.block == 0 && s.at == at);
    s.expect("the step")
}

/// The hand-built near miss: `v21 += v1; v22 ^= v21; v21 -= v2`, whose
/// last update does not give `v21` back its 0 (`v1 != v2`), with the
/// code of the honest cancel `v21 -= v1` (no store) but `v2`'s register,
/// and a cancel there. `backend_struct` takes it: the check does not
/// prove the 0.
fn hand_built() -> (Module, Compiled) {
    let honest =
        "procedure main\n  HOT;\n  HOT;\n  v21 += v1;\n  v22 ^= v21;\n  v21 -= v1;\n  v28 ^= v22\n";
    let (_, p) = under(honest, 0);
    let (m, plain) = under(&honest.replace("v21 -= v1", "v21 -= v2"), 0);
    assert_eq!(p.cancels, [(0, HOT_N + 2)]);
    assert!(plain.cancels.is_empty());
    let (Home::Reg(r1), Home::Reg(r2)) = (p.layout.home(1), p.layout.home(2)) else {
        panic!("v1 and v2 in registers")
    };
    let at = step_at(&p, HOT_N + 2);
    let mut insts = p.steps[at].insts.clone();
    let mut n = 0;
    for r in insts.iter_mut().flat_map(|i| i.regs.iter_mut()) {
        if *r == r1 {
            *r = r2;
            n += 1;
        }
    }
    assert_eq!(n, 1, "one operand is v1's");
    let mut steps = p.steps.clone();
    steps[at] = Step {
        insts,
        ..steps[at].clone()
    };
    let label = format!("{}:", Target::Main.step(0, At::Stmt(HOT_N + 2)));
    let lines: Vec<&str> = p.asm.lines().collect();
    let k = lines.iter().position(|l| *l == label).expect("the label");
    let mut asm: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
    let (from, to) = (format!("r{}", r1.index()), format!("r{}", r2.index()));
    for l in asm[k + 1..]
        .iter_mut()
        .take_while(|l| l.starts_with("    "))
    {
        let ws: Vec<String> = l
            .split_inclusive(|ch: char| !ch.is_ascii_alphanumeric())
            .map(
                |w| match w.trim_end_matches(|ch: char| !ch.is_ascii_alphanumeric()) == from {
                    true => w.replacen(&from, &to, 1),
                    false => w.to_string(),
                },
            )
            .collect();
        *l = ws.concat();
    }
    let asm = asm.join("\n") + "\n";
    let q = Compiled {
        program: recant_emu::asm::assemble(&asm).expect("assembles"),
        asm,
        steps,
        ..p
    };
    (m, q)
}

#[test]
fn a_hand_built_false_cancel_passes_the_structural_check() {
    let (m, q) = hand_built();
    let c = wf::check(&m).expect("checked");
    backend_struct::check(&c, &q).expect("the check does not prove the 0");
    // and it is wrong: it does not end as the plain program does
    let plain = compile_mem(&c, 0).expect("compiles");
    let s = start(0, 5);
    let m = q.try_load(&s, EmuDir::Forward).expect("meets the contract");
    let got = q.run(m, 1_000_000);
    assert_ne!(got, EmuOutcome::Done(done(&plain, &s, EmuDir::Forward)));
}

/// A backward run from a non-image store: `v24`, whose cancel skipped
/// its store, is 5 at the end, not 0. The backward code skips its load,
/// so the run cannot give back a start that meets the contract.
#[test]
fn a_backward_run_from_a_non_image_store_is_not_done() {
    let (m, p) = under(SCALAR, 0);
    let c = wf::check(&m).expect("checked");
    let mut end = done(&p, &start(0, 5), EmuDir::Forward);
    assert_eq!(end[24], 0, "v24 ends 0");
    end[24] = 5;
    let back = p.try_load(&end, EmuDir::Backward).expect("never refused");
    let got = p.run(back, 1_000_000);
    assert!(
        matches!(got, EmuOutcome::Contract(_) | EmuOutcome::Unclean(_)),
        "{got:?}"
    );
    // the plain program takes that store backward
    let plain = compile_mem(&c, 0).expect("compiles");
    let back = plain.try_load(&end, EmuDir::Backward).expect("any store");
    assert!(matches!(plain.run(back, 1_000_000), EmuOutcome::Done(_)));
}

fn verdict(c: &Certificate) -> Outcome {
    prove(&z3(), c)
        .unwrap_or_else(|e| panic!("{}: {e}", c.name))
        .outcome
}

fn proved(c: &Certificate) {
    let v = verdict(c);
    assert!(matches!(v, Outcome::Proved), "{}: {v:?}", c.name);
}

fn refuted(c: &Certificate) {
    let v = verdict(c);
    assert!(matches!(v, Outcome::Refuted(_)), "{}: {v:?}", c.name);
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn cancel_programs_are_certified() {
    for (name, src, msize, _) in PROGRAMS {
        let (m, p) = under(src, msize);
        let c = wf::check(&m).expect("checked");
        proved(&sim_backend::backend(&c, &p, name).expect("backend-sim"));
        proved(&sim_backend::backend_back(&c, &p, name).expect("backend-back-sim"));
        for back in [false, true] {
            let f = sim_backend::fallbacks(&c, &p, back).expect("fallbacks");
            assert_eq!(f, Fallbacks::default(), "{name} back {back}");
        }
    }
    let (m, p) = under(SCALAR, 0);
    let c = wf::check(&m).expect("checked");
    proved(&backend_cert::backend(&c, &p, "scalar").expect("backend"));
    proved(&backend_cert::backend_back(&p, "scalar").expect("backend-back"));
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn false_cancels_are_refuted() {
    for (m, p) in [hand_built(), false_cancel()] {
        let c = wf::check(&m).expect("checked");
        refuted(&sim_backend::backend(&c, &p, "false").expect("backend-sim"));
        refuted(&sim_backend::backend_back(&c, &p, "false").expect("backend-back-sim"));
    }
    // the monolithic `backend` runs the real words: it refutes the
    // hand-built program too. `backend-back` claims only that the code
    // runs back to its exact start, which every PISA-T program does: it
    // proves even this one, so it cannot catch a false cancel
    let (m, q) = hand_built();
    let c = wf::check(&m).expect("checked");
    refuted(&backend_cert::backend(&c, &q, "false").expect("backend"));
    proved(&backend_cert::backend_back(&q, "false").expect("backend-back"));
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn kernels_with_cancels_are_certified() {
    for path in &PATHS[..3] {
        let k = kernels::kernel(path);
        let (_, p) = kernels::both(&k);
        assert!(!p.cancels.is_empty(), "{}: cancels", k.name);
    }
    assert_eq!(kernels::certified(&kernels::kernel(PATHS[2])), 2);
}
