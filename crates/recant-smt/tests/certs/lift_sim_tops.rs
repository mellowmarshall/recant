//! The two rules of #551 in the `lift-sim` certificate (crate README, The
//! loop-top relation's two gaps): a phi even at a loop's top
//! (`sim_lift_even`), and the bound of an in-place loop inside an unrolled
//! one by the summary lemma (`sim_lift_bound`). The functions are the two
//! where the audit found `lift-struct` proved and `lift-sim` refuted:
//! `suite::arith::gcd` and `gaps::shift_in_loop`.
//!
//! With no solver: the evenness fact is claimed at every arrival at
//! `gcd`'s `bb6` top (the entry edge and the back edge), so it is never
//! only assumed; and each certificate's bound lemma is the one
//! `lift-struct` states, from the summarized function. With Z3: both
//! certificates prove; near misses (`gcd` read with `v` not even on its
//! entry edge, `shift_in_loop` stated one iteration too short) are not
//! proved by either certificate.

use crate::support::{self, demangled, gaps_lifted, solver, suite};
use recant_smt::solver::Z3;

/// The target of the IR these tests read: the host's, x86-64.
const HOST: &str = "x86_64";
use recant_lift::Lifted;
use recant_smt::cert::{self, Claim, Outcome};
use recant_smt::llvm_ir::{self, Arg, Func, Kind, Term};
use recant_smt::{lift_marks, lift_struct, llvm_summary, llvm_unroll, sim_lift};

/// `suite::arith::gcd`: its LLVM function and its lift.
fn gcd() -> (Func, Lifted) {
    let ir = suite::ir();
    let sym = llvm_ir::defines(ir)
        .into_iter()
        .find(|s| demangled(s) == "suite::arith::gcd")
        .expect("gcd");
    let l = recant_lift::lift(ir, &sym).expect("lifts");
    (llvm_ir::read(ir, &sym).expect("read"), l)
}

/// `gaps::shift_in_loop`: its LLVM function and its lift.
fn shift_in_loop() -> (Func, Lifted) {
    let (_, f, l) = gaps_lifted()
        .into_iter()
        .find(|(s, _, _)| demangled(s) == "gaps::shift_in_loop")
        .expect("shift_in_loop lifts");
    (f, l)
}

/// The claims of an `each_check` query, in order.
fn claims(query: &str) -> Vec<&str> {
    let open = "(push)\n(assert (not ";
    query
        .split(open)
        .skip(1)
        .map(|c| c.split("))\n(check-sat)\n(pop)\n").next().expect("a claim"))
        .collect()
}

/// The length of the fact "the low bit of an atom is 0" at the start of
/// `s`, if it is one.
fn even_atom(s: &str) -> Option<usize> {
    let rest = s.strip_prefix("(= ((_ extract 0 0) ")?;
    let atom = rest.find(')')?;
    let tail = rest[atom..].strip_prefix(") (_ bv0 1))")?;
    Some(s.len() - tail.len())
}

/// The atoms whose evenness `claim`'s consequent claims, and nothing
/// else: its last argument is one such fact or their conjunction (then
/// only closing parentheses), or `None`.
fn even_consequent(claim: &str) -> Option<Vec<String>> {
    let body = claim.trim_end_matches(')');
    let atoms = |at: &str, mut n: usize| -> Option<(Vec<String>, usize)> {
        let mut out = Vec::new();
        let mut s = at;
        loop {
            let k = even_atom(s)?;
            out.push(
                s["(= ((_ extract 0 0) ".len()..]
                    .split(')')
                    .next()?
                    .to_string(),
            );
            n += k;
            s = &s[k..];
            match s.strip_prefix(' ') {
                Some(r) => {
                    s = r;
                    n += 1;
                }
                None => return Some((out, n)),
            }
        }
    };
    for start in ["(and (= ((_ extract 0 0) ", "(= ((_ extract 0 0) "] {
        let Some(at) = body.rfind(start) else {
            continue;
        };
        let skip = usize::from(start.starts_with("(and")) * "(and ".len();
        let (out, end) = atoms(&claim[at + skip..], at + skip)?;
        if claim[end..].chars().all(|c| c == ')') {
            return Some(out);
        }
    }
    None
}

/// The evenness fact of `gcd`'s first loop (`bb6`, where `u >>= 1` and
/// `v >>= 1` are lifted as rotations) is claimed at each arrival there:
/// one claim by the entry edge (on the parameters) and one by the back
/// edge, each on both phis; and the segment from the top assumes it. A
/// checker that assumed it without the claims (the unsound variant) fails
/// here. `shift_in_loop` has no such top: no claim, no comment.
#[test]
fn an_even_phi_at_a_top_is_claimed_at_every_arrival() {
    let (f, l) = gcd();
    let c = sim_lift::lift(&f, &l, "gcd").expect("built");
    let arrivals = f
        .blocks
        .iter()
        .filter(|b| match &b.term {
            Term::Br(t) => t == "bb6",
            Term::CondBr(_, t, e) => t == "bb6" || e == "bb6",
            _ => false,
        })
        .count();
    assert_eq!(arrivals, 2, "bb6's edges: the entry and the back edge");
    let all = claims(&c.query);
    let even: Vec<Vec<String>> = all.iter().filter_map(|c| even_consequent(c)).collect();
    assert_eq!(
        even.len(),
        arrivals,
        "one evenness claim per arrival: {even:?}"
    );
    assert_eq!(
        even[0],
        ["e_p0", "e_p1"],
        "the entry edge, on the parameters"
    );
    assert!(
        even[1].iter().all(|a| a.starts_with("lb")),
        "the back edge's values: {:?}",
        even[1]
    );
    // assumed by the segment from bb6's top (header 0): its claims' antecedent
    let assumed = all
        .iter()
        .filter(|c| c.contains("(= ((_ extract 0 0) h0_v"))
        .count();
    assert!(assumed > 0, "the segment from bb6 assumes it");
    // the comment once in each copy of the script (the premises' and the claims')
    let copies = c
        .query
        .matches("recant-smt lift certificate (simulation)")
        .count();
    assert_eq!(
        c.query.matches("a phi even at its top").count(),
        copies,
        "the comment"
    );
    let (g, m) = shift_in_loop();
    let d = sim_lift::lift(&g, &m, "shift_in_loop").expect("built");
    assert!(
        claims(&d.query)
            .iter()
            .all(|c| even_consequent(c).is_none())
    );
    assert!(!d.query.contains("a phi even at its top"));
}

/// Where an in-place loop is inside an unrolled one, `lift-sim`'s bound is
/// one lemma, `lift-struct`'s: the same query text, built from the
/// summarized function (the unrolled function itself has a cycle, which
/// the bound's encoding refuses).
#[test]
fn the_bound_inside_an_unrolled_loop_is_the_structural_checks_summary_lemma() {
    for (name, (f, l)) in [("gcd", gcd()), ("shift_in_loop", shift_in_loop())] {
        let sim = sim_lift::lift(&f, &l, name).expect("built");
        let bounds: Vec<_> = sim
            .lemmas
            .iter()
            .filter(|c| c.claim == Claim::LiftBound)
            .collect();
        assert_eq!(bounds.len(), 1, "{name}: one bound lemma");
        let st = lift_struct::certificate(&f, &l, name).expect("built");
        let of = st.lemmas.iter().find(|c| c.claim == Claim::LiftBound);
        assert_eq!(
            Some(&bounds[0].query),
            of.map(|c| &c.query),
            "{name}: lift-struct's"
        );
        let un = llvm_unroll::by(&f, &l.unrolled).expect("unrolls");
        let summary = lift_marks::bound(&llvm_summary::summarized(&un), &un.name).expect("built");
        assert_eq!(bounds[0].query, summary.query, "{name}: the summary's");
        assert!(lift_marks::bound(&un, &un.name).is_err(), "{name}: a cycle");
    }
}

/// Is `c` proved (its lemmas included)?
fn proved(z3: &Z3, c: &cert::Certificate) -> (Outcome, u64, f64) {
    let v = cert::prove(z3, c).unwrap_or_else(|e| panic!("{}: {e}", c.name));
    (v.outcome, v.rlimit, v.secs)
}

/// With Z3: the two `lift-sim` certificates the audit found refuted on
/// main (#551) prove, every claim, with the bound lemma.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn in_place_loops_inside_unrolled_ones_prove_in_lift_sim() {
    in_place_loops_inside_unrolled_ones_prove_in_lift_sim_body(&solver(
        "lift_sim_tops::in_place_loops_inside_unrolled_ones_prove_in_lift_sim",
        HOST,
    ));
}

/// The body of [`in_place_loops_inside_unrolled_ones_prove_in_lift_sim`], with the solver handle `z3`.
fn in_place_loops_inside_unrolled_ones_prove_in_lift_sim_body(z3: &Z3) {
    for (name, (f, l)) in [("gcd", gcd()), ("shift_in_loop", shift_in_loop())] {
        let c = sim_lift::lift(&f, &l, name).expect("built");
        let (o, rlimit, secs) = proved(z3, &c);
        assert_eq!(o, Outcome::Proved, "{name}");
        println!("lift-sim {name}: proved, rlimit {rlimit}, {secs:.1} s");
    }
}

/// `gcd`'s reading with `v` not shown even on the entry edge into `bb6`
/// (`%_723 = or i32 %0, %0`, one line), against the lift of the real one:
/// neither certificate is proved. `lift-struct` refuses `%_723` (not its
/// rule's instance). `lift-sim` states the evenness of `u` only at
/// `bb6`'s top (`v` is no longer even there by its entry edge's branch),
/// and is refuted: at the entry arrival (the two runs branch on different
/// values) and in the segment from `bb6`, where the rotation of `v` is
/// not the shift of an odd `v` (measured, #551). No near miss of the real
/// program refutes the evenness claim at an arrival alone: the fact is
/// stated exactly where every edge's own branch shows it, and that branch
/// is what the arrival claim proves.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn gcd_with_v_not_even_on_its_entry_edge_is_not_proved() {
    gcd_with_v_not_even_on_its_entry_edge_is_not_proved_body(&solver(
        "lift_sim_tops::gcd_with_v_not_even_on_its_entry_edge_is_not_proved",
        HOST,
    ));
}

/// The body of [`gcd_with_v_not_even_on_its_entry_edge_is_not_proved`], with the solver handle `z3`.
fn gcd_with_v_not_even_on_its_entry_edge_is_not_proved_body(z3: &Z3) {
    let (mut f, l) = gcd();
    let ins = f
        .blocks
        .iter_mut()
        .flat_map(|b| b.insts.iter_mut())
        .find(|i| i.name.as_deref() == Some("_723"))
        .expect("%_723");
    let Kind::Bin { op, a, b, .. } = &mut ins.kind else {
        panic!("%_723 is an or")
    };
    assert_eq!((op.as_str(), &*a), ("or", &Arg::Local("0".into())));
    *b = a.clone();
    match lift_struct::certificate(&f, &l, "near gcd") {
        Err(e) => println!("lift-struct: refused: {e}"),
        Ok(c) => assert_ne!(proved(z3, &c).0, Outcome::Proved, "lift-struct"),
    }
    let c = sim_lift::lift(&f, &l, "near gcd").expect("built");
    let (o, rlimit, _) = proved(z3, &c);
    assert!(matches!(o, Outcome::Refuted(_)), "lift-sim: {o:?}");
    println!("lift-sim: refuted, rlimit {rlimit}");
}

/// `shift_in_loop` stated one iteration too short (3 where its outer loop
/// runs 4 times): the summary's bound lemma is refuted, and neither
/// certificate is proved.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn shift_in_loop_one_iteration_too_short_is_not_proved() {
    shift_in_loop_one_iteration_too_short_is_not_proved_body(&solver(
        "lift_sim_tops::shift_in_loop_one_iteration_too_short_is_not_proved",
        HOST,
    ));
}

/// The body of [`shift_in_loop_one_iteration_too_short_is_not_proved`], with the solver handle `z3`.
fn shift_in_loop_one_iteration_too_short_is_not_proved_body(z3: &Z3) {
    let (f, mut l) = shift_in_loop();
    l.unrolled[0].times = 3;
    let un = llvm_unroll::by(&f, &l.unrolled).expect("unrolls");
    let b = lift_marks::bound(&llvm_summary::summarized(&un), &un.name).expect("built");
    assert!(
        matches!(proved(z3, &b).0, Outcome::Refuted(_)),
        "the bound lemma"
    );
    for (what, c) in [
        (
            "lift-struct",
            lift_struct::certificate(&f, &l, "near").map_err(|e| e.to_string()),
        ),
        (
            "lift-sim",
            sim_lift::lift(&f, &l, "near").map_err(|e| e.to_string()),
        ),
    ] {
        match c {
            Err(e) => println!("{what}: refused: {e}"),
            Ok(c) => assert_ne!(proved(z3, &c).0, Outcome::Proved, "{what}"),
        }
    }
}

/// The recorded bodies of this file, as recant_smt::cert_lock::RECORDED
/// lists them for the `certs` binary (#564).
const BODIES: &[support::lock_reproduction::Body] = &[
    (
        "lift_sim_tops::in_place_loops_inside_unrolled_ones_prove_in_lift_sim",
        HOST,
        in_place_loops_inside_unrolled_ones_prove_in_lift_sim_body,
    ),
    (
        "lift_sim_tops::gcd_with_v_not_even_on_its_entry_edge_is_not_proved",
        HOST,
        gcd_with_v_not_even_on_its_entry_edge_is_not_proved_body,
    ),
    (
        "lift_sim_tops::shift_in_loop_one_iteration_too_short_is_not_proved",
        HOST,
        shift_in_loop_one_iteration_too_short_is_not_proved_body,
    ),
];

/// The reproduction of #551's solver tests (#564), with no solver: the 3
/// bodies run on the answers of `certs.lock` with a replay that records,
/// their own assertions hold, and the rows they record are the lock's
/// rows of these 3 tests, byte for byte.
#[test]
#[ignore = "tier2"]
fn tier2_lift_sim_tops_reproduces_certs_lock() {
    let _budget = recant_meter_budgets::budget!();
    support::lock_reproduction::reproduce("certs", BODIES);
}

/// The bodies the Tier 2 reproduction runs are the lock tool's list of
/// the `certs` binary (recant_smt::cert_lock::RECORDED), in its order;
/// and the list names no other test binary.
#[test]
fn the_reproduced_bodies_are_the_recorded_tests() {
    let names: Vec<&str> = BODIES.iter().map(|(n, _, _)| *n).collect();
    let listed: Vec<&str> = recant_smt::cert_lock::RECORDED
        .iter()
        .filter(|(b, _)| *b == "certs")
        .map(|(_, t)| *t)
        .collect();
    assert_eq!(names, listed);
    let binaries: std::collections::BTreeSet<&str> = recant_smt::cert_lock::RECORDED
        .iter()
        .map(|(b, _)| *b)
        .collect();
    assert_eq!(
        binaries,
        ["backend_audit", "certs"].into(),
        "the binaries that reproduce the lock"
    );
}
