//! The e-graph's rewrite rules (`recant_opt::rules`, issue #152): Z3
//! proves each one as a QF_BV identity under its conditions (`rule`
//! certificates), and refutes it with each condition left out; the
//! interpreter confirms each counterexample. Without the solver, each rule
//! holds on the interpreter (`recant_mir::eval`) on sampled words that
//! meet its conditions.

use crate::proofs::prove_all;
use crate::support::{CONDITIONS, RULES, words, z3};
use recant_mir::eval::eval;
use recant_mir::ir::Expr;
use recant_opt::pattern::{Cond, Exprs, Pat, Rule, build, konst};
use recant_opt::rules::rules;
use recant_smt::cert::{self, Outcome};
use recant_smt::model::Val;
use recant_smt::rule_cert::rule;

/// The interpreter's word of `p` with variable words `xs` and parameter
/// words `ks`.
fn word(p: &Pat, xs: &[u32], ks: &[Option<u32>]) -> u32 {
    let vars: Vec<Option<Expr>> = xs.iter().map(|x| Some(Expr::Lit(*x))).collect();
    let e = build(p, &vars, ks, &mut Exprs).expect("every name is bound");
    eval(&e, &|_| None).expect("a word")
}

/// Does condition `c` hold for `xs` and `ks` (on the interpreter)?
fn holds(c: &Cond, xs: &[u32], ks: &[Option<u32>]) -> bool {
    match c {
        Cond::Holds(p) => konst(p, ks).is_some_and(|w| w != 0),
        Cond::Disjoint(i, j) => xs[*i] & xs[*j] == 0,
    }
}

/// Words that rules' conditions single out.
const EDGES: [u32; 19] = [
    0,
    1,
    2,
    3,
    4,
    5,
    7,
    8,
    16,
    24,
    31,
    32,
    33,
    63,
    64,
    0x7fff_ffff,
    0x8000_0000,
    0xffff_fffe,
    0xffff_ffff,
];

/// The samples of each rule.
const SAMPLES: usize = 1000;

/// Each rule's two sides give one word on the interpreter, on every
/// sample that meets its conditions: parameters and variables from the
/// edge words, small words, the parameters' words and at random; for `disjoint(?x, ?y)`,
/// `?y` keeps only bits `?x` does not set. Each rule meets its
/// conditions on at least a twentieth of the samples.
#[test]
fn every_rule_holds_on_the_interpreter() {
    assert_eq!(rules().len(), RULES);
    for (n, r) in rules().iter().enumerate() {
        let rand = words(3 * SAMPLES * 8, 97 + n as u64);
        let mut rand = rand.into_iter().cycle();
        let mut pick = |pool: &[u32]| {
            let (a, b) = (rand.next().unwrap_or(0), rand.next().unwrap_or(0));
            match a % 4 {
                0 => EDGES[b as usize % EDGES.len()],
                1 => b % 64,
                2 if !pool.is_empty() => pool[b as usize % pool.len()],
                _ => b,
            }
        };
        let mut met = 0;
        for _ in 0..SAMPLES {
            let ks: Vec<u32> = (0..r.params.len()).map(|_| pick(&[])).collect();
            let mut xs: Vec<u32> = (0..r.vars.len()).map(|_| pick(&ks)).collect();
            for c in &r.conds {
                if let Cond::Disjoint(i, j) = c {
                    xs[*j] &= !xs[*i];
                }
            }
            let ks: Vec<Option<u32>> = ks.into_iter().map(Some).collect();
            if !r.conds.iter().all(|c| holds(c, &xs, &ks)) {
                continue;
            }
            met += 1;
            assert_eq!(
                word(&r.lhs, &xs, &ks),
                word(&r.rhs, &xs, &ks),
                "{}: {} -> {} at {xs:x?} {ks:x?}",
                r.name,
                r.lhs,
                r.rhs
            );
        }
        assert!(
            met * 20 >= SAMPLES,
            "{}: {met} samples meet the conditions",
            r.name
        );
    }
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_rule_is_proved() {
    let certs: Vec<_> = rules()
        .iter()
        .map(|r| rule(r, None).unwrap_or_else(|e| panic!("{}: {e}", r.name)))
        .collect();
    assert_eq!(prove_all("rule", &certs, &|_, _| String::new()), RULES);
}

/// The words of a counterexample, by the certificate's input names.
fn model(r: &Rule, cex: &[(String, Val)]) -> (Vec<u32>, Vec<Option<u32>>) {
    let get = |name: String| {
        cex.iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| match v {
                Val::Bv(w) => *w as u32,
                Val::Bool(b) => u32::from(*b),
            })
            .unwrap_or_else(|| panic!("{}: no value for {name}", r.name))
    };
    let xs = r.vars.iter().map(|n| get(format!("x_{n}"))).collect();
    let ks = r
        .params
        .iter()
        .map(|n| Some(get(format!("k_{n}"))))
        .collect();
    (xs, ks)
}

/// Near misses: every rule with one condition left out is refuted, and on
/// the counterexample the interpreter gives the two sides different words,
/// with the other conditions met and the one left out not met.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_condition_is_needed() {
    let z3 = z3();
    let mut misses = 0;
    for r in rules() {
        for k in 0..r.conds.len() {
            let c = rule(r, Some(k)).unwrap_or_else(|e| panic!("{}: {e}", r.name));
            let v = cert::prove(&z3, &c).unwrap_or_else(|e| panic!("{}: {e}", c.name));
            let Outcome::Refuted(cex) = &v.outcome else {
                panic!("{}: {:?}", c.name, v.outcome);
            };
            let (xs, ks) = model(r, cex);
            for (j, cond) in r.conds.iter().enumerate() {
                assert_eq!(holds(cond, &xs, &ks), j != k, "{}: condition {j}", c.name);
            }
            assert_ne!(
                word(&r.lhs, &xs, &ks),
                word(&r.rhs, &xs, &ks),
                "{}: the interpreter at {xs:x?} {ks:x?}",
                c.name
            );
            println!(
                "rule near miss: {:<36} refuted in {:.3} s at {xs:x?} {ks:x?}",
                c.name, v.secs
            );
            misses += 1;
        }
    }
    assert_eq!(misses, CONDITIONS);
}

/// The rules' texts are read as the e-graph needs them: names bound by
/// the left side only, no `ctz` or computed shift there, no rule whose
/// left side is a bare variable or constant; a wrong text is refused.
#[test]
fn rule_texts_are_checked() {
    let bad = [
        ("unbound", "(?x + 0)", "?y", &[][..]),
        ("ctz-left", "(?x << ctz($a))", "?x", &[]),
        ("shift-by-sum", "(?x << ($a + 1))", "?x", &[]),
        ("bare", "?x", "(?x + 0)", &[]),
        ("var-cond", "(?x + $a)", "?x", &["(?x == 0)"]),
        ("var-amount", "(?x << $a)", "(?x << ?x)", &[]),
        ("no-op", "(?x ~ 1)", "?x", &[]),
    ];
    for (n, l, r, c) in bad {
        assert!(Rule::parse(n, l, r, c).is_err(), "{n} is refused");
    }
    let total: usize = rules().iter().map(|r| r.conds.len()).sum();
    assert_eq!(total, CONDITIONS);
}
