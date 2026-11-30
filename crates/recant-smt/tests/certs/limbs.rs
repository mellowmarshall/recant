//! `poly1305::limbs` (#1011, slice S3 of #962) on its real program, the
//! RV32IM IR of the whole `recant-workloads` library: both readers lower
//! its `i128` lines apart (`recant_lift::wide128_two`,
//! `recant_smt::llvm_wide128_two`, no code shared) to the same text, read
//! its `u128` argument as four words and its `i64` limbs as two, and the
//! checker keeps its four-word groups (the parameter, three `lshr`, five
//! `trunc`) and its two-word groups. The near misses are refused by name
//! by both readers, and the certificates are deterministic. On live Z3
//! (a cold cache of the test's own, removed at its end) the
//! `lift-wide128` and two-word lemmas, `lift-struct`, the whole-run
//! `lift` and `lift-sim` prove; each IR mutant is refuted by `lift-sim`,
//! and each group with one word changed is refuted by its lemma.
//!
//! **No `lift-mem`:** `limbs` touches no array (its return slot's five
//! `store i64` are its ten result words in both readers), so `lift-mem`,
//! the certificate of a wrapper's moves to and from arrays, refuses it by
//! name; the whole-run `lift` and `lift-sim` cover the result words.

#[path = "../../../recant-lift/tests/support/limbs_ir.rs"]
mod limbs_ir;

use crate::key_gen::key_gen_ir;
use crate::support::z3;
use recant_lift::Lifted;
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::cert_cache::Cache;
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Func, Kind};
use recant_smt::llvm_two64::Group as TwoGroup;
use recant_smt::llvm_wide128::{Group, Op};
use recant_smt::{lift_mem, lift_struct, lift_two64, lift_wide128, sim_lift, solver};

const NAME: &str = "poly1305::limbs";

fn ir() -> &'static str {
    limbs_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

/// The checker's reading and the lifted program of `limbs` in `ir`.
fn both(ir: &str) -> (Func, Lifted) {
    let sym = limbs_ir::symbol(ir);
    let f = llvm_ir::read(ir, &sym).unwrap_or_else(|e| panic!("checker: {e}"));
    let l = recant_lift::lift(ir, &sym).unwrap_or_else(|e| panic!("lifter: {e}"));
    (f, l)
}

/// The certificates of `l` against `f`: the `lift-wide128` and two-word
/// lemmas, then `lift-struct`, the whole-run `lift` and `lift-sim`.
fn certificates(f: &Func, l: &Lifted) -> Vec<Certificate> {
    let c = l.checked().expect("checked");
    let mut out = lift_wide128::lemmas(&f.wide).expect("lift-wide128 lemmas");
    out.extend(lift_two64::lemmas(f).expect("two-word lemmas"));
    out.extend([
        lift_struct::certificate(f, l, NAME).expect("lift-struct"),
        cert_lift::lift(f, &c, &Io::of(l), NAME).expect("whole-run lift"),
        sim_lift::lift(f, l, NAME).expect("lift-sim"),
    ]);
    out
}

fn names(cs: &[Certificate]) -> Vec<String> {
    let mut n: Vec<String> = cs.iter().map(|c| c.name.clone()).collect();
    n.sort();
    n
}

#[test]
fn limbs_lowers_alike_and_reads_in_both_readers() {
    let ir = ir();
    let sym = limbs_ir::symbol(ir);
    let lifter = recant_lift::wide128_two::lowered(ir, &sym)
        .map_err(|(n, e)| format!("line {n}: {e}"))
        .expect("the lifter lowers");
    let checker = recant_smt::llvm_wide128_two::lowered(ir, &sym).expect("the checker lowers");
    assert_eq!(lifter, checker, "the lowered lines agree");
    let count = |p: &str| checker.iter().filter(|(_, l)| l.contains(p)).count();
    assert_eq!(count(" i128 "), 0, "no `i128` line is left");
    assert_eq!(count(" = freeze i32 "), 2 * 5, "five `trunc`s");
    assert_eq!(count("store i64 "), 5);
    let (f, l) = both(ir);
    assert_eq!(f.params.len(), 6, "four words of `v`, two of `top`");
    assert_eq!(f.rets, vec![32; 10], "ten result words");
    assert_eq!(l.outputs.len(), 10);
    let ops: Vec<&Op> = f.wide.iter().map(|g| &g.op).collect();
    let trunc = &Op::Trunc;
    let want = [
        &Op::Param,
        trunc,
        trunc,
        &Op::Lshr(52),
        trunc,
        &Op::Lshr(78),
        trunc,
        &Op::Lshr(104),
        trunc,
    ];
    assert_eq!(ops, want);
    let two: Vec<String> = f.groups.iter().map(|g| op(g).to_string()).collect();
    assert_eq!(two, ["and", "lshr", "and", "and", "and", "shl", "or"]);
    let wide = lift_wide128::lemmas(&f.wide).expect("lemmas");
    let rule = |r: &str| format!("lift-wide128 {r}");
    assert_eq!(
        names(&wide),
        ["lshr", "lshr", "lshr", "param", "trunc"].map(rule)
    );
    let rule = |r: &str| format!("lift-rule two-word {r}");
    let two = lift_two64::lemmas(&f).expect("lemmas");
    assert_eq!(names(&two), ["and", "lshr", "or", "shl"].map(rule));
    let e = lift_mem::wrapper(&f, &l, NAME).expect_err("no array");
    let want = "poly1305::limbs: the reading and the lifted program do not both touch arrays";
    assert!(format!("{e:?}").contains(want), "lift-mem: {e:?}");
    let (a, b) = (certificates(&f, &l), certificates(&f, &l));
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(
            x.query, y.query,
            "{:?} {} is deterministic",
            x.claim, x.name
        );
    }
}

/// The 64-bit operation of two-word group `g`.
fn op(g: &TwoGroup) -> &str {
    match &g.wide.kind {
        Kind::Bin { op, .. } => op,
        _ => "other",
    }
}

#[test]
fn limbs_near_misses_are_refused_by_name_by_both_readers() {
    let ir = ir();
    let sym = limbs_ir::symbol(ir);
    for nm in limbs_ir::near_misses(ir) {
        let e = llvm_ir::read(&nm.ir, &sym).expect_err(nm.what);
        assert!(e.contains(nm.names), "{}: {e}", nm.what);
        let e = recant_lift::lift(&nm.ir, &sym)
            .expect_err(nm.what)
            .to_string();
        assert!(e.contains(nm.names), "{} (lifter): {e}", nm.what);
    }
}

/// The first four-word group of `f` of operation `op`, with `change` on
/// its word `k`.
fn wrong(f: &Func, op: &Op, k: usize, change: impl Fn(&mut Group)) -> Group {
    let mut g = f
        .wide
        .iter()
        .find(|g| g.op == *op)
        .expect("a group")
        .clone();
    assert!(k < g.words.len());
    change(&mut g);
    g
}

/// Groups of `limbs` with one word changed, each refuted by its lemma.
fn wrong_groups(f: &Func) -> Vec<(&'static str, Group)> {
    vec![
        (
            "`v >> 104`'s word 0 shifted by 7",
            wrong(f, &Op::Lshr(104), 0, |g| g.words[0].off = 7),
        ),
        (
            "`v >> 52`'s word 0 without word 2's low bits",
            wrong(f, &Op::Lshr(52), 0, |g| g.words[0].c = 0),
        ),
        (
            "`v >> 78`'s word 1 of `v`'s word 2",
            wrong(f, &Op::Lshr(78), 1, |g| g.words[1].from = "0.w2".into()),
        ),
        (
            "a `trunc`'s high word of `v`'s word 2",
            wrong(f, &Op::Trunc, 1, |g| g.words[1].from = "0.w2".into()),
        ),
        (
            "the parameter's words 1 and 2 swapped",
            wrong(f, &Op::Param, 1, |g| g.words.swap(1, 2)),
        ),
    ]
}

/// A cold cache of the test `test`'s own, removed when dropped.
struct ColdCache(Cache);

impl ColdCache {
    fn new(test: &str) -> ColdCache {
        let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("limbs-cache-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        ColdCache(Cache::at(&dir, &solver::pin()))
    }
}

impl Drop for ColdCache {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.0.dir());
    }
}

/// Decide `c` on live Z3 in `cache`.
fn live(cache: &Cache, c: &Certificate) -> cert::Verdict {
    cert::prove_in(&z3(), cache, c, solver::ATTEMPT_RLIMIT).expect("the solver runs")
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn limbs_certificates_prove_with_z3() {
    let (f, l) = both(ir());
    let cache = ColdCache::new("proved");
    for c in certificates(&f, &l) {
        let v = live(&cache.0, &c);
        println!(
            "{NAME} {:?} {}: {:?} in {:.3} s, rlimit {}",
            c.claim, c.name, v.outcome, v.secs, v.rlimit
        );
        assert!(
            matches!(v.outcome, Outcome::Proved),
            "{}: {:?}",
            c.name,
            v.outcome
        );
    }
}

/// Refute `c` on live Z3 in `cache`.
fn refuted(cache: &Cache, what: &str, c: &Certificate) {
    let v = live(cache, c);
    let shown: String = format!("{:?}", v.outcome).chars().take(48).collect();
    println!("{NAME} {what}: {shown} in {:.3} s", v.secs);
    assert!(
        matches!(v.outcome, Outcome::Refuted(_)),
        "{what}: {:?}",
        v.outcome
    );
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn limbs_mutants_and_wrong_groups_are_refuted_with_z3() {
    let ir = ir();
    let (f, _) = both(ir);
    let cache = ColdCache::new("refuted");
    for (what, m) in limbs_ir::mutants(ir) {
        let (_, l) = both(&m);
        let c = sim_lift::lift(&f, &l, what).expect("lift-sim built");
        refuted(&cache.0, what, &c);
    }
    for (what, g) in wrong_groups(&f) {
        refuted(&cache.0, what, &lift_wide128::lemma(&g).expect("built"));
    }
}
