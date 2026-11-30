//! The `spec` certificates (#33 slice 1, issue #916): the contracts of the
//! real examples `popcount`, `fir`, `chacha_qr_proc` and `pid_struct`
//! (spec/lang/examples/scoped), proved by live Z3 on core.bend's `exec`.
//!
//! - Each certificate is built twice to the same text (no solver), in
//!   `QF_BV`, or `QF_ABV` for the kernel with a data memory (`fir`).
//! - Each is proved by a live Z3 run (a fresh answer cache, so no answer
//!   is replayed), and its time printed.
//! - Near misses: a real line of each kernel's contract or body changed.
//!   Each is refuted, and the counterexample is run on the R-MIR
//!   interpreter (the subject lowered by recant-mir): the run stops, or
//!   its exit state fails an `ensures` clause, from an entry state that
//!   meets the premises.
//! - Soundness regressions (review of #916): an `ensures` clause's memory
//!   reads are part of the claim, not premises, so a postcondition that
//!   reads past the memory cannot hide a run that stops with `SMem`, nor
//!   pass when its own read is out of range; and a parameterized
//!   procedure's contract that reads a declared word a call passes as an
//!   argument (scalar, struct field, whole struct) is refused, where the
//!   R-MIR interpreter shows the call changing that word.

use crate::support::z3;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_mir::wf;
use recant_smt::cert::{Certificate, Cex, Claim, Outcome, prove_in};
use recant_smt::cert_cache::Cache;
use recant_smt::model::Val;
use recant_smt::solver;
use recant_smt::spec_cert::spec;
use recant_syntax::contracts::{self, Side, Subject, Words};
use recant_syntax::diag::Code;

/// An annotated example and the run its certificate is for.
pub(crate) struct Kernel {
    pub(crate) file: &'static str,
    /// Fuel and iteration budget (`None`: loop-free, the fuel it needs).
    pub(crate) fuel: Option<(u32, u32)>,
    /// The data memory's words (`None`: no data memory).
    pub(crate) memory: Option<u32>,
}

/// The kernels, with their run lines' fuel, budget and memory.
const KERNELS: [Kernel; 4] = [
    Kernel {
        file: "popcount.rc",
        fuel: Some((4, 31)),
        memory: None,
    },
    Kernel {
        file: "fir.rc",
        fuel: Some((4, 3)),
        memory: Some(4),
    },
    Kernel {
        file: "chacha_qr_proc.rc",
        fuel: None,
        memory: None,
    },
    Kernel {
        file: "pid_struct.rc",
        fuel: None,
        memory: None,
    },
];

fn kernel(file: &str) -> &'static Kernel {
    KERNELS.iter().find(|k| k.file == file).expect("a kernel")
}

pub(crate) fn source(file: &str) -> String {
    let path = format!(
        "{}/../../spec/lang/examples/scoped/{file}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(path).expect("the example is readable")
}

/// The subject of the one contract of `src`.
fn subject(file: &str, src: &str) -> Subject {
    let c = contracts::parse(src).unwrap_or_else(|d| panic!("{file}: {d:?}"));
    let [k] = &c.contracts[..] else {
        panic!("{file}: one contract");
    };
    c.subject(k).unwrap_or_else(|e| panic!("{file}: {e}"))
}

pub(crate) fn certificate(name: &str, sub: &Subject, k: &Kernel) -> Certificate {
    let cert = spec(sub, name, k.fuel, k.memory).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert_eq!(cert.claim, Claim::Spec);
    cert
}

/// Decide `cert` by a live Z3 run: a fresh cache, removed after.
pub(crate) fn decide(cert: &Certificate) -> (Outcome, f64) {
    let dir =
        std::env::temp_dir().join(format!("recant-spec-{}-{}", std::process::id(), cert.name));
    let cache = Cache::at(&dir, &solver::pin());
    let v = prove_in(&z3(), &cache, cert, solver::LONG_RLIMIT);
    let _ = std::fs::remove_dir_all(&dir);
    let v = v.unwrap_or_else(|e| panic!("{}: {e}", cert.name));
    (v.outcome, v.secs)
}

#[test]
fn certificates_are_built_the_same_twice() {
    for k in &KERNELS {
        let sub = subject(k.file, &source(k.file));
        let (a, b) = (certificate(k.file, &sub, k), certificate(k.file, &sub, k));
        assert_eq!(a.query, b.query, "{}", k.file);
        let logic = match k.memory {
            Some(_) => "(set-logic QF_ABV)",
            None => "(set-logic QF_BV)",
        };
        assert!(a.query.starts_with(logic), "{}: {logic}", k.file);
        let words = sub.program.vars.len() + k.memory.unwrap_or(0) as usize;
        assert_eq!(a.inputs.len(), words, "{}", k.file);
    }
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn kernel_contracts_are_proved() {
    for k in &KERNELS {
        let sub = subject(k.file, &source(k.file));
        let cert = certificate(k.file, &sub, k);
        let (outcome, secs) = decide(&cert);
        assert_eq!(outcome, Outcome::Proved, "{}", k.file);
        println!(
            "spec: {:<20} proved in {secs:>7.3} s ({} clauses, {} bytes)",
            k.file,
            sub.clauses.len(),
            cert.query.len()
        );
    }
}

/// The word `id` of a counterexample.
fn value(cex: &Cex, id: &str) -> u32 {
    match cex.iter().find(|(x, _)| x == id) {
        Some((_, Val::Bv(w))) => u32::try_from(*w).expect("a word"),
        other => panic!("no word {id}: {other:?}"),
    }
}

/// Run the counterexample `cex` of `sub` on the R-MIR interpreter: its
/// entry state meets the premises, and the run stops or its exit state
/// fails an `ensures` clause. What it did, and the entry words.
pub(crate) fn confirm(sub: &Subject, k: &Kernel, cex: &Cex) -> (String, Vec<u32>) {
    let names = &sub.program.vars;
    let n = names.len();
    let words: Vec<u32> = (0..n).map(|i| value(cex, &format!("x{i}"))).collect();
    let mem: Vec<u32> = (0..k.memory.unwrap_or(0))
        .map(|j| value(cex, &format!("mw{j}")))
        .collect();
    assert!(
        sub.zero.iter().all(|&i| words[i] == 0),
        "the slots are zero"
    );
    let entry = Words {
        names,
        words: &words,
        mem: &mem,
        arrays: &sub.arrays,
    };
    let side = |s: Side| sub.clauses.iter().filter(move |c| c.side == s);
    for c in side(Side::Requires) {
        assert_eq!(c.holds(&entry, &entry), Some(true), "{c:?}");
    }
    let module = recant_mir::lower::lower(&sub.program).unwrap_or_else(|d| panic!("{d:?}"));
    let checked = wf::check(&module).unwrap_or_else(|e| panic!("{e:?}"));
    // a loop-free subject needs fuel 1; any more gives the same run
    let (fuel, budget) = k.fuel.unwrap_or((4, 0));
    let did = match run(
        &checked,
        Dir::Forward,
        fuel,
        budget,
        &[words.clone(), mem.clone()].concat(),
    ) {
        Err(stop) => format!("stops with {}", stop.name()),
        Ok(end) => {
            let exit = Words {
                names,
                words: &end[..n],
                mem: &end[n..],
                arrays: &sub.arrays,
            };
            let failed: Vec<String> = side(Side::Ensures)
                // a word past the memory fails the clause too
                .filter(|c| c.holds(&entry, &exit) != Some(true))
                .map(|c| format!("{:?}", c.span))
                .collect();
            assert!(!failed.is_empty(), "the run meets every ensures clause");
            format!("ends failing the ensures clauses at {}", failed.join(", "))
        }
    };
    (did, words)
}

/// A near miss: `file` with `from` changed to `to` is refuted, and the
/// R-MIR interpreter confirms the counterexample. What it did, and the
/// counterexample's entry words.
fn near_miss(file: &str, from: &str, to: &str) -> (String, Vec<u32>, Vec<String>) {
    let src = source(file);
    assert!(src.contains(from), "{file}: the edit {from:?} applies");
    let name = format!("{}-near {to:?}", file.trim_end_matches(".rc"));
    refuted(&name, &src.replacen(from, to, 1), kernel(file))
}

/// `src`'s contract is refuted, and the R-MIR interpreter confirms the
/// counterexample. What it did, the counterexample's entry words and the
/// store's names.
fn refuted(name: &str, src: &str, k: &Kernel) -> (String, Vec<u32>, Vec<String>) {
    let sub = subject(name, src);
    let id: String = name.chars().filter(char::is_ascii_alphanumeric).collect();
    let (outcome, secs) = decide(&certificate(&id, &sub, k));
    let Outcome::Refuted(cex) = outcome else {
        panic!("{name}: not refuted: {outcome:?}");
    };
    let (did, words) = confirm(&sub, k, &cex);
    println!("spec: {name:<44} refuted in {secs:>7.3} s; R-MIR {did}");
    let names = sub.program.vars.iter().map(|n| n.text.clone()).collect();
    (did, words, names)
}

/// The word named `x` of an entry state.
pub(crate) fn word(words: &[u32], names: &[String], x: &str) -> u32 {
    words[names.iter().position(|n| n == x).expect("a word")]
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn popcount_bound_one_too_tight_is_refuted_only_by_all_ones() {
    let (did, words, names) = near_miss(
        "popcount.rc",
        "ensures c - old(c) < 33",
        "ensures c - old(c) < 32",
    );
    assert!(did.starts_with("ends failing"), "{did}");
    assert_eq!(
        word(&words, &names, "x"),
        u32::MAX,
        "the one x with 32 ones"
    );
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn fir_with_weights_off_by_one_is_refuted() {
    let (did, ..) = near_miss("fir.rc", "y += t * (i + 1);", "y += t * i;");
    assert!(did.starts_with("ends failing"), "{did}");
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn chacha_with_a_wrong_last_rotation_is_refuted() {
    let (did, ..) = near_miss(
        "chacha_qr_proc.rc",
        "c += d; b ^= c; b rotl= 7",
        "c += d; b ^= c; b rotl= 8",
    );
    assert!(did.starts_with("ends failing"), "{did}");
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn pid_with_a_q15_shift_is_refuted() {
    let (did, ..) = near_miss(
        "pid_struct.rc",
        "u_out += (acc + HALF) >>$ SHIFT",
        "u_out += (acc + HALF) >>$ 15",
    );
    assert!(did.starts_with("ends failing"), "{did}");
}

/// Without `integ_excess == 0` at entry the integrator's exit assertion
/// can fail: the claim (the run ends) is refuted by a stop.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn pid_with_a_weak_excess_precondition_is_refuted_by_a_stop() {
    let (did, words, names) = near_miss(
        "pid_struct.rc",
        "requires integ_excess == 0",
        "requires integ_excess < 2",
    );
    assert_eq!(did, "stops with SAssert");
    assert_eq!(word(&words, &names, "integ_excess"), 1);
}

/// A one-word memory: the run lines' shape for a program that reads `m[0]`.
const ONE_WORD: Kernel = Kernel {
    file: "",
    fuel: None,
    memory: Some(1),
};

/// The review's reproducer: `ensures m[x] == 0` reads past the memory for
/// `x == 1`, the run where the body stops with `SMem`. Were the read in
/// range a premise, that run would be left out and the claim proved.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn an_ensures_read_cannot_hide_a_memory_stop() {
    let src = "x y\n\nprocedure main\n  requires x < 2\n  requires m[0] == 0\n  ensures m[x] == 0\n  if x == 0 then skip else y ^= m[2] fi x == 0\n";
    let (did, words, names) = refuted("ensures-read-stop", src, &ONE_WORD);
    assert_eq!(did, "stops with SMem");
    assert_eq!(word(&words, &names, "x"), 1);
}

/// A body that never stops, whose `ensures` clause reads past the memory
/// for `x == 1`: the claim must show the read in range, and cannot.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn an_ensures_read_past_the_memory_is_refuted() {
    let src = "x y\n\nprocedure main\n  requires x < 2\n  requires m[0] == 0\n  ensures m[x] == 0\n  y ^= x\n";
    let (did, words, names) = refuted("ensures-read-range", src, &ONE_WORD);
    assert!(did.starts_with("ends failing"), "{did}");
    assert_eq!(word(&words, &names, "x"), 1);
}

/// A parameterized procedure `p` whose contract reads the declared word
/// `word` that `main`'s call passes as an argument (alone, as a struct
/// field, or in a whole struct): the contract is refused (`R-WF-021` at
/// `at`), and the program without it, run on the R-MIR interpreter,
/// changes the word the contract says stays.
fn alias_refused(src: &str, at: &str, word: usize) {
    let ds = contracts::parse(src).expect_err("the contract is refused");
    let hit = ds
        .iter()
        .any(|d| d.code == Code::ContractScope && &src[d.span.start..d.span.end] == at);
    assert!(hit, "{ds:?}");
    let cut: String = (src.lines())
        .filter(|l| !l.trim_start().starts_with("ensures"))
        .map(|l| format!("{l}\n"))
        .collect();
    let program = recant_syntax::parse(&cut).unwrap_or_else(|d| panic!("{d:?}"));
    let module = recant_mir::lower::lower(&program).unwrap_or_else(|d| panic!("{d:?}"));
    let checked = wf::check(&module).unwrap_or_else(|e| panic!("{e:?}"));
    let start = vec![0; program.vars.len()];
    let end = run(&checked, Dir::Forward, 4, 0, &start).expect("the run ends");
    assert_ne!(end[word], start[word], "the call changes the word: {end:?}");
}

#[test]
fn a_scalar_argument_cannot_alias_a_contract_word() {
    alias_refused(
        "g\n\nprocedure p(a)\n  ensures g == old(g)\n  a += 1\n\nprocedure main\n  call p(g)\n",
        "g",
        0,
    );
}

#[test]
fn a_field_argument_cannot_alias_a_contract_word() {
    alias_refused(
        "struct T { f, h }\nstruct T s\n\nprocedure p(a)\n  ensures s.f == old(s.f)\n  a += 1\n\nprocedure main\n  call p(s.f)\n",
        "s",
        0,
    );
}

#[test]
fn a_struct_argument_cannot_alias_a_contract_word() {
    alias_refused(
        "struct T { f, h }\nstruct T s\n\nprocedure p(struct T t)\n  ensures s.f == old(s.f)\n  t.f += 1\n\nprocedure main\n  call p(s)\n",
        "s",
        0,
    );
}
