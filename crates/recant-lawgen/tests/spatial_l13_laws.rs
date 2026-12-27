#![doc = "Solver-independent catalog checks, including the one-slot readiness boundary."]

use recant_lawgen::spatial_l13_laws::{
    WIDTHS, generate_spatial_l13_bend_laws, generate_spatial_l13_laws,
};
use std::collections::BTreeSet;

#[test]
fn refuse_out_of_domain_bounds() {
    for n in [0, 5, usize::MAX] {
        assert!(generate_spatial_l13_laws(n, 8).is_err());
        assert!(generate_spatial_l13_bend_laws(n).is_err());
    }
    for w in [0, 1, 7, 9, 15, 24, 31, 33, 64, usize::MAX] {
        assert!(generate_spatial_l13_laws(1, w).is_err());
    }
}

#[test]
fn complete_deterministic_triples_share_the_exact_premises() {
    assert_eq!(WIDTHS, [8, 16, 32]);
    for n in 1..=4 {
        for w in WIDTHS {
            let cases = generate_spatial_l13_laws(n, w).unwrap();
            assert_eq!(cases, generate_spatial_l13_laws(n, w).unwrap());
            let mut expected = BTreeSet::from([
                "L13_SEND_UNSEND_INV",
                "L13_RECV_UNRECV_INV",
                "L13_UNSEND_SEND_INV",
                "L13_UNRECV_RECV_INV",
                "L13_ZERO_SLOT_PRESERVATION",
                "L13_NARROW_WIDTH_BOUNDS",
                "L13_REGION_ISOLATION",
                "L13_KAHN_DISJOINT_COMMUTE",
                "L13_COMMIT_IRREVERSIBLE",
                "L13_OPTICAL_EOE_MONOTONICITY",
                if n == 1 {
                    "L13_KAHN_SINGLE_SLOT_EXCLUSION"
                } else {
                    "L13_KAHN_SAME_CHAN_CONFLUENCE"
                },
            ]);
            for case in cases {
                assert!(expected.remove(case.id));
                let prefix = case.premises.strip_suffix("(check-sat)\n").unwrap();
                assert_eq!(prefix.matches("(assert ").count(), 1);
                assert!(
                    case.theorem
                        .strip_prefix(prefix)
                        .unwrap()
                        .starts_with("(assert ")
                );
                assert!(case.theorem.ends_with("(check-sat)\n"));
                assert!(!case.theorem.contains("(get-model)"));
                assert!(case.mutant.ends_with("(check-sat)\n(get-model)\n"));
                assert!(case.mutant.contains(case.fault));
                for script in [&case.premises, &case.theorem, &case.mutant] {
                    assert!(script.starts_with("(set-logic QF_BV)\n"));
                    assert_eq!(script.matches("(check-sat)").count(), 1);
                    assert!(script.contains(&format!("; {} N={n} W={w}", case.id)));
                    assert!(script.contains(&format!("(define-sort W () (_ BitVec {w}))")));
                    let mut depth = 0;
                    for ch in script
                        .lines()
                        .filter(|l| !l.starts_with(';'))
                        .flat_map(str::chars)
                    {
                        depth += match ch {
                            '(' => 1,
                            ')' => -1,
                            _ => 0,
                        };
                        assert!(depth >= 0);
                    }
                    assert_eq!(depth, 0);
                }
                let body = |s: &str| {
                    s.lines()
                        .filter(|l| {
                            !l.starts_with(';')
                                && *l != "(get-model)"
                                && !l.starts_with("(set-option")
                        })
                        .collect::<String>()
                };
                assert_ne!(body(&case.theorem), body(&case.mutant));
            }
            assert!(expected.is_empty());
        }
    }
}

#[test]
fn check_each_cell_transition_and_receipt_component() {
    for n in 1..=4 {
        let cases = generate_spatial_l13_laws(n, 32).unwrap();
        let proof = |id| &cases.iter().find(|c| c.id == id).unwrap().theorem;
        let empty = proof("L13_ZERO_SLOT_PRESERVATION");
        let width = proof("L13_NARROW_WIDTH_BOUNDS");
        if n > 1 {
            assert!(!proof("L13_KAHN_SAME_CHAN_CONFLUENCE").contains("(declare-fun y "));
        }
        for i in 0..n {
            assert!(empty.contains(&format!(
                "(or (resident q #x{i}) (= (slot{i} q) (_ bv0 32)))"
            )));
            assert!(width.contains(&format!("(=> (resident q #x{i}) (fits (slot{i} q) bits))")));
        }
        for post in [
            "(fifo (send q x))",
            "(fifo (recv q))",
            "(fifo (unsend q))",
            "(fifo (unrecv q x))",
            "(commit q)",
        ] {
            assert!(empty.contains(&format!("(wf {post})")));
            assert!(width.contains(&format!("(narrow {post} bits)")));
        }
        for guard in [
            "(bvugt bits (_ bv0 32))",
            "(bvult bits (_ bv32 32))",
            "(fits x bits)",
            "(fits (reg (recv q)) bits)",
            "(fits (reg (unsend q)) bits)",
            "(bvlshr x bits)",
        ] {
            assert!(width.contains(guard));
        }
        let commit = proof("L13_COMMIT_IRREVERSIBLE");
        for term in [
            "(wf partner)",
            "(distinct q partner)",
            "(= (commit q) (commit partner))",
            "(= (commit q) (commit p))",
            "(concat channel_q (at q (head q)))",
            "(concat channel_p (at p (head p)))",
            "(= (concat channel_q q) (concat channel_p p))",
        ] {
            assert!(commit.contains(term));
        }
    }
}

#[test]
fn cost_comparison_uses_all_four_links_and_cannot_wrap() {
    for w in WIDTHS {
        let cases = generate_spatial_l13_laws(1, w).unwrap();
        let optical = cases
            .iter()
            .find(|case| case.id == "L13_OPTICAL_EOE_MONOTONICITY")
            .unwrap();
        let proof = &optical.theorem;
        assert!(proof.contains("[I] UNCALIBRATED"));
        assert!(proof.contains(&format!("(bvugt c_eoe (_ bv0 {w}))")));
        for link in ["SyncWire", "HybridBond", "SerDes"] {
            assert!(proof.contains(&format!("(bvule OpticalWdm {link})")));
            assert!(proof.contains(&format!("(bvugt (bvadd ((_ zero_extend 1) {link}) ((_ zero_extend 1) c_eoe)) ((_ zero_extend 1) OpticalWdm))")));
        }
    }
}
