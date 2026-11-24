//! Nonzero-difference branch conditions (#769): the backend computes an
//! `X` of `!(a == b)` (no zero side) as `a ^ b`, and the structural check
//! takes it as a third candidate of a condition `a == b` (negated) or
//! `!(a == b)`, `CondForm::XorDiff`. The flow check requires a jump's
//! tail and every landing's head to agree on register, polarity and form.
//!
//! Tier 1: an `if` on either form, inverted through `uncall`, a loop entry
//! on a small and a high-half literal, an `until a == b` exit (`XorDiff`,
//! negated, since #770 defers the loop's return part so the exit falls
//! through), a memory module, park and wake, and spilled layouts (`Mode::Uncompute`,
//! `Mode::Keep`) pass `backend-struct` and `backend-flow`, with the facts'
//! polarity and form as the condition says; mismatched flow facts (`Bool`
//! tail vs `XorDiff` landing), swapped branch cases, and forged `a + b`
//! and `a ^ (b ^ 1)` code are refused by name. Tier 3: Z3 proves the
//! whole-run and simulation certificates (forward, inverse and backward
//! form; whole-run for loop-free ones) of each, false entry assertions
//! (`SAssert`: a `fi !(y == a)` and a `from i == 5`) included.

use crate::support::{prove, z3};
use recant_backend::exec::Outcome as Run;
use recant_backend::rules::Inst;
use recant_backend::{At, Compiled, Target, compile_mem};
use recant_emu::machine::Dir as EmuDir;
use recant_mir::ir::{BinOp, Expr, Link, Module};
use recant_mir::lower::lower;
use recant_mir::wf;
use recant_smt::backend_cert::{backend, backend_back};
use recant_smt::backend_flow::{CondForm, Facts, check as flow_check};
use recant_smt::backend_rules::words;
use recant_smt::backend_struct::{Report, check};
use recant_smt::cert::Outcome;
use recant_smt::sim_backend;

const IF_NE: &str = "a b y\nprocedure main\n  if !(a == b) then y += 1 else y += 2 fi !(a == b)\n";
const IF_EQ: &str = "a b y\nprocedure main\n  if a == b then y += 1 else y += 2 fi a == b\n";

fn loop_src(from: &str, until: &str) -> String {
    format!(
        "i n s\nprocedure main\n  from {from} do\n    i += 1;\n    s += i\n  loop\n    skip\n  until {until}\n"
    )
}

fn padded(cond: &str) -> String {
    let pad: Vec<String> = (0..30).map(|i| format!("w{i}")).collect();
    format!(
        "{} a b y\nprocedure main\n  if {cond} then y += 1 else y += 2 fi {cond}\n",
        pad.join(" ")
    )
}

const KEEP: &str = "((0 - (a & b)) & ((b ^ ((a < b) * (a ^ b))) & ((b ^ ((a == b) * (0 ^ b))) & ((((a < b) * (a + 3)) ^ 1) & ((a + 1) & ((b + 2) & ((a ^ 3) & (b ^ 4))))))))";

/// Each program: label, source, memory words, and whether a fact is
/// `XorDiff`.
fn programs() -> Vec<(&'static str, String, u32, bool)> {
    let inv = |s: &str| s.replace("procedure main", "procedure f") + "procedure main\n  uncall f\n";
    vec![
        ("if !(a == b)", IF_NE.to_string(), 0, true),
        ("if a == b", IF_EQ.to_string(), 0, true),
        ("uncall if a == b", inv(IF_EQ), 0, true),
        (
            "if with sassert",
            "a b y\nprocedure main\n  if a == b then y += 1 else y += 2 fi !(y == a)\n".to_string(),
            0,
            true,
        ),
        ("from i == 5", loop_src("i == 5", "i == n"), 0, true),
        ("from i == 0x12345678", loop_src("i == 305419896", "i == n"), 0, true),
        ("until i == n", loop_src("i == 0", "i == n"), 0, true),
        (
            "memory",
            "a b y\nprocedure main\n  if !(a == b) then y ^= m[0] else y ^= m[1] fi !(a == b)\n"
                .to_string(),
            2,
            true,
        ),
        (
            "park",
            "a b y c\nprocedure main\n  parkz c;\n  if !(a == b) then y += 1 else y += 2 fi !(a == b);\n  wakez c\n"
                .to_string(),
            0,
            true,
        ),
        ("spilled", padded("!(a == b)"), 0, true),
        ("spilled keep", padded(&format!("!({KEEP} == b)")), 0, true),
    ]
}

fn module(src: &str) -> Module {
    lower(&recant_syntax::parse(src).expect("parses")).unwrap_or_else(|e| panic!("{e:?}\n{src}"))
}

fn compiled(m: &Module, msize: u32) -> Compiled {
    compile_mem(&wf::check(m).expect("well formed"), msize).expect("compiles")
}

fn passes(m: &Module, p: &Compiled, label: &str) -> Report {
    let c = wf::check(m).expect("well formed");
    let r = check(&c, p).unwrap_or_else(|e| panic!("{label}: {e}\n{}", p.asm));
    flow_check(m, p, &r.targets, &r.facts).unwrap_or_else(|e| panic!("{label} flow: {e}"));
    r
}

/// The `XorDiff` facts of `r` as `(code, block, tail, negated)`, each
/// checked against its fork's condition: negated for `a == b`, not for
/// `!(a == b)`.
fn xor_facts(m: &Module, r: &Report) -> Vec<(String, usize, bool, bool)> {
    let mut out = Vec::new();
    for t in &r.targets {
        let code = t.code(m).expect("a code");
        let blocks = &code.blocks;
        let fork = |k: usize, tail: bool| -> Option<&Expr> {
            let own = if tail {
                &blocks[k].tail
            } else {
                &blocks[k].head
            };
            if let Link::Fork(f) = own {
                return Some(&f.cond);
            }
            let l = own.labels().first().copied()?;
            blocks
                .iter()
                .find_map(|b| match if tail { &b.head } else { &b.tail } {
                    Link::Fork(f) if f.labels.contains(&l) => Some(&f.cond),
                    _ => None,
                })
        };
        for k in 0..blocks.len() {
            let f = &r.facts[&(t.prefix(), k)];
            for (tail, side) in [(false, f.head), (true, f.tail)] {
                let Some((_, neg, CondForm::XorDiff)) = side else {
                    continue;
                };
                let cond = fork(k, tail).expect("a fork");
                let eq = matches!(cond, Expr::Bin(BinOp::Eq, ..));
                let ne =
                    matches!(cond, Expr::Not(e) if matches!(e.as_ref(), Expr::Bin(BinOp::Eq, ..)));
                assert!(eq || ne, "block {k}: {cond:?}");
                assert_eq!(neg, eq, "block {k}: the polarity of {cond:?}");
                out.push((t.prefix(), k, tail, neg));
            }
        }
    }
    out
}

#[test]
fn nonzero_difference_branches_pass_with_xor_diff_facts() {
    for (label, src, msize, xor) in programs() {
        let m = module(&src);
        let p = compiled(&m, msize);
        let r = passes(&m, &p, label);
        let facts = xor_facts(&m, &r);
        assert_eq!(!facts.is_empty(), xor, "{label}: {facts:?}\n{}", p.asm);
        if label.starts_with("until") {
            // the exit's tail branches on `i ^ n`: `X` is `!(i == n)` (#770)
            assert!(
                facts.iter().any(|&(_, _, tail, neg)| tail && neg),
                "{label}: {facts:?}\n{}",
                p.asm
            );
        }
    }
}

/// Main's facts with `edit` applied to block `k`'s tail (or head).
fn edited(
    facts: &Facts,
    k: usize,
    tail: bool,
    edit: impl Fn(&mut (recant_emu::isa::Reg, bool, CondForm)),
) -> Facts {
    let mut f = facts.clone();
    let b = f.get_mut(&("main".to_string(), k)).expect("facts");
    let side = if tail { &mut b.tail } else { &mut b.head };
    edit(side.as_mut().expect("a condition step"));
    f
}

#[test]
fn a_form_mismatch_and_swapped_cases_are_refused_by_the_flow_check() {
    for (label, src) in [("if !(a == b)", IF_NE), ("if a == b", IF_EQ)] {
        let m = module(src);
        let p = compiled(&m, 0);
        let r = passes(&m, &p, label);
        let tails: Vec<_> = xor_facts(&m, &r).into_iter().filter(|f| f.2).collect();
        assert!(!tails.is_empty(), "{label}");
        for (_, k, _, _) in tails {
            // mutant 1: the tail computes `a ^ b`, its landings clear the
            // condition itself (`Bool`)
            let bool_tail = edited(&r.facts, k, true, |s| s.2 = CondForm::Bool);
            let err = flow_check(&m, &p, &r.targets, &bool_tail).expect_err("a form mismatch");
            assert!(err.contains("clears another condition"), "{label}: {err}");
            // mutant 3: the cases swapped (tail and every landing negated
            // together, so the facts agree) land on the other label
            let mut swapped = r.facts.clone();
            for ((code, _), f) in swapped.iter_mut() {
                if code != "main" {
                    continue;
                }
                for side in [&mut f.head, &mut f.tail] {
                    if let Some((_, neg, CondForm::XorDiff)) = side {
                        *neg = !*neg;
                    }
                }
            }
            let err = flow_check(&m, &p, &r.targets, &swapped).expect_err("swapped cases");
            assert!(err.contains("land"), "{label}: {err}");
        }
    }
}

/// `p` with its first tail step's `XOR c, r` of `b`'s register replaced by
/// `rule c, r` (a one-word rule), its words written in place.
fn forge_tail(p: &Compiled, rule: &'static str) -> Compiled {
    let mut q = p.clone();
    let cond = q.layout.cond();
    let s = q
        .steps
        .iter_mut()
        .find(|s| s.at == At::Tail && s.insts.len() >= 2)
        .expect("a tail step");
    let start = q.program.labels[&Target::Main.step(s.block, At::Tail)];
    let mut pc = start;
    let mut done = false;
    for (j, i) in s.insts.iter_mut().enumerate() {
        let n = words(i).expect("words").len() as u32;
        if !done && j == 1 && i.rule == "xor" && i.regs[0] == cond {
            let forged = Inst::of(rule, i.regs.clone(), 0);
            let w = words(&forged).expect("words");
            assert_eq!(w.len() as u32, n, "one word");
            q.program.machine.prog[pc as usize] = w[0];
            *i = forged;
            done = true;
        }
        pc += n;
    }
    assert!(done, "no second XOR into {cond}:\n{}", p.asm);
    q
}

#[test]
fn forged_difference_code_is_refused_by_the_structural_check() {
    let m = module(IF_NE);
    let c = wf::check(&m).expect("well formed");
    let p = compiled(&m, 0);
    // mutant 2: the tail computes `a + b`
    let err = check(&c, &forge_tail(&p, "add")).expect_err("a forged a + b");
    assert!(err.contains("do not compute the condition"), "{err}");
    // and `a ^ (b ^ 1)`: another module's program, of the same layout
    let other = compiled(&module(&IF_NE.replace("!(a == b)", "!(a == (b ^ 1))")), 0);
    let err = check(&c, &other).expect_err("a forged a ^ (b ^ 1)");
    assert!(err.contains("do not compute the condition"), "{err}");
    // the program's own code passes
    check(&c, &p).expect("its own code");
}

#[test]
fn a_false_entry_assertion_stops_with_sassert() {
    let src = loop_src("i == 5", "i == n");
    let m = module(&src);
    let p = compiled(&m, 0);
    passes(&m, &p, "from i == 5");
    let out = p.run(p.load(&[3, 9, 0], EmuDir::Forward), 10_000);
    assert!(matches!(out, Run::Assert(_)), "{out:?}");
    let out = p.run(p.load(&[5, 9, 0], EmuDir::Forward), 10_000);
    assert_eq!(out, Run::Done(vec![9, 9, 6 + 7 + 8 + 9]));
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn nonzero_difference_branches_prove_their_certificates() {
    let z3 = z3();
    for (label, src, msize, _) in programs() {
        let m = module(&src);
        let c = wf::check(&m).expect("well formed");
        let p = compiled(&m, msize);
        let mut certs = vec![
            sim_backend::backend(&c, &p, label).expect("backend-sim"),
            sim_backend::backend_back(&c, &p, label).expect("backend-back-sim"),
            sim_backend::backend_backward(&c, &p, label).expect("backend-backward"),
        ];
        // the whole-run certificates are of loop-free programs
        if !src.contains("from ") {
            certs.push(backend(&c, &p, label).expect("backend"));
            certs.push(backend_back(&p, label).expect("backend-back"));
        }
        for cert in certs {
            let v = prove(&z3, &cert).expect("z3");
            println!(
                "{label}: {:?} {:?} rlimit {} in {:.2}s",
                cert.claim, v.outcome, v.rlimit, v.secs
            );
            assert_eq!(v.outcome, Outcome::Proved, "{label} {:?}", cert.claim);
        }
    }
}
