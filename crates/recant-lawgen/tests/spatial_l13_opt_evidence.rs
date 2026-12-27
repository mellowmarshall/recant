#![doc = "L13-Opt evidence contracts and external checker tests."]

use recant_lawgen::spatial_l13_opt::*;

fn standalone(script: &str) {
    assert!(script.starts_with("(set-logic QF_BV)\n"));
    assert!(script.contains("(declare-fun r0_0 () (_ BitVec 32))"));
    assert_eq!(script.matches("(check-sat)").count(), 1);
    let mut depth = 0;
    for ch in script.chars() {
        match ch {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        assert!(depth >= 0);
    }
    assert_eq!(depth, 0);
}

#[test]
fn deterministic_queries_share_the_exact_enabling_domain() {
    for id in LawId::ALL {
        for policy in Policy::ALL {
            let o = generate_spatial_l13_opt(id, policy).unwrap();
            assert_eq!(o, generate_spatial_l13_opt(id, policy).unwrap());
            standalone(&o.premises);
            let prefix = o.premises.strip_suffix("(check-sat)\n").unwrap();
            assert_eq!(prefix.matches("(assert ").count(), 1);
            assert!(prefix.contains("(bvule (bvadd "));
            assert!(prefix.contains("(bvuge "));
            assert!(!prefix.contains("(not "));
            for script in [&o.forward, &o.backward] {
                standalone(script);
                assert!(script.starts_with(prefix));
                assert_eq!(script.matches("(assert ").count(), 2);
                assert_eq!(script.matches("(not (and ").count(), 1);
                assert!(script.ends_with("(check-sat)\n"));
            }
            assert!(o.backward.len() > o.forward.len());
            match id {
                LawId::Coalesce => {
                    assert!(o.forward.contains("(concat r0_1 r0_0)"));
                    assert!(o.forward.contains("((_ extract 31 0) v0)"));
                    assert!(o.forward.contains("((_ extract 63 32) v0)"));
                    assert!(o.forward.contains("(bvuge (_ bv2 32) (_ bv2 32))"));
                    assert!(o.premises.contains("(= r1_1 (_ bv0 32))"));
                    assert_eq!(o.backward.matches("(concat ").count(), 4);
                }
                LawId::ContractRelay => {
                    for a in 0..REGISTERS {
                        assert!(prefix.contains(&format!("(= r1_{a} (_ bv0 32))")));
                    }
                    assert!(o.forward.contains("(_ bv3 32)"));
                    assert!(o.backward.contains("(= (_ bv0 32) r2_1)"));
                }
                LawId::RetimeSwap => {
                    assert!(o.forward.contains("(bvadd r0_0 (_ bv1 32))"));
                    assert_eq!(prefix.matches("(bvxor r0_1 r0_2)").count(), 1);
                    assert_eq!(
                        o.forward[prefix.len()..]
                            .matches("(bvxor r0_1 r0_2)")
                            .count(),
                        2
                    );
                    assert_eq!(o.backward.matches("(_ bv4294967295 32)").count(), 2);
                    assert!(o.backward.contains("(= v5 r0_0)"));
                }
            }
        }
    }
}

#[test]
fn every_negative_query_requests_a_model_of_the_broken_transition() {
    for fault in BrokenRewrite::ALL {
        for policy in Policy::ALL {
            let script = fault.refutation(policy).unwrap();
            assert_eq!(script, fault.refutation(policy).unwrap());
            standalone(&script);
            assert!(script.contains("(set-option :produce-models true)"));
            assert!(script.ends_with("(check-sat)\n(get-model)\n"));
            assert_eq!(script.matches("(not (and ").count(), 1);
            if fault == BrokenRewrite::Undersize {
                assert!(script.contains("(or (bvule (bvadd (_ bv1 32) (_ bv1 32)) (_ bv1 32)) (bvuge (_ bv0 32) (_ bv1 32)))"));
            }
        }
    }
}

#[test]
fn bend_contains_executable_equations_for_both_directions() {
    let g = generate_spatial_l13_opt_bend_laws().unwrap();
    assert_eq!(g, generate_spatial_l13_opt_bend_laws().unwrap());
    assert_eq!(g.count, 12);
    assert_eq!(g.laws.matches("\nlaw ").count(), g.count);
    assert_eq!(g.proofs.matches("  {==}\n").count(), g.count);
    assert!(
        g.proofs
            .starts_with("import Base\nimport ./LAWS.bend as Laws\n")
    );
    let defs = recant_lawgen::generate(&g.laws, "R", "Defs", &[]).unwrap();
    assert_eq!(defs.count, 12);
    for id in ["contract_relay", "coalesce", "retime_swap"] {
        for suffix in ["forward", "backward", "undo_source", "undo_target"] {
            let law = format!("opt_{id}_{suffix}");
            assert!(g.laws.contains(&format!("law {law}:\n")));
            assert!(g.proofs.contains(&format!("def Laws.{law}(")));
        }
    }
    for expr in [
        "deliver(relay_out(relay_in(send_a(",
        "deliver(direct(",
        "recv_b(recv_a(send_b(send_a(",
        "recv_frame(send_frame(",
        "send_frame(recv_frame(",
        "swap_right(swap_left(",
        "swap_left(swap_right(",
    ] {
        assert!(g.laws.contains(expr));
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: live Z3 spatial rewrite proofs and replay"]
fn live_z3_replays_all_models_and_rejects_vacuity() {
    let report = verify_spatial_l13_opt().unwrap();
    let json = report.json();
    let md = report.markdown();
    assert_eq!(json, report.json());
    assert_eq!(md, report.markdown());
    assert!(json.contains(r#""schema": "recant.lawgen.spatial_l13_opt.v1""#));
    assert_eq!(
        json.matches(r#""premises":"sat","forward":"unsat","backward":"unsat""#)
            .count(),
        12
    );
    assert_eq!(
        json.matches(r#""result":"sat","replayed":true,"counterexample":{"#)
            .count(),
        28
    );
    assert_eq!(md.matches("| sat | unsat | unsat |").count(), 12);
    assert_eq!(md.matches("| sat | yes |").count(), 28);
    assert_eq!(report.artifacts().len(), 66);
    assert!(json.contains(r#""proved": 24"#));
    assert!(json.contains(r#""refuted": 28"#));
    assert!(json.contains(r#""satisfiable_premises": 12"#));
    for law in LawId::ALL {
        assert!(json.contains(&format!("\"{law:?}\":1600")));
    }
    let mut o = generate_spatial_l13_opt(LawId::Coalesce, Policy::Priority).unwrap();
    o.premises.clone_from(&o.forward);
    assert!(matches!(prove(&o),Err(OptLawError::Solver(e)) if e.contains("premises expected sat")));
    let mut o = generate_spatial_l13_opt(LawId::ContractRelay, Policy::Priority).unwrap();
    o.backward.clone_from(&o.premises);
    assert!(
        matches!(prove(&o),Err(OptLawError::Solver(e)) if e.contains("backward expected unsat"))
    );
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs Bend 2 (bun); run with --ignored"]
fn live_bend_checks_generated_proofs() {
    use std::{fs, process::Command};
    let g = generate_spatial_l13_opt_bend_laws().unwrap();
    let dir = std::env::temp_dir().join(format!("recant-lawgen-opt-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("LAWS.bend"), g.laws).unwrap();
    fs::write(dir.join("PROOF.bend"), g.proofs).unwrap();
    let output = Command::new("bend")
        .arg("PROOF.bend")
        .current_dir(&dir)
        .output();
    fs::remove_dir_all(dir).unwrap();
    let output = output.expect("Bend 2 is required");
    assert!(output.status.success(), "{output:?}");
}
