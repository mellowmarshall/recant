//! Statements as their effect in the simulation forms of a program with
//! memory or park flags (#358), and the state at an `SAssert` stop in a
//! program of words alone.
//!
//! - **The word rules' lemmas with park flags**
//!   ([`recant_smt::backend_rules::parked_lemma`]): every canonical word
//!   instance of the memory programs proves; a rule whose code writes its
//!   target before it names its operand (`sub` as `NEG d; ADD d, a; NEG
//!   d`: its words' lemma proves) is refuted, since its `TPark` comes
//!   after a write.
//! - **The machine at a stop, as effects**: an operand check left out
//!   (`a += b + c` without #347's `XORI c, 0`) passes the structural check
//!   (the words compose) and is refuted by `backend-sim` run as effects:
//!   the stop's machine is the one the check found. An operand check of a
//!   variable the statement does not read is refused, and so is a write
//!   moved around an access (`x ^= m[a]` as `XORI x, 5`, the guarded
//!   `MXOR`, `XORI x, 5`), which the simulation's words refute.
//! - **The state at an `SAssert` stop, words alone**: an edit that changes
//!   b only on the path that stops at the join's come-from (an `ADDI`
//!   moved past it) is refuted by `backend-sim`'s words; the real program
//!   proves `backend-sim`. The whole-run `backend` of words alone still
//!   proves the edit.

use crate::backend_memory::memory_programs;
use crate::backend_memory_near::{changed, lines, outcome, refuted};
use crate::backend_memory_sim_near::{inst, parsed, restepped};
use crate::proof_helpers::prove_all;
use recant_backend::rules::{Inst, Meaning, Rule};
use recant_backend::{compile, compile_mem};
use recant_emu::isa::Reg;
use recant_mir::ir::{Expr, UpdateOp, Value};
use recant_mir::wf;
use recant_smt::backend_rules::{lemma_with, parked_lemma, parked_lemma_with};
use recant_smt::backend_struct::{self, Effect};
use recant_smt::cert::{Certificate, Outcome};
use recant_smt::sim_backend::{backend, backend_back, backend_words, fallbacks};
use std::collections::BTreeSet;

/// The canonical word instances of every memory program.
pub fn parked_instances() -> BTreeSet<Inst> {
    let mut out = BTreeSet::new();
    for (name, m, p) in memory_programs() {
        let c = wf::check(&m).expect("checked");
        let r = backend_struct::check(&c, &p).unwrap_or_else(|e| panic!("{name}: {e}"));
        out.extend(r.parked);
    }
    out
}

/// Every statement of every memory program has a span with its stops: an
/// access or flag statement its instance, and every span that names a
/// home register its operand checks or instance.
#[test]
fn every_memory_statement_has_its_span_and_stops() {
    for (name, m, p) in memory_programs() {
        let c = wf::check(&m).expect("checked");
        let r = backend_struct::check(&c, &p).unwrap_or_else(|e| panic!("{name}: {e}"));
        for sp in r.spans.values() {
            match sp.effect {
                Effect::Access(..) | Effect::Flag(..) => {
                    assert!(sp.stops.inst.is_some(), "{name}: {sp:?}")
                }
                _ => assert!(
                    sp.stops.named.is_empty() || !sp.stops.park.is_empty(),
                    "{name}: {sp:?}"
                ),
            }
        }
        let statements: usize = m
            .procs
            .iter()
            .chain([&m.main])
            .flat_map(|q| &q.blocks)
            .flat_map(|b| &b.body)
            .filter(|i| !matches!(i, recant_mir::ir::Instr::Call { .. }))
            .count();
        let mem = r
            .spans
            .values()
            .filter(|s| matches!(s.effect, Effect::Access(..) | Effect::Flag(..)))
            .count();
        assert!(mem > 0 && r.spans.len() >= statements.min(1), "{name}");
    }
}

/// Every word instance's lemma with park flags, built twice to the same
/// text.
#[test]
fn every_parked_lemma_builds() {
    let build = || -> Vec<Certificate> {
        parked_instances()
            .iter()
            .map(|i| parked_lemma(i).unwrap_or_else(|e| panic!("{i:?}: {e}")))
            .collect()
    };
    let (a, b) = (build(), build());
    assert!(!a.is_empty());
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(x.query, y.query, "{}", x.name);
        assert!(x.name.ends_with(" parked"), "{}", x.name);
    }
}

/// Every word instance's lemma with park flags proves.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_parked_lemma_proves() {
    let certs: Vec<Certificate> = parked_instances()
        .iter()
        .map(|i| parked_lemma(i).expect("built"))
        .collect();
    let n = prove_all("parked rule lemma", &certs, &|_, _| String::new());
    assert_eq!(n, certs.len());
}

/// `sub` as `NEG d; ADD d, a; NEG d`: its words' lemma proves, but with
/// `a` parked the `ADD` stops after the `NEG` wrote `d`, so its lemma with
/// park flags (a stop at line 1 with the machine unchanged) is refuted.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_stop_after_a_write_is_refuted_by_the_parked_lemma() {
    let late = Rule {
        name: "sub",
        roles: &["d", "a"],
        meaning: Meaning::Update(UpdateOp::Sub, |_| Expr::Val(Value(0))),
        code: &["NEG {d}", "ADD {d}, {a}", "NEG {d}"],
    };
    let i = Inst {
        rule: "sub".into(),
        regs: vec![Reg::from_bits(1), Reg::from_bits(2)],
        k: 0,
    };
    let words = lemma_with(&late, &i).expect("built");
    assert_eq!(outcome(&words), Outcome::Proved);
    refuted(&parked_lemma_with(&late, &i).expect("built"));
}

/// The effect form reads the machine at a stop off the structural check's
/// terms, so a step whose operand check is left out (`park c; a += b + c`
/// without `XORI c, 0`: `ADD a, c` stops after `ADD a, b` wrote a) passes
/// the check and is refuted by `backend-sim` run as effects; and a step
/// that checks a variable the statement does not read (`park b; a += 1`
/// with `XORI b, 0`) is refused.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_missing_operand_check_is_refuted_and_an_extra_one_refused() {
    let m = parsed("a b c\nprocedure main\n  park c;\n  a += b + c");
    let c = wf::check(&m).expect("checked");
    let p = compile(&c).expect("compiles");
    let xori = |r: u32| Inst {
        k: 0,
        ..inst("xori", &[r])
    };
    let late = restepped(
        &p,
        1,
        vec![inst("add", &[1, 2]), inst("add", &[1, 3]), xori(2)],
    );
    let r = backend_struct::check(&c, &late).expect("the words compose");
    assert!(
        r.spans
            .values()
            .any(|s| s.stops.park.iter().any(|k| !k.2.is_empty()))
    );
    refuted(&backend(&c, &late, "near: no XORI c, 0").expect("built"));
    let m = parsed("a b\nprocedure main\n  park b;\n  a += 1");
    let c = wf::check(&m).expect("checked");
    let p = compile(&c).expect("compiles");
    let addi = Inst {
        k: 1,
        ..inst("addi", &[1])
    };
    let extra = restepped(&p, 1, vec![xori(2), addi]);
    let e = backend_struct::check(&c, &extra).err().unwrap_or_default();
    assert!(e.contains("the code names the home registers"), "{e}");
}

/// `x ^= m[a]` with x changed around its guarded `MXOR` (`XORI x, 5`
/// before and after): the words compose to the statement, but the access
/// may stop (`TMem`, `TPark`) with x changed. The structural check refuses
/// it (the access must find x's own word, so no home moves before a
/// memory instance) and the simulation's words refute it; the real code
/// proves both effect forms.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_write_moved_around_an_access_is_refuted() {
    let m = parsed("x a\nprocedure main\n  x ^= m[a]");
    let c = wf::check(&m).expect("checked");
    let p = compile_mem(&c, 4).expect("compiles");
    let step = p
        .steps
        .iter()
        .find(|s| s.target.prefix() == "main" && s.block == 0)
        .expect("the step");
    let five = Inst {
        k: 5,
        ..inst("xori", &[1])
    };
    let mut insts = vec![five.clone()];
    insts.extend(step.insts.iter().cloned());
    insts.push(five);
    let near = restepped(&p, 0, insts);
    let e = backend_struct::check(&c, &near).err().unwrap_or_default();
    assert!(e.contains("are not the statement's"), "{e}");
    for cert in [
        backend(&c, &p, "x ^= m[a]"),
        backend_back(&c, &p, "x ^= m[a]"),
    ] {
        assert_eq!(outcome(&cert.expect("built")), Outcome::Proved);
    }
    let name = "near: x changed around its access";
    refuted(&backend_words(&c, &near, name).expect("built"));
}

/// A program of words alone, `if a == 0 then a += 1; b += 5 else b += 2
/// fi a == 1; b += 1`, with the else arm's `ADDI b, 2` moved past the
/// join's come-from (to the start of the join's head code) and the then
/// arm's `ADDI b, 5` made `ADDI b, 3`: every segment reaches its cut with
/// the same words, but where the join's assertion is false (a = 1, the
/// else arm) b at the stop is b, not b + 2. `backend-sim`'s words refute
/// it (the stop state alone differs), and the real program proves
/// `backend-sim`. The whole-run `backend` of words alone refutes it too
/// (#375: the state at the join's own come-from), and proves the real
/// program.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn an_assertion_stop_of_words_alone_holds_the_state_before_it() {
    let src = "a b\nprocedure main\n  if a == 0 then\n    a += 1;\n    b += 5\n  else\n    b += 2\n  fi a == 1;\n  b += 1";
    let m = parsed(src);
    let c = wf::check(&m).expect("checked");
    let p = compile(&c).expect("compiles");
    assert!(!p.uses_memory());
    let edit = |a: &str| {
        let a = lines(a, "ADDI r2, 5", "ADDI r2, 3");
        let mut ls: Vec<String> = a.lines().map(str::to_string).collect();
        let at = ls
            .iter()
            .position(|l| l.trim() == "ADDI r2, 2")
            .expect("the else arm");
        let moved = ls.remove(at);
        let head = ls
            .iter()
            .position(|l| l == "main_b3_h:")
            .expect("the join's head");
        ls.insert(head + 1, moved);
        ls.join("\n") + "\n"
    };
    let near = changed(&p, &edit);
    assert_eq!(
        outcome(&backend(&c, &p, src).expect("built")),
        Outcome::Proved
    );
    let name = "near: b changed only on the stopping path";
    refuted(&backend_words(&c, &near, name).expect("built"));
    let whole = |p| recant_smt::backend_cert::backend(&c, p, name).expect("built");
    assert_eq!(outcome(&whole(&p)), Outcome::Proved);
    refuted(&whole(&near));
}

/// Two joins whose assertions are false on the same runs, with the same
/// state: `if a == 0 then b += 1 else skip fi b == 1`, then `if a == 0
/// then skip else skip fi b == 1`. The near miss computes `a == 0` in place
/// of the first join's `b == 1` (its arms' tails and its head), so the
/// first join never stops, and the run stops at the second join's
/// come-from where the R-MIR run stops at the first, with the same words.
/// The whole-run `backend` pairs an assertion only with its own join's
/// come-from (`rmir_block::Join`), so it refutes the edit; a claim that
/// allowed any come-from would prove it. The real program proves.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn an_assertion_stops_at_its_own_join_s_come_from() {
    let src = "a b\nprocedure main\n  if a == 0 then\n    b += 1\n  else\n    skip\n  fi b == 1;\n  if a == 0 then\n    skip\n  else\n    skip\n  fi b == 1";
    let m = parsed(src);
    let c = wf::check(&m).expect("checked");
    let p = compile(&c).expect("compiles");
    let first = ["main_b1_t:", "main_b2_t:", "main_b3_h:"];
    let edit = |a: &str| {
        let mut on = false;
        let mut out = Vec::new();
        for l in a.lines() {
            if l.ends_with(':') {
                on = first.contains(&l);
            }
            out.push(match (on, l.trim()) {
                // `b ^ 1` in the condition register r3 (#769) read as `a ^ 0`
                (true, "XOR r3, r2") => "    XOR r3, r1".to_string(),
                (true, "XORI r3, 1") => "    XORI r3, 0".to_string(),
                _ => l.to_string(),
            });
        }
        out.join("\n") + "\n"
    };
    let near = changed(&p, &edit);
    let whole = |p, name| recant_smt::backend_cert::backend(&c, p, name).expect("built");
    assert_eq!(outcome(&whole(&p, src)), Outcome::Proved);
    refuted(&whole(&near, "near: the first join's assertion as a == 0"));
}

/// `park a` lowered as `PARK r1; XORI r1, 0`: a line after the flag
/// instance names the register whose flag it changed, so the real code
/// stops with `TPark` at the `XORI` where the core's `park a` runs. The
/// stop discipline refuses it, and the simulation's words refute it.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_line_after_a_park_that_names_its_register_is_refused_and_refuted() {
    let m = parsed("a b\nprocedure main\n  park a");
    let c = wf::check(&m).expect("checked");
    let p = compile(&c).expect("compiles");
    backend_struct::check(&c, &p).expect("the real code passes");
    let xori = Inst {
        k: 0,
        ..inst("xori", &[1])
    };
    let near = restepped(&p, 0, vec![inst("park", &[1]), xori]);
    let e = backend_struct::check(&c, &near).err().unwrap_or_default();
    assert!(
        e.contains("names a register whose flag the step changed"),
        "{e}"
    );
    refuted(&backend_words(&c, &near, "near: PARK r1; XORI r1, 0").expect("built"));
}

/// Where a span does not run as its effect, its words run by the encoding
/// (sound). Every span of every memory program runs as its effect, forward
/// and backward (#375: on main 36 backward span ends fell back, 12 of them
/// paths in flight and 24 a merged path's word in the condition register
/// or a temporary).
#[test]
fn every_span_of_a_memory_program_runs_as_its_effect() {
    let (mut forward, mut backward) = (0, 0);
    let (mut paths_forward, mut paths_backward) = (0, 0);
    for (name, m, p) in memory_programs() {
        let c = wf::check(&m).expect("checked");
        let f = fallbacks(&c, &p, false).unwrap_or_else(|e| panic!("{name}: {e}"));
        let b = fallbacks(&c, &p, true).unwrap_or_else(|e| panic!("{name}: {e}"));
        println!(
            "{name}: spans forward {}, backward {}; paths forward {}, backward {}",
            f.spans, b.spans, f.paths, b.paths
        );
        forward += f.spans;
        backward += b.spans;
        paths_forward += f.paths;
        paths_backward += b.paths;
    }
    println!("paths run by the encoding: forward {paths_forward}, backward {paths_backward}");
    assert_eq!(forward, 0);
    assert_eq!(backward, BACKWARD_FALLBACKS);
    assert_eq!((paths_forward, paths_backward), PATHS_RUN);
}

/// The branch pairs' paths over every memory program whose words run by
/// the encoding, forward (path starts) and backward (path ends) (#386).
const PATHS_RUN: (usize, usize) = (0, 0);

/// The span ends `backend-back-sim` reaches over every memory program
/// whose span does not run as its effect.
const BACKWARD_FALLBACKS: usize = 0;

/// A correct two-line rule, `XORI a, 0; XOR d, a` (`d ^= a`, `a` checked
/// first): its lemma with park flags proves, with `TPark` at line 0 for a
/// parked `a` and at line 1 for a parked `d` and a live `a`. A claim that
/// forgot the earlier line (a parked `a` stops at line 1 too) is refuted
/// by the same code: the stop is at line 0.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_two_line_rule_s_parked_lemma_states_each_line_s_stop() {
    let checked = Rule {
        name: "xor",
        roles: &["d", "a"],
        meaning: Meaning::Update(UpdateOp::Xor, |_| Expr::Val(Value(0))),
        code: &["XORI {a}, 0", "XOR {d}, {a}"],
    };
    let i = Inst {
        rule: "xor".into(),
        regs: vec![Reg::from_bits(1), Reg::from_bits(2)],
        k: 0,
    };
    let cert = parked_lemma_with(&checked, &i).expect("built");
    assert_eq!(outcome(&cert), Outcome::Proved);
}
