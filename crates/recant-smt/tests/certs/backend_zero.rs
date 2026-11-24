//! The entry-zero contract (#782): a spilled first touch of a variable the
//! contract makes 0 skips its `EXCH` while it stays 0.
//!
//! Tier 1: two multi-block programs (words alone, and with the data
//! memory) compiled under a contract pass the structural check with fewer
//! `EXCH`s, run like the plain program both ways, and keep their zero
//! sets as the dataflow says (a swap drops both, a branch write drops at
//! the join); an empty or partial contract, or a registers-only layout,
//! compiles as before; the backward form is refused under a contract;
//! malformed zero sets are refused (unsorted, out of range, sets with no
//! contract, the wrong count, `begin` past the contract, a set past a
//! call); three near misses are
//! refused (a skipped `EXCH` of a variable not 0, a zero set past a join,
//! a dirty variable evicted with no `EXCH` mid-statement); the emulator
//! refuses a forward store and a backward end that break the contract.
//! Tier 3: Z3 proves the four backend certificates of both programs with
//! no fallback, and refutes the skipped `EXCH` on the words form.

use crate::support::{prove, z3};
use recant_backend::exec::{ContractError, Outcome as EmuOutcome};
use recant_backend::op::Op;
use recant_backend::regs::Home;
use recant_backend::rules::Inst;
use recant_backend::{At, Compiled, Step, Target, compile_mem, compile_mem_under, zeros};
use recant_emu::isa::{Instr, Reg};
use recant_emu::machine::Dir as EmuDir;
use recant_mir::ir::{Link, Module, Region};
use recant_mir::lower::lower;
use recant_mir::wf;
use recant_smt::backend_cert::{self, BackendError};
use recant_smt::backend_struct;
use recant_smt::cert::{Certificate, Outcome};
use recant_smt::sim_backend::{self, Fallbacks};

/// 30 variables: `v0..v20`, each updated four times, take the
/// registers (no loop, so the monolithic certificates take it too), so
/// `v21..v29` live in the frame (`v29` is never touched). The contract
/// makes [`ZERO`] 0: `v21` and `v24` are written at their first touch
/// (`v24 ^= v23` copies a variable that is not 0: two pool registers
/// then hold one term), `v26` and `v27` are swapped (both drop), `v25`
/// and `v26` are written on one branch each (both drop at the join).
const SCALAR: &str = "procedure main
  HOT;
  HOT;
  HOT;
  HOT;
  v21 += 1;
  v22 ^= v21;
  v24 ^= v23;
  v28 += v24;
  v22 ^= v23;
  v26 <=> v27;
  if v1 == 8 then
    v25 += 3;
    v22 += v25
  else
    v26 += 4
  fi v1 == 8;
  v27 += v24;
  v28 ^= v22
";

/// [`SCALAR`] with the data memory: a zero variable exchanged with a
/// memory word, and one that reads one.
const MEMORY: &str = "procedure main
  HOT;
  HOT;
  HOT;
  HOT;
  v21 <=> m[3];
  v22 ^= m[v1 & 7];
  v24 ^= v23;
  v28 += v24;
  v22 ^= v23;
  v26 <=> v27;
  if v1 == 8 then
    v25 += v21
  else
    v26 += 4
  fi v1 == 8;
  v27 += v24;
  v28 ^= v22
";

/// The memory program's data memory.
const MSIZE: u32 = 16;

/// The variables the contract makes 0.
const ZERO: [usize; 9] = [0, 21, 22, 24, 25, 26, 27, 28, 29];

fn module(body: &str) -> Module {
    let vars: Vec<String> = (0..30).map(|i| format!("v{i}")).collect();
    let hot: Vec<String> = (0..21).map(|i| format!("v{i} += 1")).collect();
    let src = format!(
        "{}\n{}",
        vars.join(" "),
        body.replace("HOT", &hot.join("; "))
    );
    lower(&recant_syntax::parse(&src).expect("parses")).expect("lowers")
}

/// A contract with a full-word mask for each of `zero`.
fn contract(zero: &[usize]) -> Vec<u32> {
    (0..30)
        .map(|i| if zero.contains(&i) { u32::MAX } else { 0 })
        .collect()
}

/// The two programs: words alone (`msize` 0) and with memory.
fn programs() -> [(&'static str, Module, u32); 2] {
    [
        ("scalar", module(SCALAR), 0),
        ("memory", module(MEMORY), MSIZE),
    ]
}

/// A start store that meets the contract, with `v1` as given.
fn start(msize: u32, v1: u32) -> Vec<u32> {
    let mut s: Vec<u32> = (0..30).map(|i| i * 19 + 7).collect();
    for i in ZERO {
        s[i] = 0;
    }
    s[1] = v1;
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

fn run(p: &Compiled, from: &[u32], dir: EmuDir) -> EmuOutcome {
    let m = p.try_load(from, dir).expect("meets the contract");
    p.run(m, 1_000_000)
}

fn done(o: EmuOutcome) -> Vec<u32> {
    match o {
        EmuOutcome::Done(s) => s,
        o => panic!("{o:?}"),
    }
}

#[test]
fn zero_programs_pass_the_structural_check_and_run_alike() {
    for (name, m, msize) in programs() {
        let c = wf::check(&m).expect("checked");
        let plain = compile_mem(&c, msize).expect("compiles");
        let p = compile_mem_under(&c, msize, &contract(&ZERO)).expect("compiles under");
        assert!(p.layout.is_spilled(), "{name}");
        for i in 21..30 {
            assert!(matches!(p.layout.home(i), Home::Word(_)), "{name}: v{i}");
        }
        assert_eq!(p.zero, ZERO, "{name}");
        assert_eq!(p.zeros.len(), m.main.blocks.len(), "{name}");
        // the swap drops both; a branch's write drops at the join
        let swap = first_writing(&m, &[26, 27]).expect("the swap").0;
        assert!(p.zeros[swap].contains(&26) && p.zeros[swap].contains(&27));
        let post = zeros::post_block(&m.main, swap, &p.zeros[swap]);
        assert!(!post.contains(&26) && !post.contains(&27), "{name}");
        let join = m
            .main
            .blocks
            .iter()
            .position(|b| matches!(&b.head, Link::Fork(f) if f.region == Region::If));
        let z = &p.zeros[join.expect("the join")];
        assert!(
            z.contains(&29) && !z.contains(&25) && !z.contains(&26),
            "{name}: {z:?}"
        );
        let r = backend_struct::check(&c, &p).unwrap_or_else(|e| panic!("{name}: {e}"));
        // `v24 ^= v23`: two pool registers hold v23's word, each its own
        let alias = r.spans.values().any(|sp| {
            let held = &sp.out_cache.held;
            held.contains(&Some(23)) && held.contains(&Some(24)) && sp.zero_in.contains(&24)
        });
        assert!(alias, "{name}: the aliased copy is cached");
        assert!(exchs(&p) < exchs(&plain), "{name}: {}", p.asm);
        for v1 in [5, 6] {
            let s = start(msize, v1);
            let e = done(run(&plain, &s, EmuDir::Forward));
            assert_eq!(done(run(&p, &s, EmuDir::Forward)), e, "{name} forward");
            assert_eq!(done(run(&p, &e, EmuDir::Backward)), s, "{name} backward");
        }
    }
}

#[test]
fn an_empty_or_partial_contract_compiles_as_before() {
    for (name, m, msize) in programs() {
        let c = wf::check(&m).expect("checked");
        let plain = compile_mem(&c, msize).expect("compiles");
        let partial: Vec<u32> = (0..30)
            .map(|i| if i > 20 { 0xffff_0000 } else { 0 })
            .collect();
        for zero in [Vec::new(), partial] {
            let p = compile_mem_under(&c, msize, &zero).expect("compiles");
            assert!(p.zero.is_empty() && p.zeros.is_empty(), "{name}");
            assert_eq!(p.asm, plain.asm, "{name}");
        }
    }
}

fn mismatch(r: Result<Certificate, BackendError>, what: &str) {
    match r {
        Err(BackendError::Mismatch(e)) => assert!(e.contains("entry-zero"), "{what}: {e}"),
        other => panic!("{what}: {:?}", other.map(|c| c.name)),
    }
}

#[test]
fn the_backward_form_is_refused_under_a_contract() {
    for (name, m, msize) in programs() {
        let c = wf::check(&m).expect("checked");
        let p = compile_mem_under(&c, msize, &contract(&ZERO)).expect("compiles");
        mismatch(
            sim_backend::backend_backward(&c, &p, name),
            "backend_backward",
        );
        let words = sim_backend::backend_backward_words(&c, &p, name);
        mismatch(words, "backend_backward_words");
        match sim_backend::backward_fallbacks(&c, &p) {
            Err(BackendError::Mismatch(e)) => assert!(e.contains("entry-zero"), "{e}"),
            other => panic!("backward_fallbacks: {other:?}"),
        }
        mismatch(
            backend_cert::backend_backward(&c, &p, name),
            "cert backward",
        );
        // a partial mask is no contract: the backward form is built
        let partial: Vec<u32> = (0..30).map(|i| if i > 20 { 0xff00 } else { 0 }).collect();
        let q = compile_mem_under(&c, msize, &partial).expect("compiles");
        assert!(q.zero.is_empty());
        sim_backend::backend_backward(&c, &q, name).expect("built");
    }
}

/// `p`, compiled under the contract `under`, claiming only `ZERO`: its
/// code skips an `EXCH` of `v23`, which may not be 0.
fn skips_v23(c: &wf::Checked, msize: u32) -> Compiled {
    let mut under = ZERO.to_vec();
    under.push(23);
    under.sort_unstable();
    let mut p = compile_mem_under(c, msize, &contract(&under)).expect("compiles");
    p.zero = ZERO.to_vec();
    p.zeros = zeros::must_zero(&c.module().main, &p.zero);
    p
}

#[test]
fn a_skipped_exch_of_a_variable_not_zero_is_refused() {
    for (name, m, msize) in programs() {
        let c = wf::check(&m).expect("checked");
        let bad = skips_v23(&c, msize);
        let honest = compile_mem_under(&c, msize, &contract(&ZERO)).expect("compiles");
        assert_ne!(bad.asm, honest.asm, "{name}: the code skips an EXCH");
        let e = backend_struct::check(&c, &bad).expect_err(name);
        assert!(!e.is_empty());
    }
}

#[test]
fn a_zero_set_past_a_join_is_refused() {
    for (name, m, msize) in programs() {
        let c = wf::check(&m).expect("checked");
        let p = compile_mem_under(&c, msize, &contract(&ZERO)).expect("compiles");
        let begin = zeros::begin(&m.main).expect("begin");
        let mut tried = 0;
        for k in (0..p.zeros.len()).filter(|k| *k != begin && !p.zeros[*k].contains(&25)) {
            let mut q = p.clone();
            q.zeros[k].push(25);
            q.zeros[k].sort_unstable();
            let e = backend_struct::check(&c, &q).expect_err(name);
            assert!(e.contains("zero set"), "{name} block {k}: {e}");
            tried += 1;
        }
        assert!(tried > 0, "{name}");
    }
}

/// The first statement of `main` that writes exactly the positions `w`:
/// its block and index.
fn first_writing(m: &Module, w: &[usize]) -> Option<(usize, usize)> {
    m.main.blocks.iter().enumerate().find_map(|(k, b)| {
        let mut slots = b.head.values().to_vec();
        for (j, i) in b.body.iter().enumerate() {
            if zeros::written(i, &slots).as_deref() == Some(w) {
                return Some((k, j));
            }
            zeros::step_slots(i, &mut slots);
        }
        None
    })
}

/// The step of statement `j` of `main`'s block `k`.
fn step_at(p: &Compiled, k: usize, j: usize) -> usize {
    p.steps
        .iter()
        .position(|s| s.target == Target::Main && s.block == k && s.at == At::Stmt(j))
        .expect("the step")
}

/// `p` with the instances of step `at` replaced by `insts`, its code by
/// theirs.
fn restepped(p: &Compiled, at: usize, insts: Vec<Inst>) -> Compiled {
    let s = &p.steps[at];
    let text = |is: &[Inst]| -> Vec<String> {
        is.iter()
            .flat_map(|i| {
                let t = i.text().expect("an instance");
                t.lines()
                    .map(|l| format!("    {}", l.trim()))
                    .collect::<Vec<_>>()
            })
            .collect()
    };
    let (old, new) = (text(&s.insts), text(&insts));
    let label = format!("{}:", s.target.step(s.block, s.at));
    let lines: Vec<&str> = p.asm.lines().collect();
    let k = lines.iter().position(|l| *l == label).expect("the label") + 1;
    assert_eq!(lines[k..k + old.len()].join("\n"), old.join("\n"));
    let mut out: Vec<String> = lines[..k].iter().map(|l| l.to_string()).collect();
    out.extend(new);
    out.extend(lines[k + old.len()..].iter().map(|l| l.to_string()));
    let asm = out.join("\n") + "\n";
    let mut steps = p.steps.clone();
    steps[at] = Step {
        insts,
        ..steps[at].clone()
    };
    Compiled {
        program: recant_emu::asm::assemble(&asm).expect("assembles"),
        asm,
        steps,
        ..p.clone()
    }
}

/// The delayed dirty mark (#782's build note 3): `v21 += 1` writes `v21`
/// at its first touch (no load), and then a middle eviction drops it with
/// no `EXCH` (as if it were still 0) to load `v23` into its register: the
/// `EXCH` that loads `v23` moves `v21`'s new word into `v23`'s frame word.
#[test]
fn a_dirty_variable_evicted_with_no_exch_is_refused() {
    let m = module(SCALAR);
    let c = wf::check(&m).expect("checked");
    let p = compile_mem_under(&c, 0, &contract(&ZERO)).expect("compiles");
    let (k, j) = first_writing(&m, &[21]).expect("`v21 += 1`");
    assert!(p.zeros[k].contains(&21), "v21 is 0 there");
    let at = step_at(&p, k, j);
    let insts = &p.steps[at].insts;
    let r = insts[0].regs[0];
    assert!(
        r.index() > p.layout.cond().index(),
        "v21 in a pool register"
    );
    let Home::Word(a) = p.layout.home(23) else {
        panic!("v23 in the frame")
    };
    let r29 = Reg::from_bits(29);
    let mut bad = vec![insts[0].clone()];
    bad.push(Op::Xori(r29, a as u16).inst());
    bad.push(Op::Exch(r, r29).inst());
    bad.push(Op::Xori(r29, a as u16).inst());
    bad.extend(insts[1..].iter().cloned());
    let q = restepped(&p, at, bad);
    let e = backend_struct::check(&c, &q).expect_err("a dirty eviction");
    assert!(!e.is_empty());
    backend_struct::check(&c, &p).expect("the program itself");
}

#[test]
fn the_emulator_refuses_stores_that_break_the_contract() {
    for (name, m, msize) in programs() {
        let c = wf::check(&m).expect("checked");
        let p = compile_mem_under(&c, msize, &contract(&ZERO)).expect("compiles");
        let mut bad = start(msize, 5);
        bad[22] = 9;
        assert_eq!(
            p.try_load(&bad, EmuDir::Forward).map(|_| ()),
            Err(ContractError { var: 22, word: 9 }),
            "{name}"
        );
        // backward, no store is refused at the start: a clean end that
        // breaks the contract is (v29, never touched, ends as it starts)
        let plain = compile_mem(&c, msize).expect("compiles");
        let mut end = done(run(&p, &start(msize, 5), EmuDir::Forward));
        end[29] = 5;
        let m = p.try_load(&end, EmuDir::Backward).expect("never refused");
        assert!(
            matches!(p.run(m, 1_000_000), EmuOutcome::Contract(_)),
            "{name}"
        );
        assert!(matches!(
            run(&plain, &end, EmuDir::Backward),
            EmuOutcome::Done(_)
        ));
    }
}

fn proved(c: &Certificate) {
    let v = prove(&z3(), c).unwrap_or_else(|e| panic!("{}: {e}", c.name));
    assert!(
        matches!(v.outcome, Outcome::Proved),
        "{}: {:?}",
        c.name,
        v.outcome
    );
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn zero_programs_are_certified() {
    for (name, m, msize) in programs() {
        let c = wf::check(&m).expect("checked");
        let p = compile_mem_under(&c, msize, &contract(&ZERO)).expect("compiles");
        proved(&sim_backend::backend(&c, &p, name).expect("backend-sim"));
        proved(&sim_backend::backend_back(&c, &p, name).expect("backend-back-sim"));
        proved(&backend_cert::backend(&c, &p, name).expect("backend"));
        proved(&backend_cert::backend_back(&p, name).expect("backend-back"));
        for back in [false, true] {
            let f = sim_backend::fallbacks(&c, &p, back).expect("fallbacks");
            assert_eq!(f, Fallbacks::default(), "{name} back {back}");
        }
    }
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_skipped_exch_of_a_variable_not_zero_is_refuted() {
    for (name, m, msize) in programs() {
        let c = wf::check(&m).expect("checked");
        let cert = sim_backend::backend_words(&c, &skips_v23(&c, msize), name).expect("built");
        let v = prove(&z3(), &cert).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(
            matches!(v.outcome, Outcome::Refuted(_)),
            "{name}: {:?}",
            v.outcome
        );
    }
}

/// A registers-only program has no spill move to skip: compiled under a
/// contract it is the plain program, with no zero sets, and keeps the
/// backward form.
#[test]
fn a_registers_only_program_drops_its_contract() {
    let src = "x y\nprocedure main\n  y += x;\n  x += 1\n";
    let m = lower(&recant_syntax::parse(src).expect("parses")).expect("lowers");
    let c = wf::check(&m).expect("checked");
    let p = recant_backend::compile_under(&c, &[u32::MAX, u32::MAX]).expect("compiles");
    assert!(!p.layout.is_spilled());
    assert!(p.zero.is_empty() && p.zeros.is_empty());
    assert_eq!(p.asm, recant_backend::compile(&c).expect("compiles").asm);
    p.try_load(&[3, 4], EmuDir::Forward).expect("any store");
    sim_backend::backend_backward(&c, &p, "registers").expect("built");
}

/// `p` with its zero sets changed by `f`, refused by the structural
/// check with `want` in the reason.
fn refused_sets(c: &wf::Checked, p: &Compiled, f: impl Fn(&mut Compiled), want: &str) {
    let mut q = p.clone();
    f(&mut q);
    let e = backend_struct::check(c, &q).expect_err(want);
    assert!(e.contains(want), "{want}: {e}");
}

/// Each way the zero sets can be malformed is refused by the check's own
/// verification of them.
#[test]
fn malformed_zero_sets_are_refused() {
    let m = module(SCALAR);
    let c = wf::check(&m).expect("checked");
    let p = compile_mem_under(&c, 0, &contract(&ZERO)).expect("compiles");
    backend_struct::check(&c, &p).expect("the program itself");
    let begin = zeros::begin(&m.main).expect("begin");
    refused_sets(&c, &p, |q| q.zero.swap(1, 2), "not sorted");
    refused_sets(&c, &p, |q| q.zero.insert(1, 21), "not sorted");
    refused_sets(&c, &p, |q| q.zero.push(30), "not sorted");
    refused_sets(
        &c,
        &p,
        |q| {
            q.zero.clear();
            q.zeros.iter_mut().for_each(Vec::clear);
            q.zeros[begin].push(21);
        },
        "zero sets without a zero contract",
    );
    refused_sets(&c, &p, |q| _ = q.zeros.pop(), "zero sets for");
    refused_sets(
        &c,
        &p,
        |q| {
            q.zero.retain(|i| *i != 29);
            q.zeros = zeros::must_zero(&m.main, &q.zero);
            q.zeros[begin].push(29);
        },
        "past the contract",
    );
}

/// A call drops every zero variable: a block after it that claims one
/// is refused.
#[test]
fn a_zero_set_past_a_call_is_refused() {
    let src = "x y\nprocedure f\n  y += 1\nprocedure main\n  x += 1;\n  call f;\n  if x == 2 then\n    y += 1\n  else\n    y += 2\n  fi x == 2\n";
    let m = lower(&recant_syntax::parse(src).expect("parses")).expect("lowers");
    let c = wf::check(&m).expect("checked");
    let mut p = compile_mem(&c, 0).expect("compiles");
    p.zero = vec![1];
    p.zeros = zeros::must_zero(&m.main, &p.zero);
    backend_struct::check(&c, &p).expect("the sets the dataflow gives");
    let (k, _) = m
        .main
        .blocks
        .iter()
        .enumerate()
        .flat_map(|(k, b)| b.body.iter().map(move |i| (k, i)))
        .find(|(_, i)| matches!(i, recant_mir::ir::Instr::Call { .. }))
        .expect("the call");
    assert!(p.zeros[k].contains(&1), "y is 0 before the call");
    let after: Vec<usize> = (0..p.zeros.len())
        .filter(|j| *j != k && p.zeros[*j].is_empty())
        .collect();
    assert!(!after.is_empty());
    for j in after {
        refused_sets(&c, &p, |q| q.zeros[j].push(1), "zero set");
    }
}
