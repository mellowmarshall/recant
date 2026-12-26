use crate::report_helpers::{assert_strict_rfc8259, lowered};
use recant_ast::diag::Code;
use recant_mir::charge_audit::{
    CHARGE_AUDIT_SCHEMA, ChargeClassification, ChargeSiteKind, RoundtripConfig, RoundtripOutcome,
    audit, audit_named, audit_with_roundtrip,
};
use recant_mir::interp::Stop;
use recant_mir::{cost, parse};

#[test]
fn zero_burn_reversible_kernel_with_parks_verifies_sites_involution_and_roundtrip() {
    let rmir = "\
vars a b zero_slot

proc mix
begin(%0, %1, %2)
  %3 := %0 += 7
  (%4, %5) := swap(%3, %1)
  end(%4, %5, %2)

proc main
begin(%0, %1, %2)
  %3 := park %1
  %4 := parkz %2
  %5 := %0 += 3
  %6 := wake %3
  %7 := wakez %4
  (%8, %9, %10) := call mix(%5, %6, %7)
  end(%8, %9, %10)
";
    let m = parse::parse(rmir).expect("parses raw R-MIR");
    let cfg = RoundtripConfig::new(vec![10, 20, 0], 128);
    let cert1 = audit_with_roundtrip("zero_burn_park_kernel", &m, &cfg);
    let cert2 = audit_with_roundtrip("zero_burn_park_kernel", &m, &cfg);
    assert_eq!(cert1, cert2);
    assert_eq!(cert1.schema, CHARGE_AUDIT_SCHEMA);
    assert_eq!(cert1.classification, ChargeClassification::ZeroBurn);
    assert!(cert1.is_sound());
    assert!(cert1.wf_valid);
    assert!(cert1.park_valid);
    assert!(cert1.wf_violations.is_empty());
    assert!(cert1.park_violations.is_empty());

    assert_eq!(cert1.sites.len(), 4);
    assert_eq!(cert1.park_sites().count(), 2);
    assert_eq!(cert1.wake_sites().count(), 2);
    assert_eq!(cert1.burn_sites().count(), 0);
    assert_eq!(cert1.sites[0].kind, ChargeSiteKind::Park);
    assert_eq!(cert1.sites[0].proc_name, "main");
    assert_eq!(cert1.sites[0].block, 0);
    assert_eq!(cert1.sites[0].instr_index, 0);
    assert_eq!(cert1.sites[0].slot, Some(1));
    assert_eq!(cert1.sites[0].var_name.as_deref(), Some("b"));
    assert_eq!(cert1.sites[1].kind, ChargeSiteKind::ParkZero);
    assert_eq!(cert1.sites[1].slot, Some(2));
    assert_eq!(cert1.sites[1].var_name.as_deref(), Some("zero_slot"));
    assert_eq!(cert1.sites[2].kind, ChargeSiteKind::Wake);
    assert_eq!(cert1.sites[2].var_name.as_deref(), Some("b"));
    assert_eq!(cert1.sites[3].kind, ChargeSiteKind::WakeZero);
    assert_eq!(cert1.sites[3].var_name.as_deref(), Some("zero_slot"));

    assert_eq!(cert1.op_ratios.burn_ops, 0);
    assert_eq!(cert1.op_ratios.erased_bits, 0);
    assert_eq!(cert1.op_ratios.park_wake_ops, 4);
    assert_eq!(cert1.op_ratios.reversible_ops, 8);
    assert_eq!(cert1.op_ratios.reversible_fraction, 1.0);
    assert_eq!(cert1.op_ratios.burn_fraction, 0.0);
    assert_eq!(cert1.op_ratios.reversible_to_burn_ratio, None);
    assert_eq!(cert1.op_ratios.worst_case_burn_words, Some(0));

    assert!(cert1.main.all_values_clean);
    assert!(cert1.main.ssa_value_count > 0);
    assert!(cert1.procs[0].all_values_clean);
    assert!(cert1.procs[0].summary_settled);

    assert!(cert1.involution.holds);
    assert!(cert1.involution.module_ir_equal);
    assert!(cert1.involution.module_text_equal);
    assert!(cert1.involution.all_procs_ir_equal);
    assert!(cert1.involution.inverse_wf_valid);
    assert!(cert1.involution.inverse_park_valid);

    let rt = cert1.roundtrip.as_ref().expect("roundtrip present");
    assert!(rt.parity_verified);
    assert_eq!(rt.outcome, RoundtripOutcome::Matched);
    assert_eq!(rt.forward_result.as_deref(), Some([20, 20, 0].as_slice()));
    assert_eq!(rt.forward_steps, rt.backward_steps);
    assert_eq!(rt.forward_steps, rt.inverse_module_steps);

    let j1 = cert1.to_json();
    assert_eq!(j1, cert2.to_json());
    let md1 = cert1.to_markdown();
    assert_eq!(md1, cert2.to_markdown());
    assert!(md1.contains("`ZeroBurn`"));
    assert!(md1.contains("zero_slot"));

    assert_strict_rfc8259(
        &j1,
        "assert doc['schema'] == 'recant.mir.charge_audit.v1'\n\
assert doc['classification'] == 'ZeroBurn'\n\
assert doc['sound'] is True and doc['wf_valid'] is True and doc['park_valid'] is True\n\
assert doc['op_ratios']['reversible_to_burn_ratio'] is None\n\
assert doc['involution']['holds'] is True\n\
assert doc['roundtrip']['parity_verified'] is True\n\
assert doc['roundtrip']['outcome']['kind'] == 'matched'\n\
assert len(doc['sites']) == 4 and doc['sites'][1]['var_name'] == 'zero_slot'",
    );
}

#[test]
fn burning_kernels_classify_bounded_burn_with_ratios_and_horizon_roundtrip() {
    let looped_burn = lowered(
        "k x scratch
         procedure main
           from k == 0 do
             scratch += x;
             burn scratch;
             k += 2
           loop skip until k == 6",
    );
    let cfg = RoundtripConfig::new(vec![0, 9, 0], 256);
    let cert = audit_with_roundtrip("bounded_burn_loop", &looped_burn, &cfg);
    assert_eq!(cert.classification, ChargeClassification::BoundedBurn);
    assert!(cert.is_sound());
    assert!(cert.wf_valid);
    assert!(cert.park_valid);
    assert_eq!(cert.burn_sites().count(), 1);
    let burn_site = cert.burn_sites().next().expect("burn site");
    assert_eq!(burn_site.kind, ChargeSiteKind::Burn);
    assert_eq!(burn_site.slot, Some(2));
    assert_eq!(burn_site.var_name.as_deref(), Some("scratch"));

    assert_eq!(cert.op_ratios.burn_ops, 1);
    assert_eq!(cert.op_ratios.erased_bits, 32);
    assert_eq!(cert.op_ratios.reversible_ops, 2);
    assert_eq!(cert.op_ratios.reversible_to_burn_ratio, Some(2.0));
    assert_eq!(cert.op_ratios.worst_case_burn_words, Some(3));
    assert_eq!(cert.op_ratios.worst_case_erased_bits, Some(96));

    assert!(cert.involution.holds);
    assert!(cert.involution.inverse_wf_valid);

    let rt = cert.roundtrip.as_ref().expect("roundtrip");
    assert!(!rt.parity_verified);
    assert_eq!(
        rt.outcome,
        RoundtripOutcome::BackwardStopped {
            stop: Stop::Horizon,
            inverse_stop: Some(Stop::Horizon),
        }
    );

    assert_strict_rfc8259(
        &cert.to_json(),
        "assert doc['classification'] == 'BoundedBurn'\n\
assert doc['op_ratios']['burn_ops'] == 1\n\
assert doc['op_ratios']['worst_case_burn_words'] == 3\n\
assert doc['op_ratios']['reversible_to_burn_ratio'] == 2.0\n\
assert doc['roundtrip']['outcome']['kind'] == 'backward_stopped'\n\
assert doc['roundtrip']['outcome']['stop'] == 'SHorizon'\n\
assert doc['roundtrip']['outcome']['inverse_stop'] == 'SHorizon'",
    );
    assert!(cert.to_markdown().contains("`BoundedBurn`"));
}

#[test]
fn unbounded_burn_and_park_faulted_and_malformed_modules_classify_charge_fault() {
    let unbounded_burn =
        lowered("k b procedure main from b == 0 do burn b; b += 1; k += 0 loop skip until k == 1");
    let ub_cert = audit_named("unbounded_burn", &unbounded_burn);
    assert_eq!(ub_cert.classification, ChargeClassification::ChargeFault);
    assert!(!ub_cert.is_sound());
    assert!(ub_cert.wf_valid);
    assert!(ub_cert.park_valid);
    assert!(ub_cert.classification_reason.contains("upper bound"));

    let fault_cases = [
        ("x procedure main park x; park x; wake x", Code::ParkParked),
        ("x procedure main wake x", Code::WakeLive),
        ("x procedure main park x; wakez x", Code::WakeMode),
        (
            "x procedure main park x; x += 1; wake x",
            Code::ParkedAccess,
        ),
        ("x procedure main park x", Code::EndParked),
        (
            "a x procedure main if a == 0 then park x else skip fi a == 0",
            Code::JoinFlags,
        ),
    ];
    for (src, expected_code) in fault_cases {
        let m = lowered(src);
        let cert = audit(&m);
        assert_eq!(
            cert.classification,
            ChargeClassification::ChargeFault,
            "src={src}"
        );
        assert!(cert.wf_valid, "src={src}");
        assert!(!cert.park_valid, "src={src}");
        assert!(
            cert.park_violations.iter().any(|v| v.code == expected_code),
            "expected {expected_code:?}, got {:?} for {src}",
            cert.park_violations
        );
        assert!(cert.involution.holds);
        assert!(cert.involution.inverse_wf_valid);
        assert!(!cert.involution.inverse_park_valid);
        assert_strict_rfc8259(
            &cert.to_json(),
            "assert doc['classification'] == 'ChargeFault'\n\
assert doc['park_valid'] is False and len(doc['park_violations']) >= 1\n\
assert doc['involution']['inverse_park_valid'] is False",
        );
    }

    let malformed_rmir = "\
vars x

proc main
begin(%0)
  %1 := park %0
  end(%0)
";
    let malformed = parse::parse(malformed_rmir).expect("parses malformed R-MIR");
    let cfg = RoundtripConfig::new(vec![0], 16);
    let mf_cert = audit_with_roundtrip("malformed_park", &malformed, &cfg);
    assert_eq!(mf_cert.classification, ChargeClassification::ChargeFault);
    assert!(!mf_cert.wf_valid);
    assert!(!mf_cert.park_valid);
    assert!(!mf_cert.involution.inverse_wf_valid);
    assert!(!mf_cert.involution.inverse_park_valid);
    assert!(!mf_cert.wf_violations.is_empty());
    assert_eq!(mf_cert.sites.len(), 1);
    assert_eq!(mf_cert.sites[0].var_name.as_deref(), Some("x"));
    assert_eq!(
        mf_cert.roundtrip.as_ref().expect("rt").outcome,
        RoundtripOutcome::SkippedMalformed
    );
    let mf_md = mf_cert.to_markdown();
    assert!(mf_md.contains("| n/a |"));
    assert!(!mf_md.contains("| unbounded |"));
    assert_strict_rfc8259(
        &mf_cert.to_json(),
        "assert doc['classification'] == 'ChargeFault'\n\
assert doc['wf_valid'] is False and len(doc['wf_violations']) >= 1\n\
assert doc['involution']['inverse_wf_valid'] is False\n\
assert doc['roundtrip']['outcome']['kind'] == 'skipped_malformed'",
    );
    assert_eq!(
        RoundtripOutcome::InverseMalformed.kind_str(),
        "inverse_malformed"
    );
}

#[test]
fn transitive_call_graph_burn_reachability_distinguishes_callers_from_uncalled_helpers() {
    let unbounded_caller_of_burn = lowered(
        "k b x
         procedure burn_leaf
           burn x
         procedure bad_caller
           from b == 0 do
             call burn_leaf;
             b ^= k;
             k += 0
           loop skip until k == 1
         procedure main
           x += 1",
    );
    assert!(cost::infer(&unbounded_caller_of_burn).procs[1].is_err());
    let c1 = audit_named("unbounded_burn_caller", &unbounded_caller_of_burn);
    assert_eq!(c1.classification, ChargeClassification::ChargeFault);
    assert!(c1.wf_valid && c1.park_valid);
    assert_eq!(c1.procs[0].worst_case_burn_words, Some(1));
    assert_eq!(c1.procs[1].burn_ops, 0);
    assert!(c1.procs[1].burn_unbounded_reason.is_some());
    assert_eq!(c1.main.worst_case_burn_words, Some(0));
    assert!(c1.main.burn_unbounded_reason.is_none());
    assert!(c1.classification_reason.contains("bad_caller"));

    let mutual_cycle_reaches_burn = lowered(
        "x
         procedure burn_leaf
           burn x
         procedure a
           call b
         procedure b
           call burn_leaf;
           call a
         procedure main
           x += 1",
    );
    assert!(cost::infer(&mutual_cycle_reaches_burn).procs[1].is_err());
    assert!(cost::infer(&mutual_cycle_reaches_burn).procs[2].is_err());
    let c2 = audit_named("mutual_cycle_burn", &mutual_cycle_reaches_burn);
    assert_eq!(c2.classification, ChargeClassification::ChargeFault);
    assert!(c2.procs[1].burn_unbounded_reason.is_some());
    assert!(c2.procs[2].burn_unbounded_reason.is_some());
    assert_eq!(c2.main.worst_case_burn_words, Some(0));

    let unbounded_main_beside_uncalled_burn = lowered(
        "k b x
         procedure unused_burn
           burn x
         procedure main
           from b == 0 do
             x += 1;
             b ^= k;
             k += 0
           loop skip until k == 1",
    );
    assert!(
        cost::infer(&unbounded_main_beside_uncalled_burn)
            .main
            .is_err()
    );
    let c3 = audit_named(
        "unbounded_main_uncalled_burn",
        &unbounded_main_beside_uncalled_burn,
    );
    assert_eq!(c3.classification, ChargeClassification::BoundedBurn);
    assert!(c3.is_sound());
    assert_eq!(c3.procs[0].worst_case_burn_words, Some(1));
    assert_eq!(c3.main.worst_case_burn_words, Some(0));
    assert!(c3.main.burn_unbounded_reason.is_none());
    assert_eq!(c3.op_ratios.worst_case_burn_words, Some(0));
    assert_strict_rfc8259(
        &c3.to_json(),
        "assert doc['classification'] == 'BoundedBurn'\n\
assert doc['main']['worst_case_burn_words'] == 0\n\
assert doc['main']['burn_unbounded_reason'] is None",
    );
}

#[test]
fn roundtrip_edge_cases_and_json_escaping_are_deterministic() {
    let parkz_mod = lowered("x procedure main parkz x; wakez x");
    let bad_width = audit_with_roundtrip(
        "esc\"\\name\n\t\x02<&>",
        &parkz_mod,
        &RoundtripConfig::new(vec![], 16),
    );
    assert_eq!(
        bad_width.roundtrip.as_ref().expect("rt").outcome,
        RoundtripOutcome::InvalidStoreWidth {
            expected_min: 1,
            provided: 0,
        }
    );
    assert_strict_rfc8259(
        &bad_width.to_json(),
        "assert doc['module_name'] == 'esc\"\\\\name\\n\\t\\x02<&>'\n\
assert doc['roundtrip']['outcome']['kind'] == 'invalid_store_width'",
    );

    let nonzero_parkz = audit_with_roundtrip(
        "parkz_nonzero",
        &parkz_mod,
        &RoundtripConfig::new(vec![42], 16),
    );
    assert_eq!(
        nonzero_parkz.roundtrip.as_ref().expect("rt").outcome,
        RoundtripOutcome::ForwardStopped { stop: Stop::Null }
    );

    let strided = lowered("k procedure main from k == 0 do k += 1 loop skip until k == 20");
    let fuel_stop = audit_with_roundtrip("fuel_tight", &strided, &RoundtripConfig::new(vec![0], 4));
    assert_eq!(
        fuel_stop.roundtrip.as_ref().expect("rt").outcome,
        RoundtripOutcome::ForwardStopped { stop: Stop::Fuel }
    );
}
