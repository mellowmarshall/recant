//! `poly1305::mac` (#1017, slice S4 of #962) on its real program, the
//! RV32IM IR of the whole `recant-workloads` library, at its message's
//! capacity 16: both readers inline `limbs` and `mul_mod` (its `%t` moved
//! to the entry block), read its `i128` lines as four words beside
//! two-word `i64` values and the message slice, its local arrays across
//! blocks and `%b` as 17 byte cells, apart (`recant_lift::wide128_arith`,
//! `recant_smt::llvm_wide128_arith`, no code shared), to the same text.
//! The checker keeps a four-word group per `i128` line (the new `zext`,
//! `shl`, `or` and `add`) and a two-word group per `i64` line. The near
//! misses are refused by name by both readers, each IR mutant's lifted
//! program is refused by `lift-struct` by name, and the certificates are
//! deterministic. On live Z3 (a cold cache of the test's own, removed at
//! its end) every `lift-wide128` lemma, the two-word lemmas with the
//! product plan's (#1006), `lift-struct` (every rule, loop-bound and
//! group lemma it rests on) and `lift-mem` prove; each group with one
//! word changed (a dropped carry, a shift by 103, an `or` or a `zext` of
//! the wrong word) is refuted.
//!
//! **Not decided, so not proved:** the whole-run `lift-sim` (one query
//! of 64.6 MB: `mul_mod`'s 25 products of free 64-bit words with the
//! block loop and the tag around them). On Z3 5.3.3 at the attempt limit
//! (#1017, cold cache) 11 of its parts were `unknown`, then the solver ran
//! out of memory after about 10 minutes; as for `mul_mod` (#1007), the
//! test does not run it. The checker's whole-run `lift` takes no loop
//! (`llvm_walk`: a cycle no cut point breaks), so `lift-struct`, with the
//! group, rule and loop-bound lemmas it rests on, is the whole-function
//! certificate, and `lift-mem` covers the moves to and from the arrays.
//!
//! At Baseline A's capacity 34 (#962 S5: RFC 8439 §2.5.2's 34-byte
//! message, three iterations of the block loop) both readers read `mac`
//! again and, on live Z3 (Tier 3, a cold cache of its own), every
//! `lift-wide128` and two-word lemma, `lift-struct` and `lift-mem` prove.
//! The whole-run `lift` and `lift-sim` stand as at capacity 16: `lift`
//! takes no loop, and `lift-sim` (three times the block loop's products)
//! is not run.
//!
//! **Trusted, not a lemma:** the local arrays' reading across blocks
//! (`llvm_alloca_region`), the byte cells (`llvm_alloca_cells`) and the
//! two-word `phi` (`llvm_two64_phi`) are the checker's reading of the
//! function, as #503's and #722's local arrays are; `lift-struct` and
//! `lift-mem` prove the lifted program against that reading.

#[path = "../../../recant-lift/tests/support/mac_ir.rs"]
mod mac_ir;

use crate::key_gen::key_gen_ir;
use crate::support::z3;
use recant_lift::Lifted;
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::cert_cache::Cache;
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Func};
use recant_smt::llvm_wide128::{Group, Op};
use recant_smt::{lift_mem, lift_struct, lift_two64, lift_wide128, solver};

const NAME: &str = "poly1305::mac";

fn ir() -> &'static str {
    mac_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

/// The checker's reading and the lifted program of `mac` in `ir`.
fn both(ir: &str) -> (Func, Lifted) {
    both_at(ir, &mac_ir::SLICES)
}

/// [`both`] at the slice capacities `slices`.
fn both_at(ir: &str, slices: &[(&str, u32)]) -> (Func, Lifted) {
    let sym = mac_ir::symbol(ir);
    let f = llvm_ir::read_with(ir, &sym, slices).unwrap_or_else(|e| panic!("checker: {e}"));
    let l = recant_lift::lift_with(ir, &sym, slices).unwrap_or_else(|e| panic!("lifter: {e}"));
    (f, l)
}

/// The certificates of `l` against `f` proved live: the `lift-wide128`
/// lemmas, the two-word lemmas, the product plan's, `lift-struct` and
/// `lift-mem`.
fn certificates(f: &Func, l: &Lifted) -> Vec<Certificate> {
    let mut out = lift_wide128::lemmas(&f.wide).expect("lift-wide128 lemmas");
    out.extend(lift_two64::lemmas(f).expect("two-word lemmas"));
    out.extend(recant_smt::lift_two64_mul::lemmas());
    out.extend([
        lift_struct::certificate(f, l, NAME).expect("lift-struct"),
        lift_mem::wrapper(f, l, NAME).expect("lift-mem"),
    ]);
    out
}

fn names(cs: &[Certificate]) -> Vec<String> {
    let mut n: Vec<String> = cs.iter().map(|c| c.name.clone()).collect();
    n.sort();
    n
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_mac_lowers_alike_and_reads_in_both_readers() {
    let ir = ir();
    let sym = mac_ir::symbol(ir);
    let lifter = recant_lift::wide128_arith::lowered(ir, &sym)
        .map_err(|(n, e)| format!("line {n}: {e}"))
        .expect("the lifter lowers");
    let checker = recant_smt::llvm_wide128_arith::lowered(ir, &sym).expect("the checker lowers");
    assert_eq!(lifter, checker, "the lowered lines agree");
    let count = |p: &str| checker.iter().filter(|(_, l)| l.contains(p)).count();
    assert_eq!(count(" i128 "), 0, "no `i128` line is left");
    assert_eq!(count(" alloca "), 0, "no local array is left");
    assert_eq!(
        count(" = phi i64 "),
        10,
        "`%h`'s five words at the loop and after it"
    );
    assert_eq!(count(" = phi i8 "), 17, "`%b`'s cells at the byte loop");
    assert_eq!(
        count(" = select i1 %cell."),
        2 * 17,
        "two run-time byte stores"
    );
    let (f, l) = both(ir);
    assert_eq!(f.params.len(), 9, "the length, then the key's eight words");
    assert_eq!(f.rets, [32; 4], "the tag's four words");
    assert_eq!(l.inputs, [32; 9], "the length, then the key's eight words");
    let ops: Vec<&str> = f
        .wide
        .iter()
        .map(|g| match g.op {
            Op::Zext => "zext",
            Op::Sext => "sext",
            Op::Mul(_) => "mul",
            Op::Shl(_) => "shl",
            Op::Or(_) => "or",
            Op::Add(_) => "add",
            Op::Load => "load",
            Op::Store => "store",
            Op::And(_) => "and",
            Op::Lshr(_) => "lshr",
            Op::Ashr(_) => "ashr",
            Op::LshrVar(_) => "lshr_var",
            Op::AshrVar(_) => "ashr_var",
            Op::Trunc => "trunc",
            Op::Trunc32 => "trunc32",
            Op::Sext32 => "sext32",
            Op::MulPair(_) => "mul_pair",
            Op::MulU64Pair(_) => "mul_u64_pair",
            Op::AddConst(_) => "add_const",
            Op::IcmpUlt(_) => "icmp_ult",
            Op::Param => "param",
            Op::Sub(_) => "sub",
            Op::Icmp(..) => "icmp",
            Op::Select(..) => "select",
            Op::Zext32 => "zext32",
            Op::Zext1 => "zext1",
            Op::MulGen(_) => "mul_gen",
            Op::SubFrom(_) => "sub_from",
            Op::Sdiv(_) => "sdiv",
            Op::SdivGen(_) => "sdiv4",
            Op::Freeze => "freeze",
            Op::Abs => "abs",
        })
        .collect();
    let new: Vec<&str> = ops
        .iter()
        .copied()
        .filter(|o| ["zext", "shl", "or", "add"].contains(o))
        .collect();
    let mut want = vec!["zext"];
    for _ in 0..4 {
        want.extend(["zext", "shl", "or"]);
    }
    want.push("add");
    assert_eq!(new, want, "the tag's lines in order");
    let wide = names(&lift_wide128::lemmas(&f.wide).expect("lemmas"));
    let rule = |r: &str| format!("lift-wide128 {r}");
    let mut expect: Vec<String> = [
        "add", "and", "load", "lshr", "lshr", "lshr", "or", "shl", "shl", "shl", "shl", "store",
        "trunc", "zext",
    ]
    .map(rule)
    .to_vec();
    expect.sort();
    assert_eq!(wide, expect, "one lemma per distinct query");
    let two = lift_two64::lemmas(&f).expect("lemmas");
    let mut rules: Vec<String> = two.iter().map(|c| c.name.clone()).collect();
    rules.sort();
    rules.dedup();
    let rule = |r: &str| format!("lift-rule two-word {r}");
    let want = ["add", "and", "lshr", "mul", "or", "shl", "sub", "zext"].map(rule);
    assert_eq!(rules, want);
    let e = cert_lift::lift(&f, &l.checked().expect("checked"), &Io::of(&l), NAME)
        .expect_err("the whole-run `lift` takes no loop");
    assert!(format!("{e:?}").contains("no cut point breaks"), "{e:?}");
    let (a, b) = (certificates(&f, &l), certificates(&f, &l));
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(
            x.query, y.query,
            "{:?} {} is deterministic",
            x.claim, x.name
        );
        assert_eq!(x.lemmas.len(), y.lemmas.len(), "{}", x.name);
    }
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_mac_near_misses_are_refused_by_name_by_both_readers() {
    let ir = ir();
    let sym = mac_ir::symbol(ir);
    for nm in mac_ir::near_misses(ir) {
        let e = llvm_ir::read_with(&nm.ir, &sym, &mac_ir::SLICES).expect_err(nm.what);
        assert!(e.contains(nm.names), "{}: {e}", nm.what);
        let e = recant_lift::lift_with(&nm.ir, &sym, &mac_ir::SLICES)
            .expect_err(nm.what)
            .to_string();
        assert!(e.contains(nm.names), "{} (lifter): {e}", nm.what);
    }
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_mac_byte_loop_with_no_counter_is_read_by_the_checker_and_refused_by_the_lifter() {
    // a bound is the lifter's claim (its lemma decides it): the checker
    // reads every loop, the lifter states no bound for this one
    let ir = mac_ir::unbounded(ir());
    let sym = mac_ir::symbol(&ir);
    llvm_ir::read_with(&ir, &sym, &mac_ir::SLICES).expect("the checker reads it");
    let e = recant_lift::lift_with(&ir, &sym, &mac_ir::SLICES)
        .expect_err("no bound")
        .to_string();
    assert!(
        e.contains("with no trip-count bound the lifter can state"),
        "{e}"
    );
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_mac_mutants_are_refused_by_lift_struct() {
    let ir = ir();
    let (f, _) = both(ir);
    for (what, m) in mac_ir::mutants(ir) {
        let (_, l) = both(&m);
        let e = lift_struct::certificate(&f, &l, what).expect_err("lift-struct refuses");
        assert!(e.starts_with(what), "{what}: {e}");
    }
}

/// The `n`-th four-word group of `f` that `pick` takes, with `change`.
fn wrong(f: &Func, pick: impl Fn(&Group) -> bool, n: usize, change: impl Fn(&mut Group)) -> Group {
    let mut g = f
        .wide
        .iter()
        .filter(|g| pick(g))
        .nth(n)
        .expect("a group")
        .clone();
    change(&mut g);
    g
}

/// Groups of `mac` with one word changed, each refuted by its lemma.
fn wrong_groups(f: &Func) -> Vec<(&'static str, Group)> {
    let add = |g: &Group| matches!(g.op, Op::Add(_));
    let or = |g: &Group| matches!(g.op, Op::Or(_));
    let top = |g: &Group| g.op == Op::Shl(104);
    let zext = |g: &Group| g.op == Op::Zext;
    vec![
        (
            "the sum's word 1 without the carry out of word 0",
            wrong(f, add, 0, |g| g.words[1].c = 0),
        ),
        (
            "the sum's word 3 without its carry in",
            wrong(f, add, 0, |g| g.words[3].c = 0),
        ),
        (
            "`h4 << 104`'s word 3 shifted by 7 (`<< 103`)",
            wrong(f, top, 0, |g| g.words[3].off = 7),
        ),
        (
            "an `or`'s word 1 of its first operand's word 0",
            wrong(f, or, 0, |g| g.words[1].from = g.words[0].from.clone()),
        ),
        (
            "an `or`'s word 2 of its second operand's word 1",
            wrong(f, or, 1, |g| g.words[2].off = 1),
        ),
        (
            "a `zext`'s word 1 of the low word",
            wrong(f, zext, 0, |g| g.words[1].from = g.words[0].from.clone()),
        ),
        (
            "a `zext`'s word 2 a copy of the high word",
            wrong(f, zext, 1, |g| g.words[2].off = 0),
        ),
    ]
}

/// Decide `c` on Z3 in `cache`.
fn live(cache: &Cache, c: &Certificate) -> cert::Verdict {
    cert::prove_in(&z3(), cache, c, solver::ATTEMPT_RLIMIT).expect("the solver runs")
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_mac_certificates_prove_with_z3() {
    let (f, l) = both(ir());
    let cache = Cache::standard();
    let certs = certificates(&f, &l);
    let verdicts = recant_smt::cert_par::each(&certs, |c| {
        let v = live(&cache, c);
        println!(
            "{NAME} {:?} {} ({} lemmas): {:?} in {:.3} s, rlimit {}",
            c.claim,
            c.name,
            c.lemmas.len(),
            v.outcome,
            v.secs,
            v.rlimit
        );
        (c.name.clone(), v.outcome)
    });
    for (name, outcome) in verdicts {
        assert!(matches!(outcome, Outcome::Proved), "{name}: {outcome:?}");
    }
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_mac_at_capacity_34_certificates_prove_with_z3() {
    let (f, l) = both_at(ir(), &mac_ir::RFC_SLICES);
    assert_eq!(f.params.len(), 9, "the length, then the key's eight words");
    assert_eq!(f.rets, [32; 4], "the tag's four words");
    assert_eq!(l.inputs, [32; 9], "the length, then the key's eight words");
    let w = l.memory.as_ref().expect("`mac` reads `%key` and `%msg.0`");
    let arrays: Vec<(&str, u32)> = w
        .memory
        .arrays
        .iter()
        .map(|a| (a.param.as_str(), a.bytes))
        .collect();
    assert_eq!(arrays, [("key", 32), ("msg.0", mac_ir::RFC_CAP)]);
    let e = cert_lift::lift(&f, &l.checked().expect("checked"), &Io::of(&l), NAME)
        .expect_err("the whole-run `lift` takes no loop");
    assert!(format!("{e:?}").contains("no cut point breaks"), "{e:?}");
    let cache = Cache::standard();
    let certs = certificates(&f, &l);
    let start = std::time::Instant::now();
    let verdicts = recant_smt::cert_par::each(&certs, |c| {
        let v = live(&cache, c);
        println!(
            "{NAME} at 34 {:?} {} ({} lemmas): {:?} in {:.3} s, rlimit {}",
            c.claim,
            c.name,
            c.lemmas.len(),
            v.outcome,
            v.secs,
            v.rlimit
        );
        (c.name.clone(), v.outcome)
    });
    println!(
        "{NAME} at 34: {} certificates in {:.1} s",
        certs.len(),
        start.elapsed().as_secs_f64()
    );
    for (name, outcome) in verdicts {
        assert!(matches!(outcome, Outcome::Proved), "{name}: {outcome:?}");
    }
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_mac_wrong_groups_are_refuted_with_z3() {
    let (f, _) = both(ir());
    let cache = Cache::standard();
    for (what, g) in wrong_groups(&f) {
        let c = lift_wide128::lemma(&g).expect("built");
        let v = live(&cache, &c);
        let shown: String = format!("{:?}", v.outcome).chars().take(48).collect();
        println!("{NAME} {what}: {shown} in {:.3} s", v.secs);
        assert!(
            matches!(v.outcome, Outcome::Refuted(_)),
            "{what}: {:?}",
            v.outcome
        );
    }
}
