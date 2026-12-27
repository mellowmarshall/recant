//! `poly1305::mul_mod` (#998, slice S1 of #962) on its real program, the
//! RV32IM IR of the whole `recant-workloads` library: both readers fold
//! its loop of five blocks apart (`recant_lift::trip_fold`,
//! `recant_smt::llvm_trip_fold`, no code shared) to the same text, read
//! its 64-bit words of `%t` and its two-word return slot, and the checker
//! reads its 25 run-time products as two-word groups. The near misses are
//! refused by name by both readers, each IR mutant's lifted program is
//! refused by `lift-struct` by name, and the certificates are
//! deterministic. On live Z3 the two-word lemmas (the run-time product's
//! with its plan), `lift-struct` and `lift-mem` prove; each IR mutant is
//! refuted by `lift-sim`, and each group with one instruction changed
//! (the product's cross terms, its products of other words or halves, its
//! column carry, the wrap's `* 5`, a sum's carry) is refuted.
//!
//! **Whole run (#1237):** the real program's whole-run `lift` and
//! `lift-sim` run its two-word groups as their effect
//! (`recant_smt::rmir_wide`: 62 walks of 79 groups, 97 outputs, each walk
//! run as its effect) and prove on live Z3 5.3.3 with the structural
//! check's lemmas. Before, both were undecided at the attempt limit and at
//! the long limit (`solver::LONG_RLIMIT`: 3,059 s and 1,307 s cold): the 25
//! products of free 64-bit words in one claim. With the real lift's
//! groups, a program with a walk's shift changed and one with a result's
//! copy changed are refuted by both, and `lift` with its two-word `add`
//! lemma replaced by a refuted one is not proved.
//!
//! **Products of other words (#1006):** a group whose `t22` is
//! `a.hi * b.hi` (for `a.hi * b.lo`) once proved, since the plan's
//! instances named the group's own products; they now name the products
//! of the operand words (`lift_two64_mul::instances`), and such groups
//! are refuted.

#[path = "../../../recant-lift/tests/support/mul_mod_ir.rs"]
mod mul_mod_ir;

use crate::key_gen::key_gen_ir;
use crate::support::z3;
use recant_ast::ast::ExprKind;
use recant_lift::Lifted;
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::cert_cache::Cache;
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Arg, Func, Kind};
use recant_smt::llvm_two64::Group;
use recant_smt::rmir_div::Chains;
use recant_smt::{lift_mem, lift_struct, lift_two64, llvm_trip_fold, rmir_wide, sim_lift, solver};

const NAME: &str = "poly1305::mul_mod";

fn ir() -> &'static str {
    mul_mod_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

/// The checker's reading and the lifted program of `mul_mod` in `ir`.
fn both(ir: &str) -> (Func, Lifted) {
    let sym = mul_mod_ir::symbol(ir);
    let f = llvm_ir::read(ir, &sym).unwrap_or_else(|e| panic!("checker: {e}"));
    let l = recant_lift::lift(ir, &sym).unwrap_or_else(|e| panic!("lifter: {e}"));
    (f, l)
}

/// The certificates of `l` against `f`: the two-word lemmas, then
/// `lift-struct`, the whole-run `lift`, `lift-mem` and `lift-sim`.
fn certificates(f: &Func, l: &Lifted) -> Vec<Certificate> {
    let c = l.checked().expect("checked");
    let mut out = lift_two64::lemmas(f).expect("two-word lemmas");
    out.extend([
        lift_struct::certificate(f, l, NAME).expect("lift-struct"),
        cert_lift::lift(f, &c, &Io::of(l), NAME).expect("whole-run lift"),
        lift_mem::wrapper(f, l, NAME).expect("lift-mem"),
        sim_lift::lift(f, l, NAME).expect("lift-sim"),
    ]);
    out
}

/// The inlined lines of `mul_mod` (the inliners agree), numbered after
/// the `define` line, and the two folds of them.
type Folds = (
    Result<Option<Vec<(usize, String)>>, String>,
    Result<Option<Vec<(usize, String)>>, String>,
);

fn folds(ir: &str) -> Folds {
    let sym = mul_mod_ir::symbol(ir);
    let lifter = recant_lift::inlined(ir, &sym).map_err(|(n, e)| format!("line {n}: {e}"));
    let checker = recant_smt::llvm_inline::inlined(ir, &sym);
    assert_eq!(lifter, checker, "the inliners agree");
    let lines = checker.expect("inlines");
    let head = lines[0].clone();
    let numbered: Vec<(usize, String)> = (2..).zip(lines[1..].iter().cloned()).collect();
    let lifter = recant_lift::trip_fold::fold(&head, &numbered)
        .map_err(|(n, why)| format!("line {n}: {why}"));
    (lifter, llvm_trip_fold::fold(&head, &numbered, true))
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_mul_mod_folds_alike_and_reads_in_both_readers() {
    let (lifter, checker) = folds(ir());
    assert_eq!(lifter, checker, "the folds agree");
    let folded = checker.expect("folds").expect("the loop of five blocks");
    let count = |p: &str| folded.iter().filter(|(_, l)| l.contains(p)).count();
    assert_eq!(count(":"), 1, "one block");
    assert_eq!(count(" = phi "), 0);
    assert_eq!(count("call void @_R"), 0, "`carry` inlined");
    // 25 products h[i] r[j]; 10 terms of i + j >= 5 times 5; `carry`'s c * 5
    assert_eq!(count(" = mul i64 "), 25 + 10);
    assert_eq!(count(" = mul nuw nsw i64 "), 1);
    assert_eq!(count("store i64 "), 25 + 5);
    let (f, l) = both(ir());
    assert_eq!(f.blocks.len(), 1);
    assert_eq!(f.rets, vec![32; 10], "ten result words");
    assert_eq!(l.outputs.len(), 10);
    let products = f.groups.iter().filter(|g| runtime_mul(g)).count();
    assert_eq!(products, 25, "the run-time products");
    let mut names: Vec<String> = lift_two64::lemmas(&f)
        .expect("lemmas")
        .iter()
        .map(|c| c.name.clone())
        .collect();
    names.sort();
    // one lemma per form of each rule
    let want = ["add", "add", "add", "and", "lshr", "mul", "mul"];
    assert_eq!(names, want.map(|r| format!("lift-rule two-word {r}")));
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

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_mul_mod_near_misses_are_refused_by_name_by_both_readers() {
    let ir = ir();
    let sym = mul_mod_ir::symbol(ir);
    for nm in mul_mod_ir::near_misses(ir) {
        let e = llvm_ir::read(&nm.ir, &sym).expect_err(nm.what);
        assert!(e.contains(nm.names), "{}: {e}", nm.what);
        let e = recant_lift::lift(&nm.ir, &sym)
            .expect_err(nm.what)
            .to_string();
        assert!(e.contains(nm.names), "{} (lifter): {e}", nm.what);
    }
}

/// Is `g` a product of two values (no constant operand)?
fn runtime_mul(g: &Group) -> bool {
    matches!(&g.wide.kind, Kind::Bin { op, a: Arg::Local(_), b: Arg::Local(_), .. } if op == "mul")
}

/// The first group of `f` that `pick` takes, with `change` on its word
/// `v.<word>`.
fn wrong(f: &Func, pick: &dyn Fn(&Group) -> bool, word: &str, change: &dyn Fn(&mut Kind)) -> Group {
    let mut g = f.groups.iter().find(|g| pick(g)).expect("a group").clone();
    let v = g.wide.name.clone().expect("named");
    let want = format!("{v}.{word}");
    let i = g
        .words
        .iter_mut()
        .find(|i| i.name.as_deref() == Some(want.as_str()))
        .unwrap_or_else(|| panic!("no {want}"));
    change(&mut i.kind);
    g
}

/// `k` with its operand `which` (0 or 1) the other word of the same value.
fn other_word(which: usize) -> impl Fn(&mut Kind) {
    move |k: &mut Kind| {
        if let Kind::Bin { a, b, .. } = k
            && let Arg::Local(n) = [a, b][which]
        {
            *n = match (n.strip_suffix(".lo"), n.strip_suffix(".hi")) {
                (Some(v), _) => format!("{v}.hi"),
                (_, Some(v)) => format!("{v}.lo"),
                _ => panic!("`{n}` is not a word"),
            };
        }
    }
}

/// `k` with its operand `which` the value `to`.
fn operand(which: usize, to: &'static str) -> impl Fn(&mut Kind) {
    move |k: &mut Kind| {
        if let Kind::Bin { a, b, .. } = k
            && let Arg::Local(n) = [a, b][which]
        {
            let v = n.rsplit_once('.').map_or("", |(v, _)| v);
            *n = format!("{v}.{to}");
        }
    }
}

/// Groups of `mul_mod` with one instruction changed.
fn wrong_groups(f: &Func) -> Vec<(&'static str, Group)> {
    let by_five =
        |g: &Group| matches!(&g.wide.kind, Kind::Bin { op, b: Arg::Int(5), .. } if op == "mul");
    let sum = |g: &Group| matches!(&g.wide.kind, Kind::Bin { op, .. } if op == "add");
    let op = |o: &'static str| {
        move |k: &mut Kind| {
            if let Kind::Bin { op, .. } = k {
                *op = o.into();
            }
        }
    };
    vec![
        (
            "a product without its cross term a.lo * b.hi",
            wrong(f, &runtime_mul, "hi", &|k| {
                if let Kind::Bin { b, .. } = k {
                    *b = Arg::Int(0);
                }
            }),
        ),
        (
            "a.hi * b.hi for the cross term a.hi * b.lo",
            wrong(f, &runtime_mul, "t22", &other_word(1)),
        ),
        (
            "a.hi * b.hi for the cross term a.lo * b.hi",
            wrong(f, &runtime_mul, "t23", &other_word(0)),
        ),
        (
            "a.lo * b.lo for the cross term a.hi * b.lo",
            wrong(f, &runtime_mul, "t22", &other_word(0)),
        ),
        (
            "a.hi for a.lo in the low halves",
            wrong(f, &runtime_mul, "t1", &other_word(0)),
        ),
        (
            "the halves' product t1 * t4 for t1 * t3",
            wrong(f, &runtime_mul, "t5", &operand(1, "t4")),
        ),
        (
            "a product without its column's carry",
            wrong(f, &runtime_mul, "t18", &op("shl")),
        ),
        (
            "the wrap's * 5 without its carry",
            wrong(f, &by_five, "t5", &op("shl")),
        ),
        (
            "a sum's carry signed",
            wrong(f, &sum, "t1", &|k| {
                if let Kind::Icmp { pred, .. } = k {
                    *pred = "slt".into();
                }
            }),
        ),
    ]
}

/// Decide `c` on Z3 in `cache`.
fn live(cache: &Cache, c: &Certificate) -> cert::Verdict {
    cert::prove_in(&z3(), cache, c, solver::ATTEMPT_RLIMIT).expect("the solver runs")
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_mul_mod_certificates_prove_with_z3() {
    let (f, l) = both(ir());
    let cache = Cache::standard();
    for c in recant_smt::lift_two64_mul::lemmas()
        .into_iter()
        .chain(certificates(&f, &l))
    {
        let v = live(&cache, &c);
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

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_mul_mod_mutants_are_refused_by_lift_struct() {
    let ir = ir();
    let (f, _) = both(ir);
    let want = [
        "`%u4._24.1.t3`: not its rule mul's instance",
        "`%p.3.t1`: not its rule and's instance",
        "`%u1.14.lo`: not its rule add's instance",
    ];
    for ((what, m), want) in mul_mod_ir::mutants(ir).into_iter().zip(want) {
        let (_, l) = both(&m);
        let e = lift_struct::certificate(&f, &l, what).expect_err("lift-struct refuses");
        assert!(e.contains(want), "{what}: {e}");
    }
}

/// Refute `c` on live Z3 in `cache`: as one query, else one check per
/// claim (`cert_split`).
fn refuted(cache: &Cache, what: &str, c: &Certificate) {
    let mut v = live(cache, c);
    if !matches!(v.outcome, Outcome::Refuted(_)) {
        v = recant_smt::cert_split::prove_in(&z3(), cache, c, solver::ATTEMPT_RLIMIT)
            .expect("one check per claim");
    }
    let shown: String = format!("{:?}", v.outcome).chars().take(48).collect();
    println!(
        "{NAME} {what}: {shown} in {:.3} s, rlimit {}",
        v.secs, v.rlimit
    );
    assert!(
        matches!(v.outcome, Outcome::Refuted(_)),
        "{what}: {:?}",
        v.outcome
    );
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_mul_mod_mutants_and_wrong_groups_are_refuted_with_z3() {
    let ir = ir();
    let (f, _) = both(ir);
    let cache = Cache::standard();
    for (what, m) in mul_mod_ir::mutants(ir) {
        let (_, l) = both(&m);
        let c = sim_lift::lift(&f, &l, what).expect("lift-sim built");
        refuted(&cache, what, &c);
    }
    for (what, g) in wrong_groups(&f) {
        refuted(&cache, what, &lift_two64::lemma(&g).expect("built"));
    }
}

/// The certificate `a` built again as `b`: the same query and lemmas.
fn same_cert(a: &Certificate, b: &Certificate) {
    assert_eq!(a.query, b.query, "{} is deterministic", a.name);
    let q = |c: &Certificate| c.lemmas.iter().map(|m| m.query.clone()).collect::<Vec<_>>();
    assert_eq!(q(a), q(b), "{}: its lemmas are deterministic", a.name);
}

/// The two-word groups of `mul_mod` are kept, each walk runs as its
/// effect in `lift` and in `lift-sim` (the uncompute half of `lift` folds
/// back word by word, one block after the copies, so no walk is undone as
/// its effect), each certificate carries the check's lemmas once, and no
/// group of a lift the structural check refuses runs as its effect.
#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_mul_mod_groups_run_as_their_effect() {
    let ir = ir();
    let (f, l) = both(ir);
    let checked = l.checked().expect("checked");
    let d = Chains::of(&f, &l).expect("the groups");
    let w = d.wide().expect("two-word groups");
    assert_eq!(f.groups.len(), 79, "two-word groups");
    assert_eq!(
        (d.len(), w.len(), w.outputs()),
        (0, 62, 97),
        "walks, outputs"
    );
    let lift = cert_lift::lift_with(&f, &checked, &Io::of(&l), NAME, Some(&d)).expect("lift");
    assert_eq!((w.runs(), w.undone()), (62, 0), "lift: walks run");
    let d = Chains::of(&f, &l).expect("the groups");
    let sim = sim_lift::lift_with(&f, &l, NAME, Some(&d)).expect("lift-sim");
    let w = d.wide().expect("two-word groups");
    assert_eq!((w.runs(), w.undone()), (62, 0), "lift-sim: walks run");
    same_cert(
        &lift,
        &cert_lift::lift(&f, &checked, &Io::of(&l), NAME).expect("again"),
    );
    same_cert(&sim, &sim_lift::lift(&f, &l, NAME).expect("again"));
    for c in [&lift, &sim] {
        assert!(c.query.contains(rmir_wide::MARK), "{}: marked", c.name);
        assert!(
            c.query.contains("scall.two64_"),
            "{}: the groups' functions",
            c.name
        );
        assert!(
            !c.query.contains("scall.wide128_"),
            "{}: no four-word group",
            c.name
        );
        let names: Vec<&str> = c.lemmas.iter().map(|m| m.name.as_str()).collect();
        assert!(
            names.contains(&"lift-rule two-word mul"),
            "{}: {names:?}",
            c.name
        );
        assert!(
            names.contains(&"lift-rule mul"),
            "{}: the rule lemmas",
            c.name
        );
        let mut queries: Vec<&str> = c.lemmas.iter().map(|m| m.query.as_str()).collect();
        queries.sort_unstable();
        queries.dedup();
        assert_eq!(queries.len(), c.lemmas.len(), "{}: each lemma once", c.name);
    }
    for (what, m) in mul_mod_ir::mutants(ir) {
        let (_, bad) = both(&m);
        assert!(Chains::of(&f, &bad).is_none(), "{what}: a summary");
    }
    let inside = crate::q16_div::shifted(&l, "t1_p_t2");
    assert!(Chains::of(&f, &inside).is_none(), "a walk's shift changed");
}

/// With the real lift's groups, a program with a walk's shift changed (its
/// code no longer the generator's, so it runs as its own code) and one with
/// a result's copy outside every group changed are refuted by `lift` and
/// `lift-sim`; the real `lift` with its two-word `add` lemma replaced by a
/// refuted one (a sum's carry signed) is not proved.
#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_mul_mod_summaries_refute_broken_walks_and_lemmas_with_z3() {
    let (f, l) = both(ir());
    let cache = Cache::standard();
    let broken = [
        (
            "a walk's shift one more",
            crate::q16_div::shifted(&l, "t1_p_t2"),
        ),
        (
            "a result's copy 0",
            crate::q16_div::changed(&l, "out0", &|k| *k = ExprKind::Lit(0)),
        ),
    ];
    for (what, bad) in broken {
        let checked = bad.checked().expect("checked");
        let d = Chains::of(&f, &l).expect("the real lift's groups");
        let lift = cert_lift::lift_with(&f, &checked, &Io::of(&bad), what, Some(&d)).expect("lift");
        refuted(&cache, &format!("{what}: lift"), &lift);
        let d = Chains::of(&f, &l).expect("the real lift's groups");
        let sim = sim_lift::lift_with(&f, &bad, what, Some(&d)).expect("lift-sim");
        refuted(&cache, &format!("{what}: lift-sim"), &sim);
    }
    let checked = l.checked().expect("checked");
    let mut lift = cert_lift::lift(&f, &checked, &Io::of(&l), NAME).expect("lift");
    let sum = |g: &Group| matches!(&g.wide.kind, Kind::Bin { op, .. } if op == "add");
    let good = f.groups.iter().find(|g| sum(g)).expect("a sum");
    let good = lift_two64::lemma(good).expect("the group lemma");
    let at = (lift.lemmas.iter())
        .position(|m| m.query == good.query)
        .expect("attached");
    let (what, wrong) = wrong_groups(&f)
        .into_iter()
        .find(|(w, _)| *w == "a sum's carry signed")
        .expect("the broken sum");
    lift.lemmas[at] = lift_two64::lemma(&wrong).expect("the broken lemma");
    let v = live(&cache, &lift);
    println!(
        "{NAME} lift with `{what}`: {:?} in {:.3} s, rlimit {}",
        v.outcome, v.secs, v.rlimit
    );
    assert!(
        matches!(&v.outcome, Outcome::Unknown(m) if m.contains("Refuted")),
        "{what}: {:?}",
        v.outcome
    );
}
