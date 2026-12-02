//! The unbounded `spec` certificates (#1102; `recant_smt::spec_induct`):
//! the five procedures of `spec/lang/examples/scoped/loop_inductive.rc`,
//! whose `from` loops state `invariant` and `decreases` clauses, proved by
//! live Z3 with no fuel and no budget (`fuel: None`), for every input.
//!
//! - Each certificate is built twice to the same text (no solver), with
//!   no fuel; the run lines play no part.
//! - Each is proved by a live Z3 run (a fresh answer cache), and its time
//!   printed: `sum_to` (a triangular number, every `n < 65536`), `div_rem`
//!   (Euclidean division, every `num < 65536`, `0 < den < 65536`),
//!   `xor_prefix` (array bounds and elements kept, every `n <= 8`), `pairs`
//!   (a loop inside an `if`, a nested loop, a second loop after them) and
//!   `band_count` (struct and array parameters, an `if` in the loop).
//! - Near misses, each one real line of the example changed and refuted by
//!   live Z3: an invariant false on entry; one a return breaks; a measure
//!   that does not fall; one that wraps below zero; an entry assertion
//!   still true on a return (Janus); an invariant too weak for the
//!   postcondition; an assertion that fails on a later pass; a park flag
//!   the loop does not restore. The three that make the run itself fail
//!   are confirmed on the R-MIR interpreter from the counterexample.
//! - A loop without `decreases` (or an `uncall` of a body with a loop) is
//!   refused with no fuel, naming what is missing, and still proved for a
//!   stated fuel and budget.
//! - Erasure: the example with its loop clauses cut lowers to the same
//!   core terms, R-MIR and PISA-T.

use crate::spec::{Kernel, confirm, decide, source};
use recant_mir::wf;
use recant_smt::cert::{Certificate, Outcome};
use recant_smt::spec_cert::{SpecError, spec};
use recant_syntax::contracts::{self, Subject};

const FILE: &str = "loop_inductive.rc";

/// The annotated procedures and whether each reads the data memory.
const PROCS: [(&str, bool); 5] = [
    ("sum_to", false),
    ("div_rem", false),
    ("xor_prefix", true),
    ("pairs", false),
    ("band_count", true),
];

/// The subject of `proc`'s contract in `src`.
fn subject(src: &str, proc: &str) -> Subject {
    let c = contracts::parse(src).unwrap_or_else(|d| panic!("{proc}: {d:?}"));
    let k = (c.contracts.iter())
        .find(|k| k.proc.text == proc)
        .unwrap_or_else(|| panic!("a contract of `{proc}`"));
    c.subject(k).unwrap_or_else(|e| panic!("{proc}: {e}"))
}

/// The data memory a subject with arrays needs: every region in it.
fn memory(sub: &Subject, uses: bool) -> Option<u32> {
    uses.then(|| {
        (sub.arrays.iter())
            .map(|r| r.base + r.len)
            .max()
            .unwrap_or(0)
    })
}

/// The unbounded certificate of `proc` in `src`.
fn unbounded(src: &str, proc: &str) -> Result<(Subject, Certificate), SpecError> {
    let uses = PROCS.iter().any(|(p, m)| *p == proc && *m);
    let sub = subject(src, proc);
    let cert = spec(&sub, proc, None, memory(&sub, uses))?;
    Ok((sub, cert))
}

/// The example with each edit `(from, to)` made once, in order.
fn edited(edits: &[(&str, &str)]) -> String {
    let mut src = source(FILE);
    for (from, to) in edits {
        assert!(src.contains(from), "the edit {from:?} applies");
        src = src.replacen(from, to, 1);
    }
    src
}

#[test]
fn unbounded_certificates_are_built_the_same_twice() {
    let src = source(FILE);
    let stripped: String = (src.lines())
        .filter(|l| !l.starts_with("// run:"))
        .map(|l| format!("{l}\n"))
        .collect();
    for (proc, uses) in PROCS {
        let (sub, a) = unbounded(&src, proc).unwrap_or_else(|e| panic!("{proc}: {e}"));
        let (_, b) = unbounded(&stripped, proc).unwrap_or_else(|e| panic!("{proc}: {e}"));
        assert_eq!(a.query, b.query, "{proc}: the run lines play no part");
        assert!(a.query.contains("; unbounded: each loop"), "{proc}");
        let logic = if uses {
            "(set-logic QF_ABV)"
        } else {
            "(set-logic QF_BV)"
        };
        assert!(a.query.starts_with(logic), "{proc}: {logic}");
        assert!(sub.loops.iter().flatten().any(Option::is_some), "{proc}");
    }
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn loop_inductive_contracts_are_proved_for_every_input() {
    let src = source(FILE);
    for (proc, _) in PROCS {
        let (sub, cert) = unbounded(&src, proc).unwrap_or_else(|e| panic!("{proc}: {e}"));
        let (outcome, secs) = decide(&cert);
        assert_eq!(outcome, Outcome::Proved, "{proc}");
        let loops = sub.loops.iter().flatten().flatten().count();
        println!(
            "spec_loops: {proc:<12} proved in {secs:>8.3} s ({} clauses, {loops} loop specs in its table, {} bytes)",
            sub.clauses.len(),
            cert.query.len()
        );
    }
}

/// Edit the example, make `proc`'s unbounded certificate and decide it by
/// live Z3: it must be refuted. The subject and the counterexample.
fn refuted(proc: &str, edits: &[(&str, &str)]) -> (Subject, recant_smt::cert::Cex) {
    let (sub, cert) =
        unbounded(&edited(edits), proc).unwrap_or_else(|e| panic!("{proc} {edits:?}: {e}"));
    let (outcome, secs) = decide(&cert);
    println!("spec_loops: {proc} {edits:?}: {secs:.3} s");
    match outcome {
        Outcome::Refuted(cex) => (sub, cex),
        other => panic!("{proc} {edits:?}: {other:?}"),
    }
}

/// The run of a counterexample of `xor_prefix` or `pairs` on the R-MIR
/// interpreter stops or fails an `ensures` clause (fuel for every `n` the
/// premises allow).
fn the_run_fails(sub: &Subject, proc: &str, cex: &recant_smt::cert::Cex) -> String {
    let uses = PROCS.iter().any(|(p, m)| *p == proc && *m);
    let k = Kernel {
        file: FILE,
        fuel: Some((16, 16)),
        memory: memory(sub, uses),
    };
    confirm(sub, &k, cex).0
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn an_invariant_false_on_entry_is_refuted() {
    refuted(
        "xor_prefix",
        &[(
            "invariant j <= n && n <= 8",
            "invariant 0 < j && j <= n && n <= 8",
        )],
    );
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn an_invariant_a_return_breaks_is_refuted() {
    // true on entry, false after the third return: the real run is fine
    refuted(
        "xor_prefix",
        &[(
            "n <= 8 && n == old(n)\n",
            "n <= 8 && n == old(n) && j < 3\n",
        )],
    );
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_measure_that_does_not_fall_is_refuted() {
    refuted("xor_prefix", &[("decreases n - j", "decreases j")]);
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_measure_that_wraps_below_zero_is_refuted() {
    // n - j - 1 is 0 on the last return's head and 0xFFFFFFFF after it:
    // the loop still ends, but the measure does not show it
    refuted("xor_prefix", &[("decreases n - j", "decreases n - j - 1")]);
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn an_entry_assertion_true_on_a_return_is_refuted() {
    let (sub, cex) = refuted("xor_prefix", &[("from j == 0", "from j < 2")]);
    let did = the_run_fails(&sub, "xor_prefix", &cex);
    assert_eq!(did, "stops with SAssert");
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn an_invariant_too_weak_for_the_postcondition_is_refuted() {
    // inductive and terminating, yet acc is free at the exit: the real run
    // meets the contract, so the counterexample is the invariant's
    refuted(
        "xor_prefix",
        &[(
            "invariant acc == old(acc) ^ (0 - (0 < j)",
            "invariant 1 || acc == old(acc) ^ (0 - (0 < j)",
        )],
    );
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn an_assertion_failing_on_a_later_pass_is_refuted() {
    let (sub, cex) = refuted(
        "xor_prefix",
        &[(
            "      acc ^= a[j];\n",
            "      assert j < 2;\n      acc ^= a[j];\n",
        )],
    );
    let did = the_run_fails(&sub, "xor_prefix", &cex);
    assert_eq!(did, "stops with SAssert");
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_park_flag_the_loop_does_not_restore_is_refuted() {
    // up is read by no statement of the loop: only the park check sees it
    refuted(
        "pairs",
        &[("      acc -= 1\n", "      acc -= 1;\n      park up\n")],
    );
}

#[test]
fn a_loop_without_a_measure_needs_a_fuel() {
    let src = edited(&[("      decreases n - j\n", "")]);
    let Err(SpecError::Shape(why)) = unbounded(&src, "xor_prefix") else {
        panic!("refused with no fuel");
    };
    assert!(why.contains("no `decreases` clause"), "{why}");
    // the bounded claim stays: the run lines' fuel for a callee
    let sub = subject(&src, "xor_prefix");
    let cert = spec(&sub, "xor_prefix", Some((11, 11)), memory(&sub, true));
    assert!(cert.is_ok(), "{cert:?}");
    // an uncall runs the loop inverted, where its clauses do not hold
    let src = source(FILE).replace(
        "procedure main\n",
        "procedure undo(array a[8], n, acc)\n  ensures n == old(n)\n  call xor_prefix(a, n, acc);\n  uncall xor_prefix(a, n, acc)\n\nprocedure main\n",
    );
    let sub = subject(&src, "undo");
    let Err(SpecError::Shape(why)) = spec(&sub, "undo", None, memory(&sub, true)) else {
        panic!("refused with no fuel");
    };
    assert!(why.contains("inverted"), "{why}");
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_loop_without_a_measure_is_proved_for_a_stated_fuel() {
    let src = edited(&[("      decreases n - j\n", "")]);
    let sub = subject(&src, "xor_prefix");
    let cert = spec(&sub, "xor_prefix", Some((11, 11)), memory(&sub, true))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(decide(&cert).0, Outcome::Proved);
}

#[test]
fn loop_clauses_lower_to_the_same_rmir_and_pisa() {
    let src = source(FILE);
    // each loop clause and the lines that continue it (indented past it)
    let mut plain = String::new();
    let mut within: Option<usize> = None;
    for l in src.lines() {
        let t = l.trim_start();
        let indent = l.len() - t.len();
        within = match within {
            Some(at) if indent > at => Some(at),
            _ => (t.starts_with("invariant") || t.starts_with("decreases")).then_some(indent),
        };
        if within.is_none() {
            plain += &format!("{l}\n");
        }
    }
    assert_ne!(plain, src);
    let a = recant_syntax::parse(&src).unwrap_or_else(|d| panic!("{d:?}"));
    let b = recant_syntax::parse(&plain).unwrap_or_else(|d| panic!("{d:?}"));
    assert_eq!(a.unspanned(), b.unspanned());
    let lower = |p| recant_syntax::lower::lower(p).unwrap_or_else(|d| panic!("{d:?}"));
    assert_eq!(lower(&a), lower(&b), "the core terms");
    let ma = recant_mir::lower::lower(&a).unwrap_or_else(|d| panic!("{d:?}"));
    let mb = recant_mir::lower::lower(&b).unwrap_or_else(|d| panic!("{d:?}"));
    assert_eq!(format!("{ma:?}"), format!("{mb:?}"), "the R-MIR");
    let asm = |m| {
        let c = wf::check(m).unwrap_or_else(|e| panic!("{e:?}"));
        recant_backend::compile_mem(&c, 8)
            .unwrap_or_else(|e| panic!("{e:?}"))
            .asm
    };
    assert_eq!(asm(&ma), asm(&mb), "the PISA-T");
}
