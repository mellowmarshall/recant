//! The `lift-sim` certificates (crate README, Simulation certificates) on
//! every lifted function of the fixture, its loops included: the lifted
//! program against the LLVM function, with the relation the lifter states
//! at each loop's top (`Lifted::headers`). Each is built twice with the
//! same text (no solver), then proved, kept and checked again. Near
//! misses: a wrong stated relation (two state words swapped, an ancilla
//! not yet computed said to hold a value, a branch fact flipped) is
//! refuted. Needs Z3 for
//! the proofs (scripts/smt/setup.sh).

use crate::proofs::prove_all;
use crate::support::{LIFTED_FUNCTIONS, LIFTED_LOOPS, demangled, ir, lifted, words, z3};
use recant_lift::Lifted;
use recant_lift::relation::Holds;
use recant_lift_kernels as k;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::llvm_ir;
use recant_smt::model::Val;
use recant_smt::sim_lift;

/// The iteration budget of an interpreter run here: enough for the loop
/// counts of [`confirm`]'s starts.
const BUDGET: u32 = 1 << 12;

/// The native result of the loop kernel `path` on `a`.
fn native(path: &str, a: &[u32]) -> Option<u32> {
    match path {
        "kernels::qr_rounds_a" => Some(k::qr_rounds_a(a[0], a[1], a[2], a[3], a[4])),
        "kernels::ops_loop" => Some(k::ops_loop(a[0], a[1], a[2])),
        "kernels::ops_loops" => Some(k::ops_loops(a[0], a[1], a[2])),
        _ => None,
    }
}

/// What the interpreter and native code do on a refuted lift: from the
/// counterexample's parameters when it is the entry segment's, then from
/// starts whose last parameter (the loop count) is small, the first start
/// where the lifted program does not end with the native result in `out`,
/// the inputs unchanged and every ancilla 0.
fn confirm(c: &Certificate, cex: &[(String, Val)]) -> String {
    let path = c.name.trim_start_matches("lifted ");
    let Some((_, l)) = lifted().into_iter().find(|(s, _)| demangled(s) == path) else {
        return format!("no lifted function {path}");
    };
    let n = l.inputs.len();
    let given: Option<Vec<u32>> = (0..n)
        .map(
            |i| match cex.iter().find(|(x, _)| *x == format!("e_p{i}")) {
                Some((_, Val::Bv(b))) => Some(*b as u32),
                _ => None,
            },
        )
        .collect();
    let mut starts: Vec<Vec<u32>> = given.into_iter().collect();
    starts.extend(words(8 * n, 31).chunks_exact(n).map(|a| {
        let mut a = a.to_vec();
        a[n - 1] &= 0x3f;
        a
    }));
    let ch = l.checked().expect("checked");
    for a in starts {
        let start = l.store(&a);
        let end = run(&ch, Dir::Forward, recant_lift::FUEL, BUDGET, &start);
        let mut want = start.clone();
        want[l.out()] = native(path, &l.store(&a)[..n]).unwrap_or(0);
        if end.as_ref() != Ok(&want) {
            return format!(
                "from {a:x?}: the lifted program ends {end:x?}; native and clean: {want:x?}"
            );
        }
    }
    "the starts agree".to_string()
}

/// The `lift-sim` certificate of every lifted function, and how many of
/// them hold a loop.
fn certificates() -> (Vec<Certificate>, usize) {
    let (mut certs, mut looped) = (Vec::new(), 0);
    for (sym, l) in lifted() {
        let f = llvm_ir::read(ir::ir(), &sym).expect("read");
        let name = format!("lifted {}", demangled(&sym));
        looped += usize::from(!l.headers.is_empty());
        certs.push(sim_lift::lift(&f, &l, &name).unwrap_or_else(|e| panic!("{name}: {e}")));
    }
    (certs, looped)
}

#[test]
fn lift_simulation_queries_are_built_and_the_same_on_every_build() {
    let (a, looped) = certificates();
    let (b, _) = certificates();
    assert_eq!(a.len(), LIFTED_FUNCTIONS, "lift-sim");
    assert_eq!(looped, LIFTED_LOOPS, "lifted loops");
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(x.query, y.query, "{}", x.name);
    }
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn lift_simulation_certificates_on_every_lifted_function() {
    let (certs, looped) = certificates();
    let n = prove_all("lift-sim", &certs, &confirm);
    println!("lift-sim: {looped} of the {n} hold a loop");
    assert_eq!(n, LIFTED_FUNCTIONS);
}

/// The lifted function `path` and its LLVM function.
fn function(path: &str) -> (Lifted, llvm_ir::Func) {
    let (sym, l) = lifted()
        .into_iter()
        .find(|(s, _)| demangled(s) == path)
        .expect(path);
    (l, llvm_ir::read(ir::ir(), &sym).expect("read"))
}

/// `l`'s certificate with its relation changed by `wrong` is refuted.
fn refuted(l: &Lifted, f: &llvm_ir::Func, what: &str, wrong: &dyn Fn(&mut Lifted)) {
    let mut bad = l.clone();
    wrong(&mut bad);
    assert_ne!(bad.headers, l.headers, "{what}: the relation changed");
    let cert = sim_lift::lift(f, &bad, what).expect("built");
    match cert::prove(&z3(), &cert).expect("decided").outcome {
        Outcome::Refuted(cex) => println!("near miss refuted: {what}: {} inputs", cex.len()),
        other => panic!("{what}: a wrong relation is not refuted: {other:?}"),
    }
}

/// Wrong relations at real loop tops are refuted: two state words of
/// `ops_loop` swapped, an ancilla of `qr_rounds_a` that the loop's top has
/// not computed yet said to hold a value, a branch fact of `ops_loops`
/// flipped.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn wrong_lift_relations_are_refuted() {
    let (l, f) = function("kernels::ops_loop");
    refuted(&l, &f, "ops_loop, two phis swapped", &|b| {
        let h = &mut b.headers[0];
        let at: Vec<usize> = (0..h.holds.len())
            .filter(|i| matches!(&h.holds[*i], Holds::Value(n) if n.contains("sroa")))
            .collect();
        h.holds.swap(at[0], at[1]);
    });
    let (l, f) = function("kernels::qr_rounds_a");
    refuted(
        &l,
        &f,
        "qr_rounds_a, an ancilla not yet computed said to hold a value",
        &|b| {
            let h = &mut b.headers[0];
            let vars = &b.module.vars;
            let at = (0..h.holds.len())
                .rfind(|i| h.holds[*i] == Holds::Zero && vars[*i].contains("lcmp"))
                .expect("the epilogue's condition, computed after the loop");
            h.holds[at] = Holds::Value("xtraiter".to_string());
        },
    );
    let (l, f) = function("kernels::ops_loops");
    refuted(&l, &f, "ops_loops, a branch fact flipped", &|b| {
        let h = &mut b.headers[0];
        let last = h.facts.len() - 1;
        h.facts[last].1 = !h.facts[last].1;
    });
}
