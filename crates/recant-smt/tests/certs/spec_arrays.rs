//! The `spec` certificates of #33 slice 3 (issue #957): contracts that read
//! array elements `a[e]` and `old(a[e])`, on `fir_array` (a procedure
//! without parameters over the declared arrays `x` and `h`) and `mix` (a
//! template with the array parameters `dst` and `src`, each a fresh region
//! of data memory), proved by live Z3 on core.bend's `exec`.
//!
//! - Each certificate is built twice, from two parses, to the same text
//!   (no solver), in `QF_ABV`; a data memory too small for a template's
//!   regions is refused.
//! - Each is proved by a live Z3 run (a fresh answer cache), and its time
//!   printed.
//! - Near misses, each refuted and its counterexample run on the R-MIR
//!   interpreter (`crate::spec::confirm`): a `requires` bound one past the
//!   end (the body's bounds check stops the run, which an `ensures`
//!   element read cannot hide: its index range is part of the claim), an
//!   `ensures` element one past the end (in the data memory, past the
//!   array), a wrong tap weight, and a wrong rotation.
//! - Aliasing: `mix(a, a, k)` and a call that passes a declared array a
//!   helper of the callee reads are refused by L2, and the R-MIR
//!   interpreter runs the program the specializer would emit without the
//!   guard: it stops, or changes the word the proved template keeps.
//! - `old(a[k])` reads `k` at entry, proved and refuted on one program.

use crate::spec::{Kernel, certificate, confirm, decide, source, word};
use recant_ast::contracts::Subject;
use recant_ast::diag::Code;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_mir::wf;
use recant_smt::cert::Outcome;
use recant_smt::spec_cert::spec;
use recant_syntax::contracts;

/// `fir_array`'s run: its run lines' budget, data memory `x` then `h`.
const FIR: Kernel = Kernel {
    file: "fir_array.rc",
    fuel: Some((4, 3)),
    memory: Some(8),
};

/// `mix`'s template run: `a`, `b`, then the regions of `dst` and `src`.
const MIX: Kernel = Kernel {
    file: "array_mix_proc.rc",
    fuel: Some((4, 3)),
    memory: Some(16),
};

/// The annotated kernels: (kernel, procedure, clauses).
const PROCS: [(&Kernel, &str, usize); 2] = [(&FIR, "main", 12), (&MIX, "mix", 9)];

/// The subject of `proc`'s contract in `src`.
fn subject(name: &str, src: &str, proc: &str) -> Subject {
    let c = contracts::parse(src).unwrap_or_else(|d| panic!("{name}: {d:?}"));
    let k = (c.contracts.iter().find(|k| k.proc.text == proc))
        .unwrap_or_else(|| panic!("{name}: no contract of `{proc}`"));
    c.subject(k).unwrap_or_else(|e| panic!("{name}: {e}"))
}

#[test]
fn array_certificates_are_built_the_same_twice() {
    for (k, proc, clauses) in PROCS {
        let src = source(k.file);
        let (s1, s2) = (subject(k.file, &src, proc), subject(k.file, &src, proc));
        assert_eq!(s1.clauses.len(), clauses, "{proc}");
        let (a, b) = (certificate(proc, &s1, k), certificate(proc, &s2, k));
        assert_eq!(a.query, b.query, "{proc}");
        assert!(a.query.starts_with("(set-logic QF_ABV)"), "{proc}");
        let words = s1.program.vars.len() + k.memory.unwrap_or(0) as usize;
        assert_eq!(a.inputs.len(), words, "{proc}");
    }
}

/// `mix`'s regions end at word 16: a memory of `a` and `b` alone has no
/// room for them, and the certificate is refused, not made over words
/// that read as zero.
#[test]
fn a_memory_without_the_template_regions_is_refused() {
    let sub = subject("mix", &source(MIX.file), "mix");
    let e = spec(&sub, "mix-small", MIX.fuel, Some(8)).expect_err("refused");
    let e = e.to_string();
    assert!(e.contains("the array `dst` (m[8 .. 8 + 4])"), "{e}");
    assert!(spec(&sub, "mix-15", MIX.fuel, Some(15)).is_err());
    assert!(spec(&sub, "mix-16", MIX.fuel, Some(16)).is_ok());
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn array_contracts_are_proved() {
    for (k, proc, _) in PROCS {
        let sub = subject(k.file, &source(k.file), proc);
        let cert = certificate(proc, &sub, k);
        let (outcome, secs) = decide(&cert);
        assert_eq!(outcome, Outcome::Proved, "{proc}");
        println!(
            "spec: {:<20} proved in {secs:>7.3} s ({} clauses, {} arrays, {} bytes)",
            k.file,
            sub.clauses.len(),
            sub.arrays.len(),
            cert.query.len()
        );
    }
}

/// `src`'s contract of `proc` is refuted, and the R-MIR interpreter
/// confirms the counterexample. What it did, the counterexample's entry
/// words and the store's names.
fn refuted(name: &str, src: &str, proc: &str, k: &Kernel) -> (String, Vec<u32>, Vec<String>) {
    let sub = subject(name, src, proc);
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

/// A near miss: kernel `k`'s file with `from` changed to `to`, `proc`'s
/// contract refuted and confirmed on R-MIR.
fn near_miss(k: &Kernel, proc: &str, from: &str, to: &str) -> (String, Vec<u32>, Vec<String>) {
    let src = source(k.file);
    assert!(src.contains(from), "{}: the edit {from:?} applies", k.file);
    let name = format!("{proc}-near {to:?}");
    refuted(&name, &src.replacen(from, to, 1), proc, k)
}

/// `tap < 5` lets `tap == 4` in: `out ^= x[tap]` stops at its bounds
/// check. The `ensures` clause reads `x[tap]`; were its range a premise,
/// that run would be left out and the claim proved.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn fir_array_with_a_bound_one_past_the_end_is_refuted_by_a_stop() {
    let (did, words, names) = near_miss(&FIR, "main", "requires tap < 4", "requires tap < 5");
    assert_eq!(did, "stops with SAssert");
    assert_eq!(word(&words, &names, "tap"), 4, "the index one past `x`");
}

/// `x[4]` is the data-memory word `h[0]`, which the body keeps; but it is
/// past `x`, so the claim must show `4 < 4`, and cannot.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn fir_array_with_an_ensures_element_one_past_the_end_is_refuted() {
    let (did, ..) = near_miss(
        &FIR,
        "main",
        "ensures x[3] == old(x[3])",
        "ensures x[4] == old(x[4])",
    );
    assert!(did.starts_with("ends failing"), "{did}");
}

/// The last tap weighted by `h[2]`, not `h[3]`.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn fir_array_with_a_wrong_tap_weight_is_refuted() {
    let (did, ..) = near_miss(
        &FIR,
        "main",
        "old(x[3]) * old(h[3])",
        "old(x[3]) * old(h[2])",
    );
    assert!(did.starts_with("ends failing"), "{did}");
}

/// `dst[i]` rotated left by 4, not 3.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn mix_with_a_wrong_rotation_is_refuted() {
    let (did, ..) = near_miss(&MIX, "mix", "dst[i] rotl= 3", "dst[i] rotl= 4");
    assert!(did.starts_with("ends failing"), "{did}");
}

/// Run `src` (a program without contracts) on the R-MIR interpreter from
/// `start` (store, then data memory) with its run lines' budget.
fn run_plain(src: &str, start: &[u32]) -> Result<Vec<u32>, String> {
    let program = recant_syntax::parse(src).unwrap_or_else(|d| panic!("{d:?}"));
    let module = recant_mir::lower::lower(&program).unwrap_or_else(|d| panic!("{d:?}"));
    let checked = wf::check(&module).unwrap_or_else(|e| panic!("{e:?}"));
    run(&checked, Dir::Forward, 4, 3, start).map_err(|s| s.name().to_string())
}

/// What the specializer would emit for `call mix(a, a, k)` without L2:
/// `dst` and `src` both `a`.
const MIX_A_A: &str = "k idx tag\narray a[4]\narray b[4]\n\nprocedure mix__a_a_k\n  for i = 0 to 3 do\n    local t = 0 do\n      t <=> a[i];\n      a[i] += (t ^ k) + i;\n      a[i] rotl= 3;\n      t <=> a[i]\n    delocal t = 0\n  rof\n\nprocedure main\n  call mix__a_a_k\n";

/// `call mix(a, a, k)`: refused by L2. The template's regions are
/// disjoint, so its proof says nothing of one array passed twice: the
/// emitted program, run on R-MIR from the first run line's memory, stops
/// at `t`'s `delocal` assertion where the proved template ends.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn mix_with_one_array_passed_twice_is_refused() {
    let src = source(MIX.file);
    let sub = subject("mix", &src, "mix");
    let (outcome, _) = decide(&certificate("mix-alias-template", &sub, &MIX));
    assert_eq!(outcome, Outcome::Proved, "the template ends");
    let aliased = src.replacen("call mix(a, b, k);", "call mix(a, a, k);", 1);
    let ds = contracts::parse(&aliased).expect_err("the call is refused");
    let hit = ds.iter().any(|d| {
        d.code == Code::AliasedArgument && d.message.contains("`a` is passed more than once")
    });
    assert!(hit, "{ds:?}");
    let start = [0x1234_5678, 2, 0, 0, 0, 0, 0, 1, 2, 3, 4, 10, 20, 30, 40];
    assert_eq!(run_plain(MIX_A_A, &start), Err("SAssert".to_string()));
}

/// `bump` adds to the declared array `a`; `p` reaches `a` only through
/// `bump`, and its contract (on its parameters alone) holds on its
/// template, whose region `d` (m[8..12]) is apart from `a`.
const HELPER: &str = "k\narray a[4]\narray b[4]\n\nprocedure bump(x)\n  a[0] += x\n\nprocedure p(array d[4], key)\n  ensures d[0] == old(d[0])\n  ensures key == old(key)\n  call bump(key)\n\nprocedure main\n  call p(b, k)\n";

/// The template run of `p`: loop-free, `a`, `b` and the region of `d`.
const HELPER_RUN: Kernel = Kernel {
    file: "",
    fuel: None,
    memory: Some(12),
};

/// `call p(a, k)`: L2 refuses it (`bump` reads `a`). Without the guard
/// the specializer would emit `bump__k` and `p__a_k`; that program, run
/// on R-MIR, changes `a[0]`, the word `d[0]` the proved template keeps.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_declared_array_read_by_a_helper_cannot_be_passed_to_its_caller() {
    let sub = subject("helper", HELPER, "p");
    let (outcome, secs) = decide(&certificate("helper-template", &sub, &HELPER_RUN));
    assert_eq!(outcome, Outcome::Proved, "the template keeps `d`");
    println!("spec: {:<44} proved in {secs:>7.3} s", "helper-template");
    let aliased = HELPER.replace("call p(b, k)", "call p(a, k)");
    let ds = contracts::parse(&aliased).expect_err("the call is refused");
    let hit = ds.iter().any(|d| {
        d.code == Code::AliasedArgument
            && d.message
                .contains("aliases declared array `a` referenced in `p`")
    });
    assert!(hit, "{ds:?}");
    let emitted = "k\narray a[4]\narray b[4]\n\nprocedure bump__k\n  a[0] += k\n\nprocedure p__a_k\n  call bump__k\n\nprocedure main\n  call p__a_k\n";
    let start = [5, 0, 1, 2, 3, 4, 0, 0, 0, 0];
    let end = run_plain(emitted, &start).expect("the run ends");
    assert_eq!(end[2], 6, "the aliased call changes `a[0]` (`d[0]`)");
}

/// `old(a[k])` reads `k` at entry, so after `k += 1` it is `a[0]`; the
/// same clause with `a[1]` is refuted.
const OLD_INDEX: &str =
    "k\narray a[2]\n\nprocedure main\n  requires k == 0\n  ensures old(a[k]) == a[0]\n  k += 1\n";

/// The run of `OLD_INDEX`: loop-free, the two words of `a`.
const OLD_RUN: Kernel = Kernel {
    file: "",
    fuel: None,
    memory: Some(2),
};

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn old_reads_the_index_at_entry() {
    let sub = subject("old-index", OLD_INDEX, "main");
    let (outcome, secs) = decide(&certificate("old-index", &sub, &OLD_RUN));
    assert_eq!(outcome, Outcome::Proved);
    println!("spec: {:<44} proved in {secs:>7.3} s", "old-index");
    let src = OLD_INDEX.replace("== a[0]", "== a[1]");
    let (did, ..) = refuted("old-index-exit", &src, "main", &OLD_RUN);
    assert!(did.starts_with("ends failing"), "{did}");
}
