use crate::report_helpers::{assert_strict_rfc8259, lowered};
use recant_mir::cost_report;
use recant_mir::cost_tightness::{EventCounts, TightnessStatus, verify};
use recant_mir::interp::Stop;
use recant_mir::target::TargetArch;
use recant_mir::{parse, wf};

#[test]
fn all_events_include_both_call_directions_block_ends_and_horizons() {
    let m = lowered(
        "x y z
         procedure mix parkz z; x += y * 3; x <=> m[0]; wakez z
         procedure main call mix; uncall mix; park x; wake x; burn y; in_end y; out_commit x",
    );
    let r = verify(&m, &[vec![0, 8, 0, 4]], 64).unwrap();
    assert!(r.sound, "{r:?}");
    assert_eq!(
        r.runs[0].events,
        EventCounts {
            exec_instrs: 15,
            block_ends: 3,
            mem_ops: 2,
            park_wake_ops: 6,
            burn_ops: 1,
            io_ops: 2
        }
    );
    let bounds = cost_report::report(&m);
    for (j, arch) in TargetArch::ALL.into_iter().enumerate() {
        let row = &r.main.architectures[j];
        assert_eq!(row.arch, arch);
        assert_eq!(row.status, TightnessStatus::WithinBound);
        let p = bounds.main.arch_projection(arch).unwrap();
        let pw = arch.default_model().park_weights();
        let transitions = 2 * (pw.parkz_cost + pw.wakez_cost) + pw.park_cost + pw.wake_cost;
        assert_eq!(r.runs[0].costs[j], p.projection.weighted_cost + transitions);
        assert_eq!(row.dynamic_max, Some(p.total_cost));
        assert_eq!(row.static_bound, Some(p.total_cost));
        assert_eq!(row.tightness_ratio, Some(1.0));
        let helper = &r.procs[0].architectures[j];
        assert_eq!(
            helper.dynamic_max,
            Some(bounds.procs[0].arch_projection(arch).unwrap().total_cost)
        );
        assert_eq!(helper.tightness_ratio, Some(1.0));
    }
}

#[test]
fn target_specific_witnesses_are_first_maxima_and_ratios_preserve_slack() {
    let m = lowered(
        "a x y procedure main
         if a == 0 then x += y * 3 else x <=> y; x <=> y fi a == 0",
    );
    let inputs = [vec![0, 2, 5], vec![1, 2, 5], vec![2, 2, 5]];
    let r = verify(&m, &inputs, 32).unwrap();
    assert!(r.sound);
    assert_eq!(r.main.architectures[0].witness_input, Some(1));
    assert_eq!(r.main.architectures[2].witness_input, Some(0));
    for (j, row) in r.main.architectures.iter().enumerate() {
        let best = r.runs.iter().map(|run| run.costs[j]).max().unwrap();
        assert_eq!(row.dynamic_max, Some(best));
        assert_eq!(
            row.witness_input,
            r.runs.iter().position(|run| run.costs[j] == best)
        );
        assert_eq!(row.tightness_ratio, Some(1.0));
    }
    let short = verify(&m, &inputs[..1], 32).unwrap();
    assert!(short.sound);
    assert_eq!(short.main.architectures[0].tightness_ratio, Some(0.5));
}

#[test]
fn recursion_is_measured_per_activation_and_loop_iterations_are_inclusive() {
    let m = lowered(
        "k x
         procedure recurse if k < 3 then k += 1; call recurse; k -= 1 else skip fi k < 3
         procedure main call recurse; from x == 0 do x += 1 loop skip until x == 3",
    );
    assert!(wf::check(&m).is_ok());
    let report = verify(&m, &[vec![2, 0], vec![0, 0]], 100).unwrap();
    assert!(report.sound, "{report:?}");
    assert_eq!(report.runs[1].events.exec_instrs, 13);
    let row = &report.procs[0].architectures[0];
    assert_eq!(row.witness_input, Some(1));
    assert_eq!(row.dynamic_max, Some(6));
    assert_eq!(report.main.architectures[0].dynamic_max, Some(9));
}

#[test]
fn refusals_unvisited_and_stopped_procedures_never_claim_sound_measurements() {
    let m = lowered(
        "k b procedure unused k += 1
         procedure spin from b == 0 do burn b; b += 1; k += 0 loop skip until k == 1
         procedure main call spin",
    );
    let r = verify(&m, &[vec![1, 0]], 32).unwrap();
    assert!(!r.sound);
    assert_eq!(r.runs[0].stop, None);
    for p in [&r.main, &r.procs[1]] {
        assert!(p.refusal.is_some());
        for a in &p.architectures {
            assert_eq!(a.status, TightnessStatus::StaticUnbounded);
            assert_eq!(a.static_bound, None);
            assert_eq!(a.tightness_ratio, None);
            assert_eq!(a.witness_input, Some(0));
            assert!(a.dynamic_max.is_some());
        }
    }
    let unseen = &r.procs[0].architectures[0];
    assert_eq!(unseen.status, TightnessStatus::NotObserved);
    assert_eq!((unseen.dynamic_max, unseen.witness_input), (None, None));
    let m = lowered("x procedure f x += 1; x += 2 procedure main call f");
    let stopped = verify(&m, &[vec![0]], 2).unwrap();
    assert_eq!(stopped.runs[0].stop, Some(Stop::Fuel));
    assert_eq!(stopped.runs[0].events.exec_instrs, 2);
    assert!(!stopped.sound);
    for p in [&stopped.main, &stopped.procs[0]] {
        assert_eq!(p.architectures[0].status, TightnessStatus::Incomplete);
        assert_eq!(p.architectures[0].dynamic_max, Some(1));
    }
}

#[test]
fn invalid_inputs_or_malformed_module_return_errors() {
    let m = lowered("x procedure main skip");
    assert!(verify(&m, &[], 10).is_err());
    assert!(verify(&m, &[vec![0]], 0).is_err());
    assert!(verify(&m, &[vec![]], 1).is_err());
    let bad =
        parse::parse("vars x\n\nproc main\nbegin(%0)\n  %1 := %0 += %0\n  end(%1)\n").unwrap();
    assert!(verify(&bad, &[vec![0]], 2).is_err());
}

#[test]
fn tightness_certificates_escape_names_and_guard_non_finite_ratios() {
    let mut m = lowered("x procedure main skip");
    m.main.name = "a|\\`\"\u{0}\u{1f}\n".into();
    let mut report = verify(&m, &[vec![7]], 1).unwrap();
    assert_eq!(report.main.architectures[0].static_bound, Some(0));
    assert_eq!(report.main.architectures[0].tightness_ratio, Some(1.0));
    let other = verify(&m, &[vec![7]], 1).unwrap();
    assert_eq!(other.to_json(), report.to_json());
    assert_eq!(other.to_markdown(), report.to_markdown());
    assert!(report.to_markdown().contains(r"a\|\\\`"));
    for (i, value) in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY]
        .into_iter()
        .enumerate()
    {
        report.main.architectures[i + 1].tightness_ratio = Some(value);
    }
    assert!(!report.to_markdown().contains("NaN"));
    assert_strict_rfc8259(
        &report.to_json(),
        r#"
def check_sorted(x):
    if isinstance(x, dict):
        assert list(x) == sorted(x)
        for v in x.values(): check_sorted(v)
    if isinstance(x, list):
        for v in x: check_sorted(v)
check_sorted(doc)
assert doc['schema_version'] == '1.0.0' and doc['sound']
assert doc['main']['name'].endswith('"\x00\x1f\n')
assert [a['tightness_ratio'] for a in doc['main']['architectures']] == [1,None,None,None]
assert doc['runs'][0]['events']['block_ends'] == 1
assert [a['arch'] for a in doc['runs'][0]['costs']] == ['pisa-t','adiabatic-2lal','optical-mzi','native-host']
"#,
    );
}
