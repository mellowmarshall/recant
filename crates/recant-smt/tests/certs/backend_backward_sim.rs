//! The backward simulation form (#418, #427): `backend-sim backward` of
//! every example and memory program, `array_reverse.rc` (a loop, whose
//! backward run no whole-run certificate covers) included, built twice to
//! the same text (no solver), then proved; its spans undone as effects and
//! its call code and branch pairs as lemmas (#427), and its words form
//! (every word by the encoding, #418).

use crate::backend_memory::memory_programs;
use crate::backend_memory_near::{changed, module, outcome, refuted};
use crate::backend_memory_sim_near::parsed;
use crate::proofs::prove_all;
use recant_backend::compile_mem;
use recant_mir::wf;
use recant_smt::cert::{Certificate, Outcome};
use recant_smt::sim_backend::{
    Fallbacks, backend, backend_back, backend_back_words, backend_backward,
    backend_backward_within, backend_backward_words, backend_words, backward_fallbacks,
};

/// `backend-sim backward` of every memory program.
pub fn backward_certificates() -> Vec<Certificate> {
    let mut out = Vec::new();
    for (name, m, p) in memory_programs() {
        let c = wf::check(&m).expect("checked");
        out.push(backend_backward(&c, &p, &name).unwrap_or_else(|e| panic!("{name}: {e}")));
    }
    out
}

/// `backend-sim backward` of every example of words alone (#427: no
/// longer refused).
pub fn words_backward_certificates() -> Vec<Certificate> {
    let mut out = Vec::new();
    for (name, m, p) in crate::backend_call_links::programs() {
        if p.uses_memory() {
            continue;
        }
        let c = wf::check(&m).expect("checked");
        out.push(backend_backward(&c, &p, &name).unwrap_or_else(|e| panic!("{name}: {e}")));
    }
    out
}

/// The backward form's ends over every example and memory program, and
/// [`crate::backend_call_transfers::nested`]: before #427 every word ran
/// by the encoding, so each end reached ran its words. Now each is undone
/// as its effect or lemma, from every machine or under its guard; none
/// runs its words alone. Light: about 1 s (builds every program's
/// backward query without a solver).
#[test]
fn every_end_of_the_backward_form_is_undone_as_its_effect_or_lemma() {
    let (nm, np) = crate::backend_call_transfers::nested();
    let all =
        crate::backend_call_links::programs()
            .into_iter()
            .chain([("nested".to_string(), nm, np)]);
    let (mut words, mut memory) = (Fallbacks::default(), Fallbacks::default());
    for (name, m, p) in all {
        let c = wf::check(&m).expect("checked");
        let f = backward_fallbacks(&c, &p).unwrap_or_else(|e| panic!("{name}: {e}"));
        let n = [
            f.spans,
            f.paths,
            f.links,
            f.transfers,
            f.exchs,
            f.taken,
            f.guarded,
            f.stopped,
        ];
        let into = match p.uses_memory() {
            false => &mut words,
            true => &mut memory,
        };
        *into = into.with(&n);
    }
    println!("backward form, words alone: {words:?}; with memory: {memory:?}");
    let ran = |f: &Fallbacks| [f.spans, f.paths, f.links, f.transfers, f.exchs];
    assert_eq!(ran(&words), [0; 5]);
    assert_eq!(ran(&memory), [0; 5]);
    // (taken from every machine, taken under a guard with the words where
    // it is false, taken under a guard with the stops by lemma where it is
    // false): before #427 all 279 and 159 ran their words; before #433
    // memory was (66, 93, 0); before #444 words alone (259, 20, 0) and
    // memory (68, 11, 80). #444 stops the 20 and 9 branch pair path ends
    // whose cases do not cover every machine (`backend_flow_back`) and the
    // 2 spans of `a += b + c` in a module that never parks, whose backward
    // stop comes after a write (the stop machine with the moved homes).
    // #689 omits `main-start` and `main-end` on leaf `main` (3 leaf memory
    // programs × 2 omitted link stretches: 68 -> 62). #692 branches directly
    // on resident variables in words-only modules, omitting 33 condition
    // spans (259 -> 226). #784 does so in memory modules too: fewer
    // condition spans stop by lemma (91 -> 80), and the path ends on a
    // home register split on its flag (`backend_flow_park`), so none runs
    // its words. contract_main.rc (#2017) adds its 2 spans (226 -> 228).
    assert_eq!((words.taken, words.guarded, words.stopped), (228, 0, 20));
    assert_eq!((memory.taken, memory.guarded, memory.stopped), (62, 0, 80));
}

/// Each is built, twice to the same text, in `QF_ABV`; `array_reverse.rc`
/// is among them.
#[test]
fn every_memory_program_builds_its_backward_form() {
    let (a, b) = (backward_certificates(), backward_certificates());
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(x.query, y.query, "{}", x.name);
        assert!(x.query.starts_with("(set-logic QF_ABV)"), "{}", x.name);
    }
    assert_eq!(a.len(), 13);
    assert!(
        a.iter()
            .any(|c| c.name == "array_reverse.rc msize 4 backward")
    );
}

/// Every certificate proves.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_memory_program_backward_form_proves() {
    let certs = backward_certificates();
    let n = prove_all("backend-sim backward", &certs, &|_, _| String::new());
    assert_eq!(n, certs.len());
}

/// Every example of words alone proves its backward form (#427).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_words_alone_backward_form_proves() {
    let certs = words_backward_certificates();
    let n = prove_all("backend-sim backward", &certs, &|_, _| String::new());
    assert_eq!(n, certs.len());
}

/// Proved, each of `certs`.
fn proved(certs: &[Result<Certificate, recant_smt::backend_cert::BackendError>]) {
    for c in certs {
        let c = c.as_ref().expect("built");
        assert_eq!(outcome(c), Outcome::Proved, "{}", c.name);
    }
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_loop_without_its_backward_stub_is_refuted_backward() {
    let m = module("array_reverse.rc");
    let c = wf::check(&m).expect("checked");
    let p5 = compile_mem(&c, 5).expect("compiles");
    let near5 = changed(&p5, &|a| {
        let ls: Vec<&str> = a.lines().collect();
        let at = ls
            .iter()
            .rposition(|l| l.trim() == "EXCH r3, [r1]")
            .expect("the access");
        assert_eq!(ls[at + 1].trim(), "BNZ r6, 4", "the second stub");
        let mut out: Vec<&str> = ls[..=at].to_vec();
        out.extend(&ls[at + 6..]);
        out.join("\n") + "\n"
    });
    let what5 = "near: array_reverse.rc msize 5, no backward stub";
    proved(&[
        backend_words(&c, &near5, what5),
        backend_back_words(&c, &near5, what5),
    ]);
    refuted(&backend_backward_words(&c, &near5, what5).expect("built"));
    assert!(
        backend_backward(&c, &near5, what5).is_err(),
        "the structural check"
    );

    let p1 = compile_mem(&c, 1).expect("compiles");
    let near1 = changed(&p1, &|a| {
        let ls: Vec<&str> = a.lines().collect();
        let at = ls
            .iter()
            .rposition(|l| l.trim() == "EXCH r3, [r7]")
            .expect("the pow2 access");
        assert_eq!(ls[at + 1].trim(), "ORX r7, r1, r6");
        let mut out: Vec<&str> = ls[..=at].to_vec();
        out.extend(&ls[at + 2..]);
        out.join("\n") + "\n"
    });
    let what1 = "near: array_reverse.rc msize 1, missing trailing ORX";
    proved(&[
        backend_words(&c, &near1, what1),
        backend_back_words(&c, &near1, what1),
    ]);
    refuted(&backend_backward_words(&c, &near1, what1).expect("built"));
    assert!(
        backend_backward(&c, &near1, what1).is_err(),
        "the structural check"
    );
}

/// Double fault (b) in a loop (`burn a; wake a` each round): the real
/// program proves all three simulation claims; without `BURN w`, a
/// backward run meets `BURN a` with `a` parked and stops with `TPark`
/// where the inverse stops with `SHorizon`. The forward claims of its
/// words still prove; the backward form refutes it (the whole-run `backend backward`,
/// which refuted it loop-free, is not made of a loop).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn double_fault_b_in_a_loop_without_its_second_burn_is_refuted_backward() {
    let m = parsed(
        "a i n\nprocedure main\n  from i == 0 do\n    burn a;\n    wake a;\n    i += 1\n  loop\n    skip\n  until i == n",
    );
    let c = wf::check(&m).expect("checked");
    let p = compile_mem(&c, 0).expect("compiles");
    assert!(p.uses_memory());
    let what = "double fault (b) in a loop";
    let all = |p| {
        [
            backend(&c, p, what),
            backend_back(&c, p, what),
            backend_backward(&c, p, what),
        ]
    };
    proved(&all(&p));
    // `burn a` is `BURN r1; BURN w`: the second line left out
    let near = changed(&p, &|a| {
        let ls: Vec<&str> = a.lines().collect();
        let at = ls
            .iter()
            .position(|l| l.trim() == "BURN r1")
            .expect("burn a");
        assert!(ls[at + 1].trim().starts_with("BURN "), "BURN w");
        let mut out = ls[..=at].to_vec();
        out.extend(&ls[at + 2..]);
        out.join("\n") + "\n"
    });
    proved(&[
        backend_words(&c, &near, what),
        backend_back_words(&c, &near, what),
    ]);
    let what = "near: double fault (b) in a loop, no BURN w";
    refuted(&backend_backward_words(&c, &near, what).expect("built"));
    assert!(
        backend_backward(&c, &near, what).is_err(),
        "the structural check"
    );
}

/// A memory program whose procedure calls (its link saved on the stack,
/// [`crate::backend_call_transfers::nested`]) proves all three simulation
/// claims, the backward form included: a backward call enters `p` at its
/// return, undoes its saving exit and its call of `q` (`uncall q`).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_procedure_that_calls_proves_the_backward_form() {
    let (m, p) = crate::backend_call_transfers::nested();
    let c = wf::check(&m).expect("checked");
    let what = "nested calls";
    proved(&[
        backend(&c, &p, what),
        backend_back(&c, &p, what),
        backend_backward(&c, &p, what),
        backend_backward_words(&c, &p, what),
    ]);
}

/// The byte budget of the backward form with effects (the long calls
/// with flags made 61 MB before #433, 37 MB with the backward stops by
/// lemma): a memory program past a small budget is
/// refused by name, and within the real one it is built. Light: no
/// solver, about 0.01 s.
#[test]
fn the_backward_form_refuses_a_query_past_its_budget() {
    let (m, p) = long_calls_with_flags(10);
    let c = wf::check(&m).expect("checked");
    let cert = backend_backward(&c, &p, "short calls").expect("within the budget");
    let n = cert.query.len();
    assert!(n < recant_smt::sim_backend::BACKWARD_MAX_BYTES / 100, "{n}");
    let e = backend_backward_within(&c, &p, "short calls", n - 1).err();
    let e = e.map(|e| e.to_string()).unwrap_or_default();
    assert!(
        e.contains("short calls backward") && e.contains(&format!("{n} bytes")),
        "{e}"
    );
    assert!(backend_backward_within(&c, &p, "short calls", n).is_ok());
}

/// [`crate::long_calls`]' program with park flags: `main` calls `p` (it
/// parks and wakes `y`), two procedures of `n` statements, and `q`, which
/// calls `p` back across them, so the calls of `b` and `q` are long
/// forward and `q`'s call of `p` long backward (with 20000 statements).
pub fn long_calls_with_flags(n: usize) -> (recant_mir::ir::Module, recant_backend::Compiled) {
    let src = format!(
        "x y\nprocedure p\n  park y;\n  wake y\nprocedure a\n  {f}\nprocedure b\n  {f}\nprocedure q\n  call p\nprocedure main\n  call p; call a; call b; call q\n",
        f = vec!["x+=1"; n].join(";")
    );
    let m = parsed(&src);
    let p = recant_backend::compile(&wf::check(&m).expect("checked")).expect("compiles");
    assert!(p.uses_memory());
    (m, p)
}

/// Item 3 of #427: [`long_calls_with_flags`] with 20000 statements (3
/// long calls) through the backward form. Its words form proves (about
/// 33 MB of query, 1.9 M rlimit, 0.6 GB peak). Before #433 the form with
/// effects and lemmas made about 61 MB (each of its 40000 spans kept its
/// words under `not G`, x's flag being free), Z3 ran out of its 1 GB, and
/// the form refused it by name (`sim_backend::BACKWARD_MAX_BYTES`). With
/// the backward stops by lemma, no span keeps its words: the form fits the
/// budget and proves. Opt-in (the solver suite skips `opt_in_`): run alone
/// it peaks at 0.4 GB, but at the end of the suite such a test raised the
/// suite's peak from 2.2 to 2.75 GB on MSIGaming.
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: 20000-statement long-calls backward form (0.6 GB peak)"]
fn opt_in_a_memory_program_with_long_calls_proves_the_backward_form() {
    let (m, p) = long_calls_with_flags(20000);
    let long = p.flows.iter().filter(|f| f.inst.flow.starts_with("call-"));
    assert_eq!(long.count(), 3);
    let c = wf::check(&m).expect("checked");
    let f = backward_fallbacks(&c, &p).expect("built");
    println!("long calls with flags: {f:?}");
    assert_eq!((f.spans, f.guarded), (0, 0));
    let cert = backend_backward(&c, &p, "long calls with flags").expect("within the budget");
    println!("long calls with flags backward: {} bytes", cert.query.len());
    let n = prove_all("backend-sim backward", &[cert], &|_, _| String::new());
    assert_eq!(n, 1);
    let words = backend_backward_words(&c, &p, "long calls with flags").expect("built");
    let n = prove_all("backend-sim backward", &[words], &|_, _| String::new());
    assert_eq!(n, 1);
}

/// `park b; a += b + c` with its code's last word, `XORI r2, 0` (b's
/// operand check backward: the backward run meets it first), moved to
/// the front (`XORI r3, 0; XORI r2, 0; ADD r1, r2; ADD r1, r3`). Forward
/// nothing changes (every check comes before the writes), so
/// `backend-sim` and `backend-back-sim` prove it (a backward run from
/// where a forward run ends finds b live); the structural check passes
/// it. Backward from a body end with b parked, the run undoes `ADD r1, r3`
/// and stops at `ADD r1, r2` with a changed, where the inverse stops with
/// a as it was: both backward forms refute it. The real code proves them.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_backward_operand_check_moved_first_is_refuted_backward() {
    use crate::backend_memory_sim_near::{inst, restepped};
    let src = "a b c\nprocedure main\n  park b;\n  a += b + c";
    let m = parsed(src);
    let c = wf::check(&m).expect("checked");
    let p = recant_backend::compile(&c).expect("compiles");
    assert!(
        p.asm.contains("    ADD r1, r3\n    XORI r2, 0\n"),
        "{}",
        p.asm
    );
    let all = |p| {
        [
            backend(&c, p, src),
            backend_back(&c, p, src),
            backend_backward(&c, p, src),
            backend_backward_words(&c, p, src),
        ]
    };
    proved(&all(&p));
    let xori = |r: u32| recant_backend::rules::Inst {
        k: 0,
        ..inst("xori", &[r])
    };
    let insts = vec![xori(3), xori(2), inst("add", &[1, 2]), inst("add", &[1, 3])];
    let near = restepped(&p, 1, insts);
    let [f, b, lemmas, words] = all(&near);
    proved(&[f, b]);
    refuted(&lemmas.expect("the structural check passes it"));
    refuted(&words.expect("built"));
}

/// #427's review: a `wake` whose code checks its own register first
/// (`XORI r2, 0` before `WAKE r2`, made with `restepped`; the structural
/// check passes it, as it forbids naming the register only after the
/// flag instance). Forward, from a machine that reaches the `wake`, b is
/// parked and the check stops: in `park b; wake b; wake b` (the third
/// statement edited) the forward forms prove it, since the second `wake`
/// stops anyway. Backward from a body end with b live, the run undoes
/// `WAKE r2` and stops at `XORI r2, 0` inside the third statement's code,
/// where the inverse (`park b; park b; wake b`) stops at its second
/// statement: both backward forms refute it. The guard once checked the
/// flags on the end, not on the start the wake is undone to, and the form
/// with effects proved it. `park b; wake b` (the second statement edited)
/// is refuted by both backward forms and by `backend-sim`. The real code
/// proves all four.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_wake_that_checks_its_own_register_is_refuted_backward() {
    use crate::backend_memory_sim_near::{inst, restepped};
    for (src, j, forward) in [
        (
            "a b\nprocedure main\n  park b;\n  wake b;\n  wake b",
            2,
            true,
        ),
        ("a b\nprocedure main\n  park b;\n  wake b", 1, false),
    ] {
        let m = parsed(src);
        let c = wf::check(&m).expect("checked");
        let p = recant_backend::compile(&c).expect("compiles");
        let all = |p| {
            [
                backend(&c, p, src),
                backend_back(&c, p, src),
                backend_backward(&c, p, src),
                backend_backward_words(&c, p, src),
            ]
        };
        proved(&all(&p));
        let step = p
            .steps
            .iter()
            .find(|s| s.target.prefix() == "main" && s.at == recant_backend::At::Stmt(j))
            .expect("the wake");
        let check = recant_backend::rules::Inst {
            k: 0,
            ..inst("xori", &[2])
        };
        let mut insts = vec![check];
        insts.extend(step.insts.iter().cloned());
        let near = restepped(&p, j, insts);
        assert!(
            near.asm.contains("    XORI r2, 0\n    WAKE r2\n"),
            "{}",
            near.asm
        );
        let [f, b, lemmas, words] = all(&near);
        let f = f.expect("the structural check passes it");
        match forward {
            true => proved(&[Ok(f), b]),
            false => refuted(&f),
        }
        refuted(&lemmas.expect("built"));
        refuted(&words.expect("built"));
    }
}
