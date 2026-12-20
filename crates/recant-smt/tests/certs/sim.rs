//! The simulation certificates (crate README, Simulation certificates) on
//! the real programs, loops and recursion included: `invert-sim` for every
//! procedure of the examples and every lifted function, `backend-sim` for
//! every compiled program. Each is proved (the audit run checks the kept answers again). The
//! relation checkers are tested on near misses: a wrong relation (a label
//! map, the homes, a cut point, an exit) or a wrong inverse of a real
//! program is refuted, and the interpreter confirms the wrong inverses.
//! Needs Z3 for the proofs (scripts/smt/setup.sh).

use crate::proofs::prove_all;
use crate::support::{
    Built, EXAMPLE_LOOPS, EXAMPLE_PROCEDURES, LIFTED_FUNCTIONS, LIFTED_LOOPS, LIMIT,
    compiled_examples, compiled_lifted, demangled, examples, lifted, targets, z3,
};
use recant_backend::exec::Outcome as Emu;
use recant_emu::machine::Dir as EmuDir;
use recant_mir::interp::run;
use recant_mir::invert;
use recant_mir::ir::{Dir, Instr, Label, Link, Module, Proc, Region, UpdateOp};
use recant_mir::wf::{self, Checked};

use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::model::Val;
use recant_smt::rmir::{self, Target};
use recant_smt::sim_backend::{backend, backend_back, backend_with, backend_words};
use recant_smt::sim_invert::{self, Mirror};
use recant_smt::sim_relation::Relation;
use recant_smt::smtlib::{Script, Sort};
use std::collections::HashMap;
use std::sync::Arc;

/// Fuel and budget for the interpreter: enough for every run line and
/// deterministic start that ends.
const FUEL: u32 = 64;

/// Does slice 1's whole-run encoder refuse `target` of `c` (a loop or a
/// recursive call)?
fn refused_by_slice_1(c: &Checked, target: Target) -> bool {
    let mut s = Script::new();
    let x: Vec<String> = (0..c.module().vars.len())
        .map(|i| s.declare(&format!("x{i}"), Sort::Bv(32)))
        .collect();
    rmir::encode(&mut s, c, target, Dir::Forward, &x).is_err()
}

/// The `invert-sim` certificate of every procedure, and how many of them
/// slice 1 refuses.
fn invert_certificates() -> (Vec<Certificate>, usize) {
    let (mut certs, mut looped) = (Vec::new(), 0);
    let mut add = |c: &Checked, target: Target, what: String| {
        looped += usize::from(refused_by_slice_1(c, target));
        let cert = sim_invert::invert(c, target, &what).unwrap_or_else(|e| panic!("{what}: {e}"));
        certs.push(cert);
    };
    for ex in examples() {
        let c = wf::check(&ex.module).expect("checked");
        for (name, target) in targets(&c) {
            add(&c, target, format!("{} {name}", ex.file));
        }
    }
    for (sym, l) in lifted() {
        let c = l.checked().expect("checked");
        add(&c, Target::Main, format!("lifted {}", demangled(&sym)));
    }
    (certs, looped)
}

/// Every compiled program: each example procedure as `main`, each lifted
/// function.
fn compiled() -> Vec<Built> {
    let mut all = compiled_examples();
    all.extend(compiled_lifted());
    all
}

/// The `backend-sim` certificate of every compiled program, and how many
/// of them slice 1 refuses.
fn backend_certificates(all: &[Built]) -> (Vec<Certificate>, usize) {
    let (mut certs, mut looped) = (Vec::new(), 0);
    for b in all {
        let c = wf::check(&b.module).expect("checked");
        looped += usize::from(refused_by_slice_1(&c, Target::Main));
        let cert = backend(&c, &b.compiled, &b.name).unwrap_or_else(|e| panic!("{}: {e}", b.name));
        certs.push(cert);
    }
    (certs, looped)
}

/// The `backend-back-sim` certificate of every compiled program, and how
/// many of them slice 1 refuses.
fn backend_back_certificates(all: &[Built]) -> (Vec<Certificate>, usize) {
    let (mut certs, mut looped) = (Vec::new(), 0);
    for b in all {
        let c = wf::check(&b.module).expect("checked");
        looped += usize::from(refused_by_slice_1(&c, Target::Main));
        let cert =
            backend_back(&c, &b.compiled, &b.name).unwrap_or_else(|e| panic!("{}: {e}", b.name));
        certs.push(cert);
    }
    (certs, looped)
}

/// What the interpreter and the emulator do on the program's starts, for
/// a refuted certificate: the first start where they differ, or the
/// interpreter's forward and backward runs do not undo each other.
fn confirm(all: &[Built], name: &str) -> String {
    let Some(b) = all.iter().find(|b| b.name == name) else {
        return format!("no compiled program {name}");
    };
    let c = wf::check(&b.module).expect("checked");
    let p = &b.compiled;
    for st in &b.starts {
        let Ok(end) = run(&c, Dir::Forward, FUEL, FUEL, st) else {
            continue;
        };
        let back = run(&c, Dir::Backward, FUEL, FUEL, &end);
        let emu = p.run(p.load(st, EmuDir::Forward), LIMIT);
        if back.as_ref() != Ok(st) || emu != Emu::Done(end.clone()) {
            return format!(
                "from {st:x?}: R-MIR ends {end:x?}, R-MIR back {back:x?}, recant-emu {emu:x?}"
            );
        }
    }
    format!("the {} starts agree", b.starts.len())
}

/// Every simulation certificate is built, for every procedure and every
/// compiled program, and each query has the same text when built twice
/// (no solver).
fn check_backend_sim_queries(all: &[Built]) -> (usize, usize) {
    let (a, l1) = backend_certificates(all);
    let (b, _) = backend_certificates(all);
    assert_eq!(a.len(), all.len(), "backend-sim");
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(x.query, y.query, "{}", x.name);
    }
    let forward = a;
    let ((a, l2), (b, _)) = (
        backend_back_certificates(all),
        backend_back_certificates(all),
    );
    assert_eq!(a.len(), all.len(), "backend-back-sim");
    assert_eq!(l1, l2, "refused by slice 1");
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(x.query, y.query, "{}", x.name);
    }
    // the backward undo of a span rests on the forward lemmas (#231,
    // `sim_back`): each backward certificate carries exactly the forward
    // certificate's rule and flow lemmas
    let texts = |c: &Certificate| c.lemmas.iter().map(|l| l.query.clone()).collect::<Vec<_>>();
    for (x, y) in forward.iter().zip(&a) {
        assert_eq!(texts(x), texts(y), "{}: the backward lemmas", x.name);
    }
    assert!(forward.iter().any(|x| !x.lemmas.is_empty()), "no lemma");
    (forward.len(), l1)
}

#[test]
#[ignore = "tier2"]
fn tier2_simulation_queries_are_built_and_the_same_on_every_build() {
    let _budget = recant_meter_budgets::budget!();
    let (a, looped) = invert_certificates();
    let (b, _) = invert_certificates();
    assert_eq!(a.len(), EXAMPLE_PROCEDURES + LIFTED_FUNCTIONS, "invert-sim");
    assert_eq!(looped, EXAMPLE_LOOPS + LIFTED_LOOPS, "refused by slice 1");
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(x.query, y.query, "{}", x.name);
    }
    let all = compiled();
    let (count, looped) = check_backend_sim_queries(&all);
    assert_eq!(count, EXAMPLE_PROCEDURES + LIFTED_FUNCTIONS);
    assert_eq!(looped, EXAMPLE_LOOPS + LIFTED_LOOPS, "refused by slice 1");
}

/// Tier 1 representative: `invert-sim`, `backend-sim`, and `backend-back-sim` built twice on a sample.
#[test]
fn simulation_queries_sample_builds_and_repeats() {
    let exs = compiled_examples();
    let last = exs.len().saturating_sub(1);
    let sample: Vec<Built> = exs
        .into_iter()
        .enumerate()
        .filter(|(i, _)| *i == 0 || *i == last || *i % 8 == 0)
        .map(|(_, b)| b)
        .collect();
    for b in &sample {
        let c = wf::check(&b.module).expect("checked");
        let q1 = sim_invert::invert(&c, Target::Main, &b.name).expect("invert-sim");
        let q2 = sim_invert::invert(&c, Target::Main, &b.name).expect("invert-sim");
        assert_eq!(q1.query, q2.query, "{}", b.name);
    }
    let (count, _) = check_backend_sim_queries(&sample);
    assert_eq!(count, sample.len());
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn invert_simulation_certificates_on_every_procedure() {
    let (certs, looped) = invert_certificates();
    let n = prove_all("invert-sim", &certs, &|_, _| String::new());
    println!("invert-sim: {looped} of the {n} have a loop or recursion (slice 1 refuses them)");
    assert_eq!(n, EXAMPLE_PROCEDURES + LIFTED_FUNCTIONS);
    assert_eq!(looped, EXAMPLE_LOOPS + LIFTED_LOOPS);
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn backend_simulation_certificates_on_every_compiled_program() {
    let all = compiled();
    let (certs, looped) = backend_certificates(&all);
    let check = |c: &Certificate, _: &[(String, Val)]| confirm(&all, &c.name);
    let n = prove_all("backend-sim", &certs, &check);
    println!("backend-sim: {looped} of the {n} have a loop or recursion (slice 1 refuses them)");
    assert_eq!(n, EXAMPLE_PROCEDURES + LIFTED_FUNCTIONS);
    assert_eq!(looped, EXAMPLE_LOOPS + LIFTED_LOOPS);
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn backend_back_simulation_certificates_on_every_compiled_program() {
    let all = compiled();
    let (certs, looped) = backend_back_certificates(&all);
    let check = |c: &Certificate, _: &[(String, Val)]| confirm(&all, &c.name);
    let n = prove_all("backend-back-sim", &certs, &check);
    println!("backend-back-sim: {looped} of the {n} have a loop or recursion");
    assert_eq!(n, EXAMPLE_PROCEDURES + LIFTED_FUNCTIONS);
    assert_eq!(looped, EXAMPLE_LOOPS + LIFTED_LOOPS);
}

/// The compiled program `name`.
fn program<'a>(all: &'a [Built], name: &str) -> &'a Built {
    all.iter().find(|b| b.name == name).expect(name)
}

/// `cert` is refuted.
fn refuted(cert: &Certificate) -> Vec<(String, Val)> {
    match cert::prove(&z3(), cert).expect("decided").outcome {
        Outcome::Refuted(cex) => cex.to_vec(),
        other => panic!("{}: a wrong relation is not refuted: {other:?}", cert.name),
    }
}

/// Wrong backend relations on real programs are refuted: two variables'
/// homes swapped (`sum_loop.rc`), the starts of a loop's top and a return
/// part swapped (`nested_loops.rc`), a recursive procedure's exit one
/// instruction early (`fibonacci.rc`).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn wrong_backend_relations_are_refuted() {
    let all = compiled();
    let b = program(&all, "sum_loop.rc main");
    let rel = Relation::of(&b.module, &b.compiled).expect("relation");
    let mut homes = rel.clone();
    homes.homes.swap(0, 2);
    let b1 = program(&all, "nested_loops.rc main");
    let mut cuts = Relation::of(&b1.module, &b1.compiled).expect("relation");
    let main = &mut cuts.codes[0];
    let top = main
        .proc
        .blocks
        .iter()
        .position(|x| matches!(&x.head, Link::Fork(f) if f.region == Region::Loop))
        .expect("a loop top");
    let Link::Fork(f) = &main.proc.blocks[top].head else {
        unreachable!("a fork head");
    };
    let again = f.labels[1];
    let back = main
        .proc
        .blocks
        .iter()
        .position(|x| matches!(&x.tail, Link::Jump(l, _) if *l == again))
        .expect("the loop's return part");
    main.starts.swap(top, back);
    let b2 = program(&all, "fibonacci.rc main");
    let mut exit = Relation::of(&b2.module, &b2.compiled).expect("relation");
    exit.codes[1].exit -= 1;
    for (what, p, rel) in [
        ("homes swapped", &b.compiled, homes),
        ("a loop top and a return part swapped", &b1.compiled, cuts),
        ("fib's exit one early", &b2.compiled, exit),
    ] {
        let cert = backend_with(p, &rel, what).expect("built");
        let cex = refuted(&cert);
        println!("near miss refuted: {what}: {} inputs", cex.len());
    }
}

/// `p` with `main`'s stack pointer moved `up` words further than the
/// backend's stack start, between `main`'s first and last instruction
/// (review mutant R1): the program still computes, but every call starts
/// near the stack's top.
fn moved_stack(p: &recant_backend::Compiled, up: u16) -> recant_backend::Compiled {
    let mut asm = String::new();
    for line in p.asm.lines() {
        if line.starts_with(&format!("{}:", recant_backend::Target::Main.exit())) {
            asm += &format!("    ADDI r30, -{up}\n");
        }
        asm += line;
        asm += "\n";
        if line == "; main (main)" {
            asm += &format!("    ADDI r30, {up}\n");
        }
    }
    let program = recant_emu::asm::assemble(&asm).expect("assembles");
    recant_backend::Compiled {
        asm,
        program,
        layout: p.layout,
        steps: p.steps.clone(),
        flows: p.flows.clone(),
        blocks: p.blocks.clone(),
        zero: p.zero.clone(),
        zeros: p.zeros.clone(),
        cancels: p.cancels.clone(),
        bits: p.bits.clone(),
        facts: p.facts.clone(),
        expr_facts: p.expr_facts.clone(),
        unmasked: p.unmasked.clone(),
        called: p.called.clone(),
    }
}

/// A program whose `main` starts the stack near its top is refuted, not
/// excused by the full stack: `fibonacci.rc main` with r30 moved 4095
/// words up. The emulator confirms that it stops with `TMem`.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_main_that_starts_the_stack_near_its_top_is_refuted() {
    let all = compiled();
    let b = program(&all, "fibonacci.rc main");
    let c = wf::check(&b.module).expect("checked");
    let up = (recant_backend::regs::DATA_WORDS - 1) as u16;
    let wrong = moved_stack(&b.compiled, up);
    // the structural check refuses it (its flow: `main`'s stack start);
    // the word-by-word certificate is refuted too
    let why = backend(&c, &wrong, "stack moved up").expect_err("structurally refused");
    println!("structural check refuses the stack moved up: {why:?}");
    let cert = backend_words(&c, &wrong, "fibonacci.rc main, the stack moved up").expect("built");
    let cex = refuted(&cert);
    let start = &b.starts[0];
    let emu = wrong.run(wrong.load(start, EmuDir::Forward), LIMIT);
    println!(
        "near miss refuted: main's stack moved up: {} inputs; recant-emu from {start:?}: {emu:x?}",
        cex.len()
    );
    assert!(
        matches!(emu, Emu::Trap(recant_emu::machine::Trap::TMem, _)),
        "{emu:?}"
    );
}

/// `p` with the procedure `leaf`, which makes no call, saving its link on
/// the stack anyway, as a procedure that calls does (review mutant M4): the
/// program still computes, but a leaf then takes a stack word.
fn leaf_saves_link(
    p: &recant_backend::Compiled,
    leaf: recant_backend::Target,
) -> recant_backend::Compiled {
    let (entry, exit) = (leaf.entry(), leaf.exit());
    let mut asm = String::new();
    for line in p.asm.lines() {
        if line.trim() == format!("ADDI r31, {exit} - {entry}") {
            asm += "    EXCH r31, [r30]\n    ADDI r30, -1\n";
        }
        asm += line;
        asm += "\n";
        if line == format!("{entry}: SWAPBR r31") {
            asm += "    ADDI r30, 1\n    EXCH r31, [r30]\n";
        }
    }
    assert_ne!(
        asm,
        format!("{}\n", p.asm.trim_end()),
        "the leaf is in the program"
    );
    let program = recant_emu::asm::assemble(&asm).expect("assembles");
    recant_backend::Compiled {
        asm,
        program,
        layout: p.layout,
        steps: p.steps.clone(),
        flows: p.flows.clone(),
        blocks: p.blocks.clone(),
        zero: p.zero.clone(),
        zeros: p.zeros.clone(),
        cancels: p.cancels.clone(),
        bits: p.bits.clone(),
        facts: p.facts.clone(),
        expr_facts: p.expr_facts.clone(),
        unmasked: p.unmasked.clone(),
        called: p.called.clone(),
    }
}

/// A procedure that makes no call may not fill the stack: `sum_loop.rc
/// main` with its callee `add` saving a link is refuted, though it
/// computes the same (recant-emu agrees on the run line).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_leaf_that_takes_a_stack_word_is_refuted() {
    let all = compiled();
    let b = program(&all, "sum_loop.rc main");
    let c = wf::check(&b.module).expect("checked");
    let rel = Relation::of(&b.module, &b.compiled).expect("relation");
    let leaf = rel
        .codes
        .iter()
        .find(|x| x.entry.is_some() && x.sites.is_empty())
        .expect("a leaf")
        .target;
    let wrong = leaf_saves_link(&b.compiled, leaf);
    // the structural check refuses it (the leaf's entry is not `entry`);
    // the word-by-word certificate is refuted too
    let why = backend(&c, &wrong, "a leaf saves its link").expect_err("structurally refused");
    println!("structural check refuses a leaf that saves its link: {why:?}");
    let cert = backend_words(&c, &wrong, "sum_loop.rc main, a leaf saves its link").expect("built");
    let cex = refuted(&cert);
    let start = &b.starts[0];
    let emu = wrong.run(wrong.load(start, EmuDir::Forward), LIMIT);
    println!(
        "near miss refuted: a leaf saves its link: {} inputs; recant-emu from {start:?}: {emu:x?}",
        cex.len()
    );
}

/// `p` with every label mapped to itself.
fn same_labels(p: &Proc) -> HashMap<Label, Label> {
    p.blocks
        .iter()
        .flat_map(|b| b.head.labels())
        .map(|l| (*l, *l))
        .collect()
}

/// The procedure of example `file` named `name`, its module, and its
/// first run line's start and fuel and budget.
fn example(file: &str, name: &str) -> (Module, Proc, Vec<u32>, (u32, u32)) {
    let ex = examples().into_iter().find(|e| e.file == file).expect(file);
    let p = std::iter::once(&ex.module.main)
        .chain(&ex.module.procs)
        .find(|p| p.name == name)
        .expect(name)
        .clone();
    let r = &ex.runs[0];
    (ex.module.clone(), p, r.start.clone(), (r.fuel, r.budget))
}

/// The certificate of `p` against the wrong inverse `q` is refuted, and
/// the interpreter confirms that `q` does not undo `p`: run as `main` of
/// `m`, `p` from `start` ends, and `q` from its end does not give `start`
/// back.
fn wrong_inverse(m: &Module, p: &Proc, q: &Proc, start: &[u32], (fuel, budget): (u32, u32)) {
    let mirror = Mirror {
        forward: p,
        inverse: q,
        labels: same_labels(p),
        machine: false,
    };
    let cert =
        sim_invert::mirror(&mirror, &format!("{} against a wrong inverse", p.name)).expect("built");
    let cex = refuted(&cert);
    let mut fwd = m.clone();
    fwd.main = p.clone();
    let mut inv = m.clone();
    inv.main = q.clone();
    let (cf, ci) = (
        wf::check(&fwd).expect("checked"),
        wf::check(&inv).expect("checked"),
    );
    let end = run(&cf, Dir::Forward, fuel, budget, start).expect("the forward run ends");
    // the claim's fuel and budget: the forward run's
    let back = run(&ci, Dir::Forward, fuel, budget, &end);
    println!(
        "wrong inverse of {} refuted ({} inputs); the interpreter: {start:?} -> {end:?} -> {back:?}",
        p.name,
        cex.len()
    );
    assert_ne!(
        back,
        Ok(start.to_vec()),
        "the wrong inverse undoes {}",
        p.name
    );
}

/// Wrong inverses of real procedures are refuted: the loop body's `+=`
/// not inverted (`sum_loop.rc`), and the recursive call not inverted, so a
/// call would be matched with a call (`fibonacci.rc`); the interpreter
/// confirms both. And a wrong label map, the two loops of
/// `nested_loops.rc` swapped, is refused as not a mirror.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn wrong_mirrors_are_refuted() {
    let (m, p, start, fb) = example("sum_loop.rc", "main");
    let mut q = invert::proc(&p);
    let looped = |l: &Link| matches!(l, Link::Fork(f) if f.region == Region::Loop);
    let body = q
        .blocks
        .iter_mut()
        .map(Arc::make_mut)
        .find(|b| looped(&b.head) && looped(&b.tail))
        .expect("the loop's block");
    for i in &mut body.body {
        if let Instr::Update { op, .. } = i {
            *op = UpdateOp::Add;
        }
    }
    wrong_inverse(&m, &p, &q, &start, fb);

    let (m, p, start, fb) = example("fibonacci.rc", "fib");
    let mut q = invert::proc(&p);
    for i in q
        .blocks
        .iter_mut()
        .map(Arc::make_mut)
        .flat_map(|b| &mut b.body)
    {
        if let Instr::Call { dir, .. } = i {
            *dir = Dir::Forward;
        }
    }
    wrong_inverse(&m, &p, &q, &start, fb);

    let (_, p, _, _) = example("nested_loops.rc", "main");
    let q = invert::proc(&p);
    let tops: Vec<[Label; 2]> = p
        .blocks
        .iter()
        .filter_map(|b| match &b.head {
            Link::Fork(f) if f.region == Region::Loop => Some(f.labels),
            _ => None,
        })
        .collect();
    assert_eq!(tops.len(), 2, "two loops");
    let mut labels = same_labels(&p);
    for (a, b) in tops[0].iter().zip(&tops[1]) {
        labels.insert(*a, *b);
        labels.insert(*b, *a);
    }
    let mirror = Mirror {
        forward: &p,
        inverse: &q,
        labels,
        machine: false,
    };
    let e = sim_invert::mirror(&mirror, "nested loops, the loops swapped")
        .expect_err("the loops swapped are not a mirror");
    println!("near miss refused: the loops swapped: {e}");
}
