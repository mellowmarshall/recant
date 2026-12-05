//! Loop specifications (#1102; spec/lang/README.md, Loop specifications)
//! on the real example that carries them, `scoped/loop_inductive.rc`.
//!
//! - Erasure: the example is the same tree, and lowers to the same core
//!   terms, as its source with every `invariant` and `decreases` clause cut
//!   out (and with the contract clauses cut too).
//! - Each annotated procedure has a contract, and its subject carries one
//!   spec per loop, in pre-order, renamed onto the template's words and the
//!   loop's slots; a `for` loop and an unannotated loop carry none.
//! - Every code a loop clause can give, from one mistake in the real
//!   example: an effect (`R-WF-022`), a word out of scope (`R-WF-021`), a
//!   `bool` measure (`R-WF-027`), a second `decreases` (`R-WF-022`); `old`
//!   reads the entry state in a loop clause and stays `R-WF-023` in a
//!   `requires` clause; a loop clause reads a `secret` word freely.
//! - The clauses hold at the head of each loop on the example's stated
//!   runs (read on the loop's exit state, where the run leaves the head).

use crate::cases::{At, example, expect, want};
use recant_ast::contracts::{Contracted, LoopSpec, Subject, Term};
use recant_ast::diag::Code;
use recant_ast::lower::lower;
use recant_syntax::contracts;
use recant_syntax::{parse, parse_checked};

const LOOPS: &str = "scoped/loop_inductive.rc";

/// The annotated procedures, with the loops of their subject's `main`
/// (pre-order) and how many `invariant` clauses each loop states.
const ANNOTATED: [(&str, &[usize]); 5] = [
    ("sum_to", &[2]),
    ("div_rem", &[4]),
    ("xor_prefix", &[4]),
    ("pairs", &[2, 2, 2]),
    ("band_count", &[3]),
];

fn contracted(src: &str) -> Contracted {
    contracts::parse(src).unwrap_or_else(|d| panic!("{LOOPS}: {d:?}"))
}

/// `src` with each clause whose line starts with one of `heads` cut out,
/// with the lines that continue it (indented past the clause's own).
fn cut(src: &str, heads: &[&str]) -> String {
    let mut out = String::new();
    let mut within: Option<usize> = None;
    for line in src.lines() {
        let t = line.trim_start();
        let indent = line.len() - t.len();
        within = match within {
            Some(at) if indent > at && !t.is_empty() => Some(at),
            _ => heads.iter().any(|h| t.starts_with(h)).then_some(indent),
        };
        if within.is_none() {
            out += line;
            out.push('\n');
        }
    }
    out
}

#[test]
fn loop_clauses_are_read_then_erased() {
    let src = example(LOOPS);
    let read = parse(&src).unwrap_or_else(|d| panic!("{d:?}"));
    for heads in [
        &["invariant", "decreases"][..],
        &["invariant", "decreases", "requires", "ensures"][..],
    ] {
        let plain_src = cut(&src, heads);
        let clause = |l: &str| {
            ["invariant", "decreases"]
                .iter()
                .any(|h| l.trim_start().starts_with(h))
        };
        assert!(
            !plain_src.lines().any(clause),
            "{heads:?}: every loop clause is cut"
        );
        let plain = parse_checked(&plain_src).unwrap_or_else(|d| panic!("{heads:?}: {d:?}"));
        assert_eq!(read.unspanned(), plain.unspanned(), "{heads:?}: the tree");
        assert_eq!(lower(&read), lower(&plain), "{heads:?}: the core terms");
        let c = contracted(&src);
        assert_eq!(c.program.unspanned(), plain.unspanned(), "{heads:?}");
    }
    // without its loop clauses a procedure with no contract clause has
    // no contract
    let bare = cut(&src, &["requires", "ensures"]);
    let c = contracted(&bare);
    assert_eq!(c.contracts.len(), ANNOTATED.len(), "the loops alone");
    assert!(c.contracts.iter().all(|k| k.clauses.is_empty()));
    let none = contracted(&cut(&bare, &["invariant", "decreases"]));
    assert!(none.contracts.is_empty());
}

fn subject(c: &Contracted, proc: &str) -> Subject {
    let k = (c.contracts.iter())
        .find(|k| k.proc.text == proc)
        .unwrap_or_else(|| panic!("a contract of `{proc}`"));
    c.subject(k).unwrap_or_else(|e| panic!("{proc}: {e}"))
}

/// The specs of the subject's `main`.
fn main_loops(sub: &Subject) -> &[Option<LoopSpec>] {
    let at = (sub.program.procs.iter())
        .position(|q| q.name.text == "main")
        .expect("a main");
    &sub.loops[at]
}

#[test]
fn each_subject_carries_its_loop_specs_in_pre_order() {
    let c = contracted(&example(LOOPS));
    let names: Vec<&str> = c.contracts.iter().map(|k| k.proc.text.as_str()).collect();
    let want: Vec<&str> = ANNOTATED.iter().map(|(p, _)| *p).collect();
    assert_eq!(names, want);
    for (proc, invariants) in ANNOTATED {
        let sub = subject(&c, proc);
        assert_eq!(sub.loops.len(), sub.program.procs.len(), "{proc}");
        let got: Vec<usize> = (main_loops(&sub).iter())
            .map(|s| s.as_ref().expect("a spec").invariants.len())
            .collect();
        assert_eq!(got, invariants, "{proc}");
        assert!(
            main_loops(&sub)
                .iter()
                .flatten()
                .all(|s| s.decreases.is_some())
        );
        // the template's words and the loop's slots are store words
        let names: Vec<&str> = sub.program.vars.iter().map(|v| v.text.as_str()).collect();
        for s in main_loops(&sub).iter().flatten() {
            for t in s.invariants.iter().chain(&s.decreases) {
                for w in words(t) {
                    assert!(names.contains(&w.as_str()), "{proc}: `{w}` in {names:?}");
                }
            }
        }
    }
    // sum_to's measure is `n - i` on its template word and its local's slot
    let sub = subject(&c, "sum_to");
    let [Some(s)] = main_loops(&sub) else {
        panic!("one loop");
    };
    let Some(Term::Bin(_, n, i)) = &s.decreases else {
        panic!("n - i");
    };
    assert_eq!(
        (&**n, &**i),
        (&Term::Var("n".into()), &Term::Var("i".into()))
    );
}

/// The store words `t` reads (`old` included).
fn words(t: &Term) -> Vec<String> {
    match t {
        Term::Lit(_) => Vec::new(),
        Term::Var(x) | Term::Old(x) => vec![x.clone()],
        Term::Mem(a) | Term::Not(a) | Term::Shift(_, a, _) => words(a),
        Term::Elem(_, i) | Term::OldElem(_, i) => words(i),
        Term::Bin(_, a, b) => [words(a), words(b)].concat(),
    }
}

#[test]
fn a_callee_loop_spec_is_renamed_onto_each_specialization() {
    // main has no contract; give it one, so its subject runs every callee
    let src = example(LOOPS).replace(
        "procedure main\n",
        "procedure main\n  ensures tn == old(tn)\n",
    );
    let c = contracted(&src);
    let sub = subject(&c, "main");
    let specs: Vec<(&str, &Option<LoopSpec>)> = (sub.program.procs.iter())
        .zip(&sub.loops)
        .flat_map(|(q, l)| l.iter().map(move |s| (q.name.text.as_str(), s)))
        .collect();
    // sum_to, div_rem, xor_prefix, pairs (3), band_count: each specialized
    // once (a parameterized procedure is in the table only specialized)
    let annotated = specs.iter().filter(|(_, s)| s.is_some()).count();
    assert_eq!(annotated, 7, "{specs:#?}");
    let renamed = (specs.iter())
        .find(|(q, _)| q.starts_with("sum_to__"))
        .and_then(|(_, s)| s.as_ref())
        .expect("the specialized sum_to");
    let Some(Term::Bin(_, n, _)) = &renamed.decreases else {
        panic!("n - i");
    };
    assert_eq!(&**n, &Term::Var("tn".into()), "sum_to(tn, tacc)");
}

#[test]
fn an_assignment_in_a_loop_clause_is_a_contract_effect() {
    expect(
        LOOPS,
        &[(
            "invariant i <= n && n == old(n) && n < 65536",
            "invariant i = 0",
        )],
        &[want(
            Code::ContractEffect,
            At::Edit(0, 0, 17),
            "i = 0",
            "write `x == e`",
        )],
    );
}

#[test]
fn an_update_in_a_loop_clause_is_a_contract_effect() {
    expect(
        LOOPS,
        &[("decreases rem", "decreases rem -= 1")],
        &[want(
            Code::ContractEffect,
            At::Edit(0, 0, 15),
            "rem -= 1",
            "an update would write",
        )],
    );
}

#[test]
fn an_undeclared_word_is_out_of_loop_clause_scope() {
    expect(
        LOOPS,
        &[("decreases n - i", "decreases n - zz")],
        &[want(
            Code::ContractScope,
            At::Edit(0, 0, 21),
            "zz",
            "neither a parameter",
        )],
    );
}

#[test]
fn a_declared_word_is_out_of_a_parameterized_loop_clause() {
    expect(
        LOOPS,
        &[("decreases n - i", "decreases tn - i")],
        &[want(
            Code::ContractScope,
            At::Edit(0, 0, 17),
            "tn",
            "reads only its parameters",
        )],
    );
}

#[test]
fn a_bool_measure_is_a_type_mismatch() {
    expect(
        LOOPS,
        &[
            ("  local i = 0 do", "  local bool f = 0 do local i = 0 do"),
            ("  delocal i = n", "  delocal i = n delocal f = 0"),
            ("decreases n - i", "decreases f"),
        ],
        &[want(
            Code::TypeMismatch,
            At::Edit(2, 0, 17),
            "f",
            "cannot have type `bool`",
        )],
    );
}

#[test]
fn a_second_measure_is_refused() {
    expect(
        LOOPS,
        &[("decreases n - i", "decreases n - i decreases n")],
        &[want(
            Code::ContractEffect,
            At::Edit(0, 0, 23),
            "decreases n",
            "at most one `decreases`",
        )],
    );
}

#[test]
fn old_reads_the_entry_state_in_loop_clauses_only() {
    let src = example(LOOPS).replacen("decreases n - i", "decreases old(n) - i", 1);
    let c = contracted(&src);
    let sub = subject(&c, "sum_to");
    let [Some(s)] = main_loops(&sub) else {
        panic!("one loop");
    };
    let Some(Term::Bin(_, n, _)) = &s.decreases else {
        panic!("old(n) - i");
    };
    assert_eq!(&**n, &Term::Old("n".into()));
    expect(
        LOOPS,
        &[("requires n < 65536", "requires old(n) < 65536")],
        &[want(
            Code::MisplacedOld,
            At::Edit(0, 0, 12),
            "old(n)",
            "`old` belongs in an `ensures` clause",
        )],
    );
}

#[test]
fn a_loop_clause_reads_a_secret_word_freely() {
    let src = example(LOOPS)
        .replacen("tn tacc dnum", "tn secret tacc dnum", 1)
        .replacen(
            "procedure sum_to(n, acc)",
            "procedure sum_to(n, secret acc)",
            1,
        );
    let c = contracted(&src);
    let sub = subject(&c, "sum_to");
    let [Some(s)] = main_loops(&sub) else {
        panic!("one loop");
    };
    assert!(
        s.invariants
            .iter()
            .any(|t| words(t).contains(&"acc".into()))
    );
}

#[test]
fn an_inverted_with_setup_loop_has_no_spec() {
    // xor_prefix's loop as a `with` setup: its inverse runs after the body
    let src = example(LOOPS).replacen(
        "  local j = 0 do\n    from j == 0",
        "  with local j = 0 do\n    from j == 0",
        1,
    );
    let src = src.replacen("  delocal j = n\n", "  delocal j = n\n  do skip end\n", 1);
    let c = contracted(&src);
    let sub = subject(&c, "xor_prefix");
    let specs: Vec<bool> = main_loops(&sub).iter().map(Option::is_some).collect();
    assert_eq!(specs, [true, false], "the forward loop, then its inverse");
}
