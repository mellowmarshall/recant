//! The two-word 64-bit division by a constant (#498,
//! `recant_smt::llvm_two64_div`, `recant_smt::lift_two64_div`) on the
//! checker's own reading of the real program `q16::wrap_angle` (the
//! workloads crate's `q16.rs`): its `sdiv`, `srem` and `ashr 63` read as
//! their groups, every lift certificate built with the group lemmas and
//! (with Z3) proved, the reading pinned against `bvsdiv`/`bvsrem` at 8
//! bits, and the near misses refused or refuted by name (the lifter's
//! twins are in recant-lift's `tests/two64_div.rs`).

use crate::support::two64_div_ir::{self, PATH};
use crate::support::{ir, prove, z3};
use recant_lift::Lifted;
use recant_smt::cert::{Certificate, Outcome};
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Arg, Func, Kind};
use recant_smt::llvm_two64::{self, Group, REFUSED};
use recant_smt::model::Val;
use recant_smt::{lift_struct, lift_two64, lift_two64_div, sim_lift};

/// The crate `workloads` of `q16.rs` alone, compiled once.
fn q16_ir() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        two64_div_ir::compiled(
            env!("CARGO_MANIFEST_DIR"),
            env!("CARGO_TARGET_TMPDIR"),
            ir::compile_crate_host,
        )
    })
}

fn sym() -> String {
    llvm_ir::defines(q16_ir())
        .into_iter()
        .find(|s| crate::support::demangled(s) == PATH)
        .unwrap_or_else(|| panic!("no {PATH}"))
}

fn both() -> (Func, Lifted) {
    let f = llvm_ir::read(q16_ir(), &sym()).unwrap_or_else(|e| panic!("{e}"));
    let l = recant_lift::lift(q16_ir(), PATH).unwrap_or_else(|e| panic!("{e}"));
    (f, l)
}

/// The group lemmas of `wrap_angle` (one per distinct query: two `add`s,
/// of a constant and of two values).
const RULES: [&str; 7] = [
    "lift-rule two-word add",
    "lift-rule two-word add",
    "lift-rule two-word ashr",
    "lift-rule two-word sdiv by a constant",
    "lift-rule two-word sext",
    "lift-rule two-word srem by a constant",
    "lift-rule two-word trunc",
];

/// The plan's lemmas of each division, in order.
const PLAN: [&str; 5] = [
    "lift-rule two-word division plan stage",
    "lift-rule two-word division plan chain of",
    "lift-rule two-word division plan signs of",
    "lift-rule two-word division plan ring",
    "lift-rule two-word division plan core",
];

/// The checker reads `wrap_angle`'s seven 64-bit instructions as their
/// groups, builds each group lemma (each division with the plan's four
/// lemmas), and builds every lift certificate with them.
#[test]
fn the_checker_reads_the_division_and_builds_the_certificates() {
    let (f, l) = both();
    let mut rules: Vec<String> = lift_two64::lemmas(&f)
        .expect("lemmas")
        .iter()
        .map(|c| c.name.clone())
        .collect();
    rules.sort();
    assert_eq!(rules, RULES);
    for c in lift_two64::lemmas(&f).expect("lemmas") {
        if c.name.ends_with("by a constant") {
            let plan: Vec<&str> = c.lemmas.iter().map(|p| p.name.as_str()).collect();
            assert_eq!(plan.len(), 5, "{}", c.name);
            for (p, want) in plan.iter().zip(PLAN) {
                assert!(p.starts_with(want), "{}: {p}", c.name);
            }
        }
    }
    let c = l.checked().expect("checked");
    let lift = cert_lift::lift(&f, &c, &Io::of(&l), PATH).expect("lift");
    assert_eq!(lift.lemmas.len(), 7, "lift");
    let sim = sim_lift::lift(&f, &l, PATH).expect("lift-sim");
    assert!(sim.lemmas.is_empty(), "lift-sim");
    let st = lift_struct::check(&f, &l).expect("lift-struct");
    for r in RULES {
        assert!(st.lemmas.iter().any(|c| c.name == r), "lift-struct: {r}");
    }
}

/// The near misses on the checker's reading: each refused by the two-word
/// reading by name, and `read` keeps the first readings' refusal.
#[test]
fn near_misses_of_the_division_are_refused_by_the_checker() {
    let s = sym();
    let mut n = 0;
    for nm in two64_div_ir::near_misses(q16_ir()) {
        let e = llvm_two64::read(&nm.ir, &s).expect_err(nm.what);
        assert!(
            e.contains(nm.checker) && (e.starts_with(REFUSED) || gated(nm.checker)),
            "{}: {:?} not in {e:?}",
            nm.what,
            nm.checker
        );
        let first = llvm_ir::read(&nm.ir, &s).expect_err(nm.what);
        assert!(!first.contains("two-word"), "{}: {first}", nm.what);
        n += 1;
    }
    assert_eq!(n, two64_div_ir::NEAR_MISSES);
}

/// The division group `op` of `f`.
fn division(f: &Func, op: &str) -> Group {
    f.groups
        .iter()
        .find(|g| matches!(&g.wide.kind, Kind::Bin { op: o, .. } if o == op))
        .unwrap_or_else(|| panic!("no group {op}"))
        .clone()
}

/// `g` with `change` on its instruction named `v.<name>`.
fn edit(g: &Group, name: &str, change: &dyn Fn(&mut Kind)) -> Group {
    let mut g = g.clone();
    let want = format!("{}.{name}", g.wide.name.clone().expect("named"));
    let i = g
        .words
        .iter_mut()
        .find(|i| i.name.as_deref() == Some(want.as_str()))
        .unwrap_or_else(|| panic!("no {want}"));
    change(&mut i.kind);
    g
}

/// The divisions with one instruction of the group changed, each a near
/// miss of a part of the plan: a stage's compare `uge` as `ugt` (the
/// chain: the stage is no longer the builder's), the carry of `|a|`'s low
/// word dropped, the quotient's sign step without its carry (`sdiv`), and
/// the remainder's high word as 0 (`srem`).
fn wrong_groups(f: &Func) -> Vec<(&'static str, Group)> {
    let (q, r) = (division(f, "sdiv"), division(f, "srem"));
    let set_b = |v: Arg| {
        move |k: &mut Kind| {
            if let Kind::Bin { b, .. } = k {
                *b = v.clone();
            }
        }
    };
    vec![
        (
            STAGE,
            edit(&q, "g40", &|k| {
                if let Kind::Icmp { pred, .. } = k {
                    *pred = "ugt".into();
                }
            }),
        ),
        (
            "|a| without the low word's carry",
            edit(&q, "uh", &set_b(Arg::Int(0))),
        ),
        (
            "the quotient's sign without its carry",
            edit(&q, "hi", &set_b(Arg::Int(0))),
        ),
        ("the remainder's high word 0", {
            let mut g = edit(&r, "hi", &set_b(Arg::Int(0)));
            if let Some(i) = g.words.last_mut() {
                i.kind = Kind::Bin {
                    op: "and".into(),
                    flags: Vec::new(),
                    a: Arg::Int(0),
                    b: Arg::Int(0),
                };
            }
            g
        }),
    ]
}

const STAGE: &str = "a stage's compare ugt";

/// Each division group with one instruction changed is refused by name
/// by the lemma's builder check (no solver).
#[test]
fn edited_division_groups_are_refused_by_the_builder_check() {
    let (f, _) = both();
    let mut n = 0;
    for (what, g) in wrong_groups(&f) {
        let e = lift_two64::lemma(&g).expect_err(what);
        assert!(e.contains("is not the division group"), "{what}: {e}");
        n += 1;
    }
    assert_eq!(n, 4);
}

fn proved(z3: &recant_smt::solver::Z3, q: &Certificate) {
    let v = prove(z3, q).expect("z3");
    eprintln!("rlimit {} {} {:.2}s", q.name, v.rlimit, v.secs);
    assert_eq!(v.outcome, Outcome::Proved, "{}", q.name);
}

/// With Z3: the reading's pin at 8 bits; each group lemma with its plan;
/// `lift-sim` and every `lift-struct` lemma; and each division group with
/// one instruction changed is refused by the builder check, and built as
/// it is (`lemma_as_given`) not proved, with a lemma of its plan refuted.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn wrap_angle_is_certified_and_its_near_misses_refuted() {
    let z3 = z3();
    proved(&z3, &lift_two64_div::pin(8));
    let (f, l) = both();
    for c in lift_two64::lemmas(&f).expect("lemmas") {
        c.lemmas.iter().for_each(|p| proved(&z3, p));
        proved(&z3, &c);
    }
    // claim by claim, as the solver suite proves every lift-sim
    let sim = sim_lift::lift(&f, &l, PATH).expect("lift-sim");
    let v = recant_smt::cert_split::prove(&z3, &sim).expect("z3");
    eprintln!("rlimit {} {} {:.2}s", sim.name, v.rlimit, v.secs);
    assert_eq!(v.outcome, Outcome::Proved, "lift-sim");
    let st = lift_struct::check(&f, &l).expect("lift-struct");
    st.lemmas.iter().for_each(|c| proved(&z3, c));
    // each is refused by name by the builder check, and, built as it is,
    // not proved, with a lemma of its plan refuted (all but the stage's:
    // a counterexample to chain would need a division by the solver)
    for (what, g) in wrong_groups(&f) {
        let e = lift_two64::lemma(&g).expect_err(what);
        assert!(e.contains("is not the division group"), "{what}: {e}");
        if what == STAGE {
            continue;
        }
        let q = lift_two64_div::lemma_as_given(&g).expect("built");
        let refuted =
            |c: &Certificate| matches!(prove(&z3, c).expect("z3").outcome, Outcome::Refuted(_));
        let own = prove(&z3, &q).expect("z3").outcome;
        assert_ne!(own, Outcome::Proved, "{what}");
        assert!(
            refuted(&q) || q.lemmas.iter().any(refuted),
            "{what}: nothing refuted ({own:?})"
        );
    }
}

/// With Z3: the whole-run `lift` of `wrap_angle`, with its group lemmas.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn wrap_angle_whole_run_lift() {
    let z3 = z3();
    let (f, l) = both();
    let c = l.checked().expect("checked");
    proved(
        &z3,
        &cert_lift::lift(&f, &c, &Io::of(&l), PATH).expect("lift"),
    );
}

/// The term of `q` that starts with `head`, to its closing parenthesis.
fn term<'q>(q: &'q str, head: &str) -> &'q str {
    let at = q.find(head).unwrap_or_else(|| panic!("no `{head}`"));
    let mut depth = 0;
    for (i, c) in q[at..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' if depth == 1 => return &q[at..=at + i],
            ')' => depth -= 1,
            _ => {}
        }
    }
    panic!("`{head}` is not closed");
}

/// With Z3: the plan's **core** without its range premise and its
/// **stage** without `q2 = 2 q + c` (#498's mutants Z1 and M2, as near
/// misses of the `sdiv` group's plan) are each refuted, with their
/// counterexample read (#500): **core**'s `k` is wider than 64 bits (in
/// range, the claim holds), and so is **stage**'s `q2` in the pinned
/// solver's model; before #500 each was an error.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn the_plan_without_a_premise_is_refuted_with_a_wide_counterexample() {
    let z3 = z3();
    let (f, _) = both();
    let sdiv = lift_two64::lemmas(&f)
        .expect("lemmas")
        .into_iter()
        .find(|c| c.name == "lift-rule two-word sdiv by a constant")
        .expect("the sdiv lemma");
    let parts = [
        ("core", "(= ((_ extract 127 64) k) ", "k"),
        ("stage", "(= q2 ", "q2"),
    ];
    for (part, head, input) in parts {
        let name = format!("lift-rule two-word division plan {part}");
        let mut c = sdiv
            .lemmas
            .iter()
            .find(|p| p.name == name)
            .expect(part)
            .clone();
        let premise = term(&c.query, head).to_string();
        assert_eq!(c.query.matches(&premise).count(), 1, "{part}");
        c.query = c.query.replacen(&premise, "true", 1);
        let Outcome::Refuted(cex) = prove(&z3, &c).expect("z3").outcome else {
            panic!("{part} without `{premise}` is not refuted");
        };
        eprintln!("{part}: {cex:x?}");
        let wide = |n: &str| {
            cex.iter()
                .any(|(m, v)| m == n && matches!(v, Val::Bv(b) if *b > u128::from(u64::MAX)))
        };
        assert!(wide(input), "{part}: {cex:x?}");
    }
}

/// Is `want` a refusal of the gate (#509), which comes before the
/// two-word reading: a line of no production, or a name outside the
/// alphabet?
fn gated(want: &str) -> bool {
    want.starts_with("a line of no allowed shape") || want.starts_with("a name outside")
}
