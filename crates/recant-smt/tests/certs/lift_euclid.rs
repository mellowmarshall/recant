//! The suite's `gcd_euclid` bound by per-step facts (#243, `lift_steps`,
//! backward): its Euclid loop unrolled by the lifter's bound rule 5
//! (Lamé: 46 header entries on 32-bit words), with its Fibonacci levels.
//! With no solver: the stated levels, and the facts built from them (the
//! entry, the base, one per step, the top) on the reading's lemmas at 32
//! bits. With Z3: the bound proves by its steps; a wrong level fails its
//! own fact; and (opt-in, for its cost) a bound one too small falls back
//! to the whole bound lemma, which is refuted by an input that needs 46
//! entries natively.

use crate::support::{accepted, z3};
use recant_lift::{Steps, Unrolled};
use recant_smt::cert::{self, Certificate, Claim, Outcome};
#[cfg(feature = "opt-in")]
use recant_smt::cert_cache::Cache;
use recant_smt::lift_steps;
use recant_smt::llvm_ir::Func;
#[cfg(feature = "opt-in")]
use recant_smt::model::Val;
#[cfg(feature = "opt-in")]
use recant_smt::{lift_marks, llvm_summary, llvm_unroll, solver};

/// The algorithm's Rust path.
const PATH: &str = "suite::arith::gcd_euclid";

/// The header entries rule 5 states for 32-bit words (Lamé).
const TIMES: usize = 46;

/// The function and its one unrolled loop, as the lifter states.
fn fixture() -> (Func, Unrolled) {
    let x = accepted()
        .iter()
        .find(|x| x.algo.path == PATH)
        .unwrap_or_else(|| panic!("{PATH} lifts"));
    (x.func.clone(), x.lifted.unrolled[0].clone())
}

/// The Fibonacci numbers `F(0) = 0`, `F(1) = 1`, .., to `F(n)`.
fn fibs(n: usize) -> Vec<u128> {
    let mut f = vec![0u128, 1];
    while f.len() <= n {
        f.push(f[f.len() - 1] + f[f.len() - 2]);
    }
    f
}

/// Euclid levels, `(b, a)` each (`recant_lift::Steps::Euclid`).
type Levels = Vec<(u128, u128)>;

/// The levels rule 5 states for `n` entries: `(F(j + 1), F(j + 2))`.
fn levels(n: usize) -> Levels {
    let f = fibs(n + 2);
    (1..=n).map(|j| (f[j + 1], f[j + 2])).collect()
}

/// The header entries of the IR's Euclid loop on `(u, v)`, natively.
fn entries(mut u: u32, mut v: u32) -> usize {
    let mut n = 0;
    while v != 0 {
        n += 1;
        (u, v) = (v, u % v);
    }
    n
}

/// The steps certificate of `f` with `levels` in place of the stated
/// ones, and `fallback`.
fn steps_with(
    f: &Func,
    u: &Unrolled,
    levels: &[(u128, u128)],
    fallback: Certificate,
) -> Certificate {
    let Some(Steps::Euclid { u: a, v, .. }) = &u.steps else {
        panic!("no Euclid steps");
    };
    let u = Unrolled {
        block: u.block.clone(),
        times: levels.len(),
        steps: Some(Steps::Euclid {
            u: a.clone(),
            v: v.clone(),
            levels: levels.to_vec(),
        }),
    };
    lift_steps::bound(f, &u, fallback)
}

/// A fallback that is never proved (vacuous): the steps certificate with
/// it is proved exactly when the steps are.
fn never() -> Certificate {
    Certificate {
        claim: Claim::LiftBound,
        name: "never".into(),
        query: "(assert false)\n(check-sat)\n(reset)\n(assert false)\n(check-sat)\n".into(),
        inputs: Vec::new(),
        lemmas: Vec::new(),
        refine: None,
    }
}

/// The whole bound lemma of `f` unrolled `times` times, as the
/// structural check states it.
#[cfg(feature = "opt-in")]
fn whole(f: &Func, block: &str, times: usize) -> Certificate {
    let stated = [Unrolled {
        block: block.to_string(),
        times,
        steps: None,
    }];
    let un = llvm_unroll::by(f, &stated).expect("unrolls");
    lift_marks::bound(&llvm_summary::summarized(&un), &un.name).expect("built")
}

/// The facts' names, in order.
fn facts(c: &Certificate) -> Vec<&str> {
    c.lemmas
        .iter()
        .map(|l| l.name.as_str())
        .filter(|n| n.contains("by steps"))
        .collect()
}

/// `gcd_euclid` states its Fibonacci levels (46 entries, `(F(47),
/// F(48))` the last), and its steps certificate is the reading's lemmas
/// at 32 bits, then the entry, the base, the 45 steps and the top, each a
/// query on 32-bit words with one claim per arrival.
#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_gcd_euclid_states_its_levels_and_its_facts_are_built() {
    let (f, u) = fixture();
    assert_eq!(u.times, TIMES);
    assert_eq!(
        u.steps,
        Some(Steps::Euclid {
            u: "u.sroa.0.06".into(),
            v: "v.sroa.0.05".into(),
            levels: levels(TIMES),
        })
    );
    // the native count agrees with Lamé's on its worst case, and no edge
    // pair needs more
    let fib = fibs(48);
    assert_eq!(entries(fib[46] as u32, fib[47] as u32), TIMES);
    for (a, b) in [
        (0, 1),
        (1, 0),
        (u32::MAX, u32::MAX - 1),
        (fib[47] as u32, fib[46] as u32),
    ] {
        assert!(entries(a, b) <= TIMES, "{a}, {b}");
    }
    let c = steps_with(&f, &u, &levels(TIMES), never());
    let names: Vec<&str> = c.lemmas.iter().map(|l| l.name.as_str()).collect();
    let want: Vec<String> = ["the entry".to_string(), "the base".to_string()]
        .into_iter()
        .chain((1..TIMES).map(|k| format!("step {k}")))
        .chain(["the top".to_string()])
        .collect();
    let got = facts(&c);
    assert_eq!(got.len(), want.len(), "{got:?}");
    for (fact, what) in got.iter().zip(&want) {
        assert!(fact.ends_with(&format!("(by steps: {what})")), "{fact}");
    }
    let reading: Vec<&&str> = names.iter().filter(|n| n.contains("int reading")).collect();
    assert_eq!(
        reading,
        [
            &"lift-bound int reading (= w32)",
            &"lift-bound int reading (bvurem w32)"
        ],
        "the reading's lemmas: exactly the ops the facts read"
    );
    // the claims: one per arrival (one back edge), of the fact's form
    let claim = |l: &Certificate| {
        l.query
            .lines()
            .rev()
            .find(|x| x.starts_with("(assert (not "))
            .unwrap_or_default()
            .to_string()
    };
    for l in c.lemmas.iter().filter(|l| l.name.contains("by steps")) {
        let got = claim(l);
        let (head, n) = match &l.name {
            n if n.ends_with("the top)") => ("(assert (not (and true (not (and i", "(not (and i"),
            n if n.contains("(by steps: step ") => {
                ("(assert (not (and true (=> (and i", "(=> (and i")
            }
            _ => ("(assert (not (and true (=> i", "(=> i"),
        };
        assert!(got.starts_with(head), "{}: {got}", l.name);
        assert_eq!(got.matches(n).count(), 1, "{}: {got}", l.name);
    }
    // each step concludes the next level on its start (`u`, `v`: i1, i2),
    // from the one before on its arrival: step k, P_k to P_(k+1)
    let lv = levels(TIMES);
    let on_start = |(b, a): (u128, u128)| format!("(and (>= i2 {b}) (=> (> i1 i2) (>= i1 {a})))");
    for k in 1..TIMES {
        let step = format!("(by steps: step {k})");
        let l = c
            .lemmas
            .iter()
            .find(|l| l.name.ends_with(&step))
            .expect("a step");
        let got = claim(l);
        let (b, a) = lv[k - 1];
        let tail = format!(" {a})))) {}))))", on_start(lv[k]));
        assert!(got.ends_with(&tail), "{step}: {got}");
        assert!(got.contains(&format!(" {b}) (=> (> i")), "{step}: {got}");
    }
    // the base concludes P_1 on each arrival's words, not on the start's
    // (P_1 on the start is the fact's own hypothesis: a claim of it proves
    // nothing, #243 review)
    let base = c
        .lemmas
        .iter()
        .find(|l| l.name.ends_with("(by steps: the base)"))
        .expect("the base");
    assert!(
        !claim(base).contains(&on_start(lv[0])),
        "the base claims the start's level: {}",
        claim(base)
    );
    // the same text on every build: the cache keys on it
    let again = steps_with(&f, &u, &levels(TIMES), never());
    let texts = |c: &Certificate| c.lemmas.iter().map(|l| l.query.clone()).collect::<Vec<_>>();
    assert_eq!(
        texts(&c),
        texts(&again),
        "the facts' text differs between builds"
    );
    // every free word is a 32-bit word: u and v in the steps (each with
    // the base level), the two parameters at the entry
    for l in c.lemmas.iter().filter(|l| l.name.contains("by steps")) {
        let frees = l.query.matches("(< i1 4294967296)").count()
            + l.query.matches("(< i2 4294967296)").count();
        assert_eq!(frees, 4, "{}: two 32-bit words in both checks", l.name);
        assert_eq!(l.query.matches("(declare-const i").count(), 4, "{}", l.name);
        if !l.name.ends_with("the entry)") {
            assert_eq!(
                l.query
                    .matches("(assert (and (>= i2 1) (=> (> i1 i2) (>= i1 2))))")
                    .count(),
                2,
                "{}",
                l.name
            );
        }
    }
    // the top's level, `(F(47), F(48))`, read as numbers past 32 bits
    let top = c
        .lemmas
        .iter()
        .find(|l| l.name.ends_with("the top)"))
        .expect("the top");
    assert!(top.query.contains("2971215073") && top.query.contains("4807526976"));
}

/// With Z3: `gcd_euclid`'s bound proves by its steps: each fact and
/// lemma, with no fallback.
#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_the_euclid_bound_proves_by_its_steps() {
    let (f, u) = fixture();
    let c = steps_with(&f, &u, &levels(TIMES), never());
    for l in &c.lemmas {
        let v = cert::prove(&z3(), l).expect("ran").outcome;
        assert_eq!(v, Outcome::Proved, "{}", l.name);
    }
    assert_eq!(
        cert::prove(&z3(), &c).expect("ran").outcome,
        Outcome::Proved
    );
}

/// With Z3: a wrong level fails its own facts, and the others prove: a
/// base level too large (the entry and the base: `v` may be 1), a middle
/// level one too large (step 10 only), and one level too few (the top
/// only). Each leaves the steps unproved, so the fallback decides.
#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_a_wrong_euclid_level_fails_its_own_facts() {
    let (f, u) = fixture();
    let mut base = levels(TIMES);
    base[0] = (2, 3);
    let mut middle = levels(TIMES);
    middle[10].0 += 1;
    let cases: [(Levels, &[&str]); 3] = [
        (base, &["the entry", "the base"]),
        (middle, &["step 10"]),
        (levels(TIMES - 1), &["the top"]),
    ];
    for (levels, fails) in cases {
        let c = steps_with(&f, &u, &levels, never());
        for l in &c.lemmas {
            let v = cert::prove(&z3(), l).expect("ran").outcome;
            let wrong = fails
                .iter()
                .any(|w| l.name.ends_with(&format!("(by steps: {w})")));
            match wrong {
                true => assert!(matches!(v, Outcome::Refuted(_)), "{}: {v:?}", l.name),
                false => assert_eq!(v, Outcome::Proved, "{} ({fails:?} wrong)", l.name),
            }
        }
        assert_eq!(
            cert::prove(&z3(), &c).expect("ran").outcome,
            Outcome::Vacuous,
            "{fails:?}"
        );
    }
}

/// With Z3: the bound one too small (45 entries) is not proved by its
/// steps, and its fallback, the whole bound lemma, refutes it with an
/// input that needs 46 entries natively. At the long limit (the whole
/// query is the one #240 decided there), its exact form first: an exact
/// `sat` is the refutation. Opt-in (the solver suite skips `opt_in_`):
/// the whole query costs about 3 minutes cold on one solver thread, more
/// than the rest of the suite's critical path (#243). In the suite,
/// `a_wrong_euclid_level_fails_its_own_facts` shows the same levels are
/// not proved by their steps (the top refuted).
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: 45-entry Euclid fallback counterexample (~3 min cold on 1 thread)"]
fn opt_in_a_bound_one_too_small_falls_back_and_is_refuted() {
    let (f, u) = fixture();
    let c = steps_with(&f, &u, &levels(TIMES - 1), whole(&f, &u.block, TIMES - 1));
    let (cache, first) = (Cache::standard(), cert::First::Exact);
    let v = cert::prove_first(&z3(), &cache, &c, solver::LONG_RLIMIT, first).expect("ran");
    let Outcome::Refuted(cex) = v.outcome else {
        panic!("not refuted: {:?}", v.outcome);
    };
    let word = |i: usize| match cex.get(i) {
        Some((_, Val::Bv(v))) => *v as u32,
        other => panic!("not a word: {other:?}"),
    };
    assert_eq!(
        entries(word(0), word(1)),
        TIMES,
        "the counterexample {cex:?}"
    );
}
