//! The `spec` certificates of #33 slice 2 (issue #946): contracts of
//! parameterized procedures that call helpers with arguments, on the Stdlib
//! v0 kernels `bitonic8`, `q16_add`, `q16_sub`, `q16_mul` and `biquad_q14`
//! (spec/lang/examples/scoped), proved by live Z3 on core.bend's `exec` of
//! each template, its callees specialized and run, never assumed.
//!
//! - Each certificate is built twice, from two parses, to the same text
//!   (no solver), in `QF_BV`.
//! - Each is proved by a live Z3 run (a fresh answer cache), and its time
//!   printed.
//! - Near misses: a real line of a kernel's contract or body changed (a
//!   reversed compare-exchange, a missing overflow sign case, an
//!   off-by-one saturation word, a mismatched or missing uncompute, a wrong
//!   saturation sign). Each is refuted, and the counterexample is run on
//!   the R-MIR interpreter (`crate::spec::confirm`).
//! - Soundness regressions: a callee's false `ensures` clause is not
//!   assumed (the caller's claim built on it is refuted); and a call that
//!   passes a global word which a helper of the callee reads, only
//!   transitively, is refused by L2, where the R-MIR interpreter runs the
//!   program the specializer would emit without the guard and shows the
//!   call changing the word the proved template keeps.
//! - A callee's array statement on a declared array: lowered with its
//!   bounds check and proved against a free data memory; an index the
//!   `requires` clauses let past the array is refuted by a stop.

use crate::spec::{Kernel, certificate, confirm, decide, source, word};
use recant_ast::contracts::Subject;
use recant_ast::diag::Code;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_mir::wf;
use recant_smt::cert::Outcome;
use recant_syntax::contracts;

/// The run of a loop-free template without data memory: the fuel it needs.
const LOOP_FREE: Kernel = Kernel {
    file: "",
    fuel: None,
    memory: None,
};

/// The annotated kernels: (file, procedure, clauses).
const PROCS: [(&str, &str, usize); 5] = [
    ("bitonic8.rc", "bitonic8", 9),
    ("q16_sat.rc", "q16_add", 7),
    ("q16_sat.rc", "q16_sub", 7),
    ("q16_sat.rc", "q16_mul", 7),
    ("iir_biquad_q14.rc", "biquad_q14", 21),
];

/// The subject of `proc`'s contract in `src`.
fn subject(name: &str, src: &str, proc: &str) -> Subject {
    let c = contracts::parse(src).unwrap_or_else(|d| panic!("{name}: {d:?}"));
    let k = (c.contracts.iter().find(|k| k.proc.text == proc))
        .unwrap_or_else(|| panic!("{name}: no contract of `{proc}`"));
    c.subject(k).unwrap_or_else(|e| panic!("{name}: {e}"))
}

#[test]
fn call_certificates_are_built_the_same_twice() {
    for (file, proc, clauses) in PROCS {
        let src = source(file);
        let (s1, s2) = (subject(file, &src, proc), subject(file, &src, proc));
        assert_eq!(s1.clauses.len(), clauses, "{proc}");
        let (a, b) = (
            certificate(proc, &s1, &LOOP_FREE),
            certificate(proc, &s2, &LOOP_FREE),
        );
        assert_eq!(a.query, b.query, "{proc}");
        assert!(a.query.starts_with("(set-logic QF_BV)"), "{proc}");
        assert_eq!(a.inputs.len(), s1.program.vars.len(), "{proc}");
    }
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn call_contracts_are_proved() {
    for (file, proc, _) in PROCS {
        let sub = subject(file, &source(file), proc);
        let cert = certificate(proc, &sub, &LOOP_FREE);
        let (outcome, secs) = decide(&cert);
        assert_eq!(outcome, Outcome::Proved, "{proc}");
        println!(
            "spec: {proc:<20} proved in {secs:>7.3} s ({} clauses, {} procedures, {} bytes)",
            sub.clauses.len(),
            sub.program.procs.len(),
            cert.query.len()
        );
    }
}

/// `src`'s contract of `proc` is refuted, and the R-MIR interpreter
/// confirms the counterexample. What it did, the counterexample's entry
/// words and the store's names.
fn refuted(name: &str, src: &str, proc: &str) -> (String, Vec<u32>, Vec<String>) {
    let sub = subject(name, src, proc);
    let id: String = name.chars().filter(char::is_ascii_alphanumeric).collect();
    let (outcome, secs) = decide(&certificate(&id, &sub, &LOOP_FREE));
    let Outcome::Refuted(cex) = outcome else {
        panic!("{name}: not refuted: {outcome:?}");
    };
    let (did, words) = confirm(&sub, &LOOP_FREE, &cex);
    println!("spec: {name:<44} refuted in {secs:>7.3} s; R-MIR {did}");
    let names = sub.program.vars.iter().map(|n| n.text.clone()).collect();
    (did, words, names)
}

/// A near miss: `file` with `from` changed to `to`, `proc`'s contract
/// refuted and confirmed on R-MIR.
fn near_miss(file: &str, proc: &str, from: &str, to: &str) -> (String, Vec<u32>, Vec<String>) {
    let src = source(file);
    assert!(src.contains(from), "{file}: the edit {from:?} applies");
    let name = format!("{proc}-near {to:?}");
    refuted(&name, &src.replacen(from, to, 1), proc)
}

/// The first bitonic merge stage written ascending: some input ends
/// unsorted.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn bitonic8_with_a_reversed_compare_exchange_is_refuted() {
    let (did, ..) = near_miss(
        "bitonic8.rc",
        "bitonic8",
        "call cswap(s.l3, s.l2, h);",
        "call cswap(s.l2, s.l3, h);",
    );
    assert!(did.starts_with("ends failing"), "{did}");
}

/// The overflow test of positive operands alone: the counterexample is a
/// negative overflow, both operands negative.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn q16_add_without_the_negative_overflow_case_is_refuted() {
    let (did, words, names) = near_miss(
        "q16_sat.rc",
        "q16_add",
        "r.ovf ^= ((a ^ (a + b)) & (b ^ (a + b))) >> SIGN;",
        "r.ovf ^= (~a & ~b & (a + b)) >> SIGN;",
    );
    assert!(did.starts_with("ends failing"), "{did}");
    let (a, b) = (word(&words, &names, "a"), word(&words, &names, "b"));
    assert!(
        a >> 31 == 1 && b >> 31 == 1,
        "a negative overflow: {a:#x} {b:#x}"
    );
}

/// Saturation toward the sign of `a` alone, not of the product.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn q16_mul_saturating_toward_the_sign_of_a_is_refuted() {
    let (did, ..) = near_miss(
        "q16_sat.rc",
        "q16_mul",
        "ensures !r.ovf | (r.val == ((a ^ b) >> SIGN) + I32_MAX)",
        "ensures !r.ovf | (r.val == (a >> SIGN) + I32_MAX)",
    );
    assert!(did.starts_with("ends failing"), "{did}");
}

/// `mulhi_s` called a second time where it is uncalled: `hi` is not
/// uncomputed, and its `delocal` assertion stops the run.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn q16_mul_without_its_uncompute_is_refuted_by_a_stop() {
    let (did, ..) = near_miss(
        "q16_sat.rc",
        "q16_mul",
        "uncall mulhi_s(a, b, hi)",
        "call mulhi_s(a, b, hi)",
    );
    assert_eq!(did, "stops with SAssert");
}

/// Positive saturation one past `Q15_MAX`: the output leaves the i16
/// range.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn biquad_q14_saturating_one_past_q15_max_is_refuted() {
    let (did, ..) = near_miss(
        "iir_biquad_q14.rc",
        "biquad_q14",
        "y += Q15_MAX ^ (0 - (hi >> SIGN))",
        "y += (Q15_MAX + 1) ^ (0 - (hi >> SIGN))",
    );
    assert!(did.starts_with("ends failing"), "{did}");
}

/// `uncall accumulate` with two inputs exchanged: a different specialized
/// procedure from the `call`'s, which does not uncompute the accumulator,
/// so a `delocal` assertion stops the run.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn biquad_q14_with_a_mismatched_uncall_is_refuted_by_a_stop() {
    let (did, ..) = near_miss(
        "iir_biquad_q14.rc",
        "biquad_q14",
        "uncall accumulate(f, x0, x1, x2, y1, y2, lo, hi)",
        "uncall accumulate(f, x1, x0, x2, y1, y2, lo, hi)",
    );
    assert_eq!(did, "stops with SAssert");
}

/// A helper whose `ensures` clause is false (it adds 1, not 2), and a
/// caller whose contract holds only if the helper's did: the caller's
/// proof runs the helper's body, so it is refuted, where assuming the
/// helper's contract would prove it.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_callee_ensures_clause_is_not_assumed() {
    let src = "g\n\nprocedure inc(x)\n  ensures x == old(x) + 2\n  x += 1\n\nprocedure p(a)\n  ensures a == old(a) + 2\n  call inc(a)\n\nprocedure main\n  call p(g)\n";
    for proc in ["inc", "p"] {
        let (did, ..) = refuted(&format!("false-callee-{proc}"), src, proc);
        assert!(did.starts_with("ends failing"), "{proc}: {did}");
    }
}

/// `tick` reads and writes the global `g`; `p` reaches `g` only through
/// `tick`, and its contract (on its parameter alone) holds on its
/// template.
const ALIAS: &str = "g y\n\nprocedure tick(x)\n  g += 1\n\nprocedure p(a)\n  ensures a == old(a)\n  call tick(a)\n\nprocedure main\n  call p(y)\n";

/// The transitive alias: `main` passes `g` to `p`, whose helper reads
/// `g`. L2 refuses the call (`CallGraph::reachable_globals` is
/// transitive). Without the guard the specializer would emit
/// `tick__g`, `p__g`; that program, run on the R-MIR interpreter, changes
/// `g`, the word the proved template says the call keeps.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_global_read_by_a_helper_cannot_be_passed_to_its_caller() {
    let sub = subject("alias", ALIAS, "p");
    let (outcome, _) = decide(&certificate("alias-template", &sub, &LOOP_FREE));
    assert_eq!(outcome, Outcome::Proved, "the template keeps `a`");
    let aliased = ALIAS.replace("call p(y)", "call p(g)");
    let ds = contracts::parse(&aliased).expect_err("the call is refused");
    let hit = ds.iter().any(|d| {
        d.code == Code::AliasedArgument
            && d.message.contains("global variable `g` referenced in `p`")
    });
    assert!(hit, "{ds:?}");
    let emitted = "g y\n\nprocedure tick__g\n  g += 1\n\nprocedure p__g\n  call tick__g\n\nprocedure main\n  call p__g\n";
    let program = recant_syntax::parse(emitted).unwrap_or_else(|d| panic!("{d:?}"));
    let module = recant_mir::lower::lower(&program).unwrap_or_else(|d| panic!("{d:?}"));
    let checked = wf::check(&module).unwrap_or_else(|e| panic!("{e:?}"));
    let start = vec![7, 0];
    let end = run(&checked, Dir::Forward, 4, 0, &start).expect("the run ends");
    assert_eq!(end, [8, 0], "the aliased call changes `g` (`a`)");
}

/// The run of a loop-free template on a two-word data memory.
const TWO_WORDS: Kernel = Kernel {
    file: "",
    fuel: None,
    memory: Some(2),
};

/// `put` adds to the declared array `buf` (data memory `m[0..2]`) at an
/// index `p` passes on; `p`'s contract is on its parameters alone.
const CALLEE_ARRAY: &str = "array buf[2]\nw k0\n\nprocedure put(x, k)\n  buf[k] += x\n\nprocedure p(a, k)\n  requires k < 2\n  ensures a == old(a)\n  ensures k == old(k)\n  call put(a, k)\n\nprocedure main\n  call p(w, k0)\n";

/// The template runs `put`'s bounds-checked access on a free memory: in
/// range it is proved; with `k < 3` allowed, `k == 2` stops at the bounds
/// check, which the R-MIR interpreter confirms.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_callee_array_statement_is_checked_against_the_memory() {
    let sub = subject("callee-array", CALLEE_ARRAY, "p");
    let cert = certificate("callee-array", &sub, &TWO_WORDS);
    assert!(cert.query.starts_with("(set-logic QF_ABV)"));
    let (outcome, secs) = decide(&cert);
    assert_eq!(outcome, Outcome::Proved, "in range");
    println!("spec: {:<44} proved in {secs:>7.3} s", "callee-array");
    let src = CALLEE_ARRAY.replace("requires k < 2", "requires k < 3");
    let sub = subject("callee-array-oob", &src, "p");
    let (outcome, secs) = decide(&certificate("callee-array-oob", &sub, &TWO_WORDS));
    let Outcome::Refuted(cex) = outcome else {
        panic!("not refuted: {outcome:?}");
    };
    let (did, words) = confirm(&sub, &TWO_WORDS, &cex);
    println!(
        "spec: {:<44} refuted in {secs:>7.3} s; R-MIR {did}",
        "callee-array-oob"
    );
    assert_eq!(did, "stops with SAssert");
    let names: Vec<String> = sub.program.vars.iter().map(|n| n.text.clone()).collect();
    assert_eq!(word(&words, &names, "k"), 2, "the index one past `buf`");
}
