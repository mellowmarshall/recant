//! Exercise the independent checkers against invalid as well as valid inputs.

use super::*;

#[test]
fn reject_out_of_domain_bounds() {
    for (n, w) in [
        (0, 8),
        (5, 8),
        (7, 32),
        (9, 8),
        (usize::MAX, 16),
        (1, 0),
        (3, 24),
        (4, 64),
    ] {
        assert!(generate_spatial_l13_lower(n, w).is_err());
        assert!(generate_spatial_l13_lower_bend_laws(n, w).is_err());
    }
}

#[test]
fn same_premises_and_negated_claim_across_all_bounds() {
    assert_eq!(CAPACITIES, [1, 2, 3, 4, 8]);
    assert_eq!(WIDTHS, [8, 16, 32]);
    for n in CAPACITIES {
        for w in WIDTHS {
            let cases = generate_spatial_l13_lower(n, w).unwrap();
            assert_eq!(cases, generate_spatial_l13_lower(n, w).unwrap());
            let mut ids = std::collections::BTreeSet::from([
                "LOWER_SEND",
                "LOWER_RECV",
                "LOWER_UNSEND",
                "LOWER_UNRECV",
                "LOWER_SEND_UNSEND",
                "LOWER_RECV_UNRECV",
                "LOWER_FULL",
                "LOWER_EMPTY",
                "LOWER_TARGET",
                "LOWER_HORIZON",
                "LOWER_OUTPUT",
                "LOWER_REBUILD",
                "LOWER_PROJECT",
                if n == 1 {
                    "LOWER_SINGLE"
                } else {
                    "LOWER_COMMUTE"
                },
            ]);
            for case in cases {
                assert!(ids.remove(case.id));
                let prefix = case.premises.strip_suffix("(check-sat)\n").unwrap();
                assert!(case.boundary.starts_with(prefix) && case.theorem.starts_with(prefix));
                assert_eq!(prefix.matches("(assert ").count(), 1);
                let assertions = |s: &str| {
                    s.split_once("(assert ")
                        .unwrap()
                        .1
                        .split_once("(check-sat)")
                        .unwrap()
                        .0
                        .to_owned()
                };
                assert_eq!(assertions(&case.theorem), assertions(&case.mutant));
                assert!(case.theorem[prefix.len()..].starts_with("(assert (let "));
                assert!(case.theorem[prefix.len()..].contains("(not "));
                assert!(case.mutant.ends_with("(check-sat)\n(get-model)\n"));
                for script in [&case.premises, &case.boundary, &case.theorem, &case.mutant] {
                    assert!(script.starts_with("(set-logic QF_BV)\n"));
                    assert_eq!(script.matches("(check-sat)").count(), 1);
                    assert!(script.contains(&format!("(define-sort W () (_ BitVec {w}))")));
                    assert_eq!(script.matches("(or (bvult (offset q ").count(), n);
                }
                if case.law == Law::Commute {
                    assert!(case.boundary.contains("(assert (bvugt h t))"));
                    assert!(!case.premises.contains("(distinct (head q) (tail q))"));
                }
            }
            assert!(ids.is_empty());
        }
    }
}

#[test]
fn live_wrapped_witnesses_must_replay_and_bad_indices_must_fail() {
    for (n, w) in [(3, 8), (1, 32)] {
        for case in generate_spatial_l13_lower(n, w).unwrap() {
            let mut row = verify::check(&case, n, w).unwrap_or_else(|e| panic!("{} {e}", case.id));
            row.model.insert("h".into(), n as u32);
            assert!(!replay::violates(case.law, n, &row.model));
        }
    }
}

#[test]
fn vacuous_queries_and_non_violating_models_are_errors() {
    let original = smt::emit(Law::Send, 3, 8);
    let mut case = original.clone();
    case.premises.clone_from(&original.theorem);
    assert!(matches!(verify::check(&case,3,8), Err(e) if e.contains("premises expected sat")));
    case = original.clone();
    case.boundary.clone_from(&original.theorem);
    assert!(matches!(verify::check(&case,3,8), Err(e) if e.contains("boundary expected sat")));
    case = original.clone();
    case.theorem.clone_from(&original.premises);
    assert!(matches!(verify::check(&case,3,8), Err(e) if e.contains("theorem expected unsat")));
    case = original.clone();
    case.mutant = original.premises.replace(
        "(check-sat)",
        "(assert (= t #x00000000))\n(check-sat)\n(get-model)",
    );
    assert!(matches!(verify::check(&case,3,8), Err(e) if e.contains("not reproduced")));
}

#[test]
fn replay_rejects_dirty_vacancies_and_non_violating_payloads() {
    let mut m = Model::from_iter(
        ["h", "t", "k", "committed", "b0", "b1", "b2", "dst", "x"]
            .map(|name| (name.to_string(), 0)),
    );
    m.insert("h".into(), 2);
    m.insert("k".into(), 1);
    assert!(!replay::violates(Law::Recv, 3, &m));
    m.insert("b2".into(), u32::MAX);
    assert!(replay::violates(Law::Recv, 3, &m));
    assert!(replay::violates(Law::Output, 3, &m));
    m.insert("dst".into(), 1);
    assert!(!replay::violates(Law::Recv, 3, &m));
    m.insert("b1".into(), 1);
    assert!(!replay::violates(Law::Output, 3, &m));
}

#[test]
fn bend_checks_literal_guard_values_and_reduces_emitted_clauses() {
    let g = generate_spatial_l13_lower_bend_laws(3, 32).unwrap();
    assert_eq!(g, generate_spatial_l13_lower_bend_laws(3, 32).unwrap());
    for gate in [
        "gates(H2L0C0{0n, 0n, 0n, src, dst}) == Gate{1n, 0n, 0n, 1n, 0n}",
        "gates(H2L1C0{0n, 0n, b0, src, dst}) == Gate{1n, 1n, 1n, 1n, 0n}",
        "gates(H2L3C1{b1, b2, b0, src, dst}) == Gate{0n, 1n, 0n, 0n, 0n}",
    ] {
        assert!(g.laws.contains(gate));
    }
    let mut bad = g.clone();
    bad.laws = bad
        .laws
        .replacen("Q1C0{b0, src, dst}", "Q1C0{0n, src, dst}", 1);
    assert!(oracle::check(&bad).is_err());
    let mut bad = g.clone();
    bad.proofs = g.proofs.replacen("{==}", "{!=}", 1);
    assert!(oracle::check(&bad).is_err());
}
