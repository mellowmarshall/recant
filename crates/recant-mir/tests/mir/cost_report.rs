use crate::report_helpers::{assert_strict_rfc8259, lowered};
use recant_mir::cost::{self, Events, Refused, Unbounded};
use recant_mir::cost_report::{
    COST_REPORT_SCHEMA, ProcCostBound, RANKING_TIE_BREAKER_RULE, RefusalKind, report, report_named,
    report_with_models,
};
use recant_mir::cost_target::project_all;
use recant_mir::ir::{Dir, FlagOp, Instr};
use recant_mir::target::{
    Adiabatic2LalCostModel, NativeHostCostModel, ParkWeights, PisaTCostModel, TargetArch,
    TargetCostModel,
};
use recant_mir::{parse, wf};

#[test]
fn straight_line_parsed_rmir_projects_all_four_targets_and_breakdown() {
    let rmir = "\
vars x y z

proc helper
begin(%0, %1, %2)
  %3 := %0 += 5
  %4 := %1 ^= %3
  (%5, %6) := swap(%4, %2)
  %7 := %5 <=> mem 0
  end(%3, %7, %6)

proc main
begin(%0, %1, %2)
  %3 := park %2
  (%4, %5, %6) := call helper(%0, %1, %3)
  %7 := wake %6
  %8 := burn %7
  end(%4, %5, %8)
";
    let m = parse::parse(rmir).expect("parses raw R-MIR");
    let checked = wf::check(&m).expect("well formed");
    let expected = project_all(&checked);

    let r1 = report_named("straight_line_rmir", &m);
    let r2 = report_named("straight_line_rmir", &m);
    assert_eq!(r1, r2);
    assert_eq!(r1.schema, COST_REPORT_SCHEMA);
    assert_eq!(r1.ranking_rule, RANKING_TIE_BREAKER_RULE);
    assert!(r1.wf_valid);
    assert!(r1.main_bounded());
    assert!(r1.all_bounded());
    assert_eq!(r1.bounded_proc_count(), 2);
    assert_eq!(r1.unbounded_proc_count(), 0);
    assert!(!r1.provenance.measured_hardware_energy);
    assert!(r1.provenance.disclaimer.contains("NOT measured"));

    let main_projs = match &r1.main.bound {
        ProcCostBound::Bounded(list) => list,
        other => panic!("expected bounded main, got {other:?}"),
    };
    assert_eq!(main_projs.len(), 4);
    let expected_main = expected.main.unwrap();
    for (idx, arch) in TargetArch::ALL.into_iter().enumerate() {
        let ap = r1.main.arch_projection(arch).expect("arch present");
        let model = arch.default_model();
        assert_eq!(ap.projection, expected_main[idx]);
        assert_eq!(ap.breakdown.arithmetic.count, 1);
        assert_eq!(ap.breakdown.xor_swap.count, 2);
        assert_eq!(ap.breakdown.control.count, 2);
        assert_eq!(ap.breakdown.memory.count, 1);
        assert_eq!(ap.breakdown.call_uncall.count, 1);
        assert_eq!(ap.breakdown.park_wake.count, 2);
        assert_eq!(ap.breakdown.burn.count, 1);
        assert_eq!(
            ap.breakdown.arithmetic.cost
                + ap.breakdown.xor_swap.cost
                + ap.breakdown.control.cost
                + ap.breakdown.memory.cost
                + ap.breakdown.call_uncall.cost
                + ap.breakdown.burn.cost,
            ap.projection.execution_cost
        );
        let pw = model.park_weights();
        assert_eq!(ap.breakdown.park_wake.cost, pw.park_cost + pw.wake_cost);
        assert_eq!(
            ap.total_cost,
            ap.projection.weighted_cost + ap.breakdown.park_wake.cost
        );
        assert!(ap.provenance.notes.contains("not measured"));
        assert!(ap.symbolic.expression.contains("[analytical]"));
    }

    assert_eq!(r1.main_ranking.len(), 4);
    assert_eq!(r1.main_ranking[0].rank, 1);
    assert_eq!(r1.main_ranking[0].arch, TargetArch::PisaT);
    assert_eq!(r1.main_ranking[3].arch, TargetArch::OpticalMzi);
    for w in r1.main_ranking.windows(2) {
        assert!(w[0].total_cost <= w[1].total_cost);
    }

    let j1 = r1.to_json();
    let j2 = r2.to_json();
    assert_eq!(j1, j2);
    let md1 = r1.to_markdown();
    let md2 = r2.to_markdown();
    assert_eq!(md1, md2);
    assert!(md1.contains("analytical_static_model"));
    assert!(md1.contains("measured_hardware_energy = false"));

    assert_strict_rfc8259(
        &j1,
        "assert doc['schema'] == 'recant.mir.cost_report.v1'\n\
assert doc['wf_valid'] is True and doc['all_bounded'] is True\n\
assert doc['provenance']['measured_hardware_energy'] is False\n\
assert len(doc['main']['projections']) == 4\n\
assert [r['rank'] for r in doc['main_ranking']] == [1, 2, 3, 4]\n\
assert doc['main_ranking'][0]['arch'] == 'pisa-t'\n\
assert doc['main']['projections'][2]['breakdown']['park_wake']['cost'] == 72",
    );
}

#[test]
fn strided_bounded_loops_and_recursive_procs_project_exact_bounds() {
    let looped = lowered(
        "k x y z
         procedure mix
           from k == 0 do
             k += 2; x += y * 3; x <=> y; x ^= m[0]
           loop skip until k == 6
         procedure main call mix; uncall mix; burn z",
    );
    let r = report_named("strided_loop_kernel", &looped);
    assert!(r.all_bounded());
    let checked = wf::check(&looped).expect("wf");
    let expected = project_all(&checked);
    for (idx, arch) in TargetArch::ALL.into_iter().enumerate() {
        let p = r.main.arch_projection(arch).expect("arch");
        assert_eq!(p.projection, expected.main.as_ref().unwrap()[idx]);
        assert_eq!(p.total_cost, p.projection.weighted_cost);
        assert_eq!(p.breakdown.memory.count, 6);
        assert_eq!(p.breakdown.burn.count, 1);
        assert_eq!(p.breakdown.call_uncall.count, 2);
        let helper = r.proc_report(Some(0)).expect("helper");
        let hp = helper.arch_projection(arch).expect("helper arch");
        assert_eq!(hp.projection, expected.procs[0].as_ref().unwrap()[idx]);
        assert_eq!(hp.breakdown.memory.count, 3);
    }

    let recursive = lowered(
        "k a procedure step_rec
         if k < 11 then
           if a == 0 then k += 2; call step_rec; k -= 2
           else k += 5; call step_rec; k -= 5 fi a == 0
         else skip fi k < 11
         procedure main call step_rec",
    );
    let rr = report_named("bounded_recursion", &recursive);
    assert!(rr.all_bounded());
    let inferred = cost::infer(&recursive).main.expect("bounded");
    for arch in TargetArch::ALL {
        let p = rr.main.arch_projection(arch).expect("arch");
        assert_eq!(p.projection.events, inferred);
    }
    assert_strict_rfc8259(
        &rr.to_json(),
        "assert doc['all_bounded'] is True\n\
assert doc['procs'][0]['name'] == 'step_rec'\n\
assert doc['procs'][0]['status'] == 'bounded'\n\
assert len(doc['procs'][0]['ranking']) == 4",
    );
}

#[test]
fn unbounded_loops_recursion_self_calls_and_overflow_blame_exact_refusals() {
    let bad_loop =
        lowered("k b procedure main from b == 0 do burn b; b += 1; k += 0 loop skip until k == 1");
    let r_loop = report(&bad_loop);
    assert!(!r_loop.main_bounded());
    assert!(r_loop.main_ranking.is_empty());
    let ref_loop = r_loop.main.refusal().expect("refusal");
    assert_eq!(ref_loop.kind, RefusalKind::UnboundedLoop);
    assert!(matches!(ref_loop.unbounded, Unbounded::Loop { .. }));
    assert!(ref_loop.blamed_ir.is_some());

    let mutual = lowered("k procedure a call b procedure b call a procedure main call a");
    let r_mut = report_named("mutual_cycle", &mutual);
    assert!(!r_mut.all_bounded());
    assert_eq!(
        r_mut.procs[0].refusal().expect("a").kind,
        RefusalKind::UnboundedCallee
    );
    assert_eq!(
        r_mut.procs[1].refusal().expect("b").kind,
        RefusalKind::MutualRecursion
    );
    assert_eq!(
        r_mut.procs[1].refusal().expect("b").callee_name.as_deref(),
        Some("a")
    );
    assert_eq!(
        r_mut.main.refusal().expect("main").kind,
        RefusalKind::UnboundedCallee
    );
    assert_eq!(
        r_mut.main.refusal().expect("main").callee_name.as_deref(),
        Some("a")
    );

    let bad_step = lowered(
        "k a procedure r
         if k < 11 then
           if a == 0 then k += 2; call r; k -= 2
           else k += 0; call r; k -= 0 fi a == 0
         else skip fi k < 11
         procedure main call r",
    );
    let r_step = report(&bad_step);
    let ref_step = r_step.procs[0].refusal().expect("step refusal");
    assert_eq!(ref_step.kind, RefusalKind::SelfCallRefused);
    assert_eq!(ref_step.refused, Some(Refused::Step));
    assert_eq!(ref_step.direction, Some(Dir::Forward));
    assert_eq!(
        r_step.main.refusal().expect("main").kind,
        RefusalKind::UnboundedCallee
    );

    let bad_tree = lowered(
        "k procedure r
         if k != 0 then k -= 1; call r; call r; k += 1 else skip fi k != 0
         procedure main call r",
    );
    let r_tree = report(&bad_tree);
    assert_eq!(
        r_tree.procs[0].refusal().expect("tree").refused,
        Some(Refused::Tree)
    );

    let bad_uncall = lowered(
        "k procedure r
         if k != 0 then k -= 1; uncall r; k += 1 else skip fi k != 0
         procedure main call r",
    );
    let r_uncall = report(&bad_uncall);
    assert_eq!(
        r_uncall.procs[0].refusal().expect("uncall").refused,
        Some(Refused::Uncall)
    );

    let bad_guard = lowered(
        "k y procedure r
         if k != y then k -= 1; call r; k += 1 else skip fi k != y
         procedure main call r",
    );
    let r_guard = report(&bad_guard);
    assert_eq!(
        r_guard.procs[0].refusal().expect("guard").refused,
        Some(Refused::Guard)
    );

    let overflow = lowered(
        "i j n procedure main
         from i == 0 do
           from j == 0 do j += 1 loop skip until j == n;
           i += 1
         loop skip until i == n",
    );
    let r_ovf = report(&overflow);
    assert_eq!(
        r_ovf.main.refusal().expect("ovf").kind,
        RefusalKind::CountOverflow
    );

    assert_strict_rfc8259(
        &r_step.to_json(),
        "assert doc['main_bounded'] is False and doc['unbounded_proc_count'] == 2\n\
assert doc['procs'][0]['refusal']['kind'] == 'self_call_refused'\n\
assert doc['procs'][0]['refusal']['refused'] == 'step'\n\
assert doc['procs'][0]['refusal']['direction'] == 'forward'\n\
assert doc['main']['refusal']['kind'] == 'unbounded_callee'\n\
assert doc['main']['refusal']['callee_name'] == 'r'",
    );
    assert!(r_step.to_markdown().contains("UNBOUNDED"));
}

#[test]
fn tie_breakers_escaping_zero_cost_and_malformed_modules_are_handled_cleanly() {
    let empty = lowered("x procedure main skip");
    let zero_report = report_named("name\"with\\esc\n\t\x01<&>", &empty);
    assert!(zero_report.all_bounded());
    assert_eq!(zero_report.main_ranking[0].arch, TargetArch::NativeHost);
    assert_eq!(zero_report.main_ranking[0].depth, 0);
    assert_eq!(zero_report.main_ranking[1].arch, TargetArch::PisaT);
    assert_eq!(zero_report.main_ranking[1].depth, 1);
    assert_eq!(zero_report.main_ranking[0].total_cost, 0);
    assert_eq!(zero_report.main_ranking[1].total_cost, 0);
    assert_eq!(zero_report.main_ranking[0].relative_to_best, Some(1.0));
    assert_eq!(zero_report.main_ranking[1].relative_to_best, Some(1.0));
    assert_eq!(zero_report.main_ranking[2].relative_to_best, None);
    assert_strict_rfc8259(
        &zero_report.to_json(),
        "assert doc['module_name'] == 'name\"with\\\\esc\\n\\t\\x01<&>'\n\
assert doc['main_ranking'][0]['arch'] == 'native-host'\n\
assert doc['main_ranking'][0]['relative_to_best'] == 1.0\n\
assert doc['main_ranking'][2]['relative_to_best'] is None",
    );

    let swap_only = lowered("x y procedure main x <=> y");
    let tied_pisa = PisaTCostModel::new(10, 1, 0, 0);
    let tied_adiabatic = Adiabatic2LalCostModel {
        swap_op: 10,
        control_op: 0,
        rail_pressure: 0,
        ..Default::default()
    };
    let tied_native = NativeHostCostModel {
        swap_op: 10,
        ..Default::default()
    };
    let models: [&dyn TargetCostModel; 3] = [&tied_adiabatic, &tied_pisa, &tied_native];
    let custom = report_with_models("tie_break", &swap_only, &models);
    assert_eq!(custom.main_ranking.len(), 3);
    assert_eq!(custom.main_ranking[0].arch, TargetArch::NativeHost);
    assert_eq!(custom.main_ranking[1].arch, TargetArch::PisaT);
    assert_eq!(custom.main_ranking[2].arch, TargetArch::Adiabatic2Lal);

    let malformed_rmir = "\
vars x

proc main
begin(%0)
  %1 := %0 += 1
  end(%0)
";
    let bad = parse::parse(malformed_rmir).expect("parses malformed R-MIR");
    let bad_rep = report_named("malformed_mod", &bad);
    assert!(!bad_rep.wf_valid);
    assert!(!bad_rep.wf_errors.is_empty());
    assert_eq!(bad_rep.main.bound, ProcCostBound::Skipped);
    assert!(!bad_rep.main.is_bounded());
    assert!(!bad_rep.main_bounded());
    assert!(bad_rep.main_ranking.is_empty());
    assert_strict_rfc8259(
        &bad_rep.to_json(),
        "assert doc['wf_valid'] is False and len(doc['wf_errors']) >= 1\n\
assert doc['main']['status'] == 'skipped' and doc['main']['refusal'] is None",
    );

    let unbounded =
        lowered("k b procedure main from b == 0 do burn b; b += 1; k += 0 loop skip until k == 1");
    let empty_unbounded = report_with_models("empty_unbounded", &unbounded, &[]);
    assert!(empty_unbounded.wf_valid);
    assert!(!empty_unbounded.main_bounded());
    assert_eq!(
        empty_unbounded.main.refusal().expect("refusal").kind,
        RefusalKind::UnboundedLoop
    );
    assert_strict_rfc8259(
        &empty_unbounded.to_json(),
        "assert doc['main_bounded'] is False and doc['main']['status'] == 'unbounded'\n\
assert doc['main']['refusal']['kind'] == 'unbounded_loop'",
    );

    let empty_bounded = report_with_models("empty_bounded", &empty, &[]);
    assert!(empty_bounded.main_bounded());
    assert!(
        empty_bounded
            .to_markdown()
            .contains("no target cost models supplied")
    );
}

struct CustomIoParkModel;

impl TargetCostModel for CustomIoParkModel {
    fn arch(&self) -> TargetArch {
        TargetArch::Adiabatic2Lal
    }

    fn events_cost(&self, Events(e): Events) -> u64 {
        e[0] + e[6] * 19
    }

    fn instr_cost(&self, instr: &Instr) -> u64 {
        match instr {
            Instr::Flag {
                op: FlagOp::Park { .. } | FlagOp::Wake { .. },
                ..
            } => 13,
            Instr::Flag { op, .. } if op.is_io() => 19,
            Instr::Update { .. } => 4,
            _ => 0,
        }
    }

    fn instr_depth(&self, _instr: &Instr) -> u64 {
        1
    }

    fn burn_word_cost(&self) -> u64 {
        100
    }

    fn hold_per_slot_step(&self) -> u64 {
        2
    }

    fn park_weights(&self) -> ParkWeights {
        ParkWeights {
            idle_step: 2,
            park_cost: 5,
            wake_cost: 7,
            parkz_cost: 3,
            wakez_cost: 11,
        }
    }
}

#[test]
fn custom_model_io_and_park_instr_costs_and_wake_weights_appear_in_breakdown() {
    let rmir = "\
vars x z

proc main
begin(%0, %1)
  %2 := in_exch %0
  %3 := park %2
  %4 := parkz %1
  %5 := wake %3
  %6 := wakez %4
  %7 := out_commit %5
  end(%7, %6)
";
    let m = parse::parse(rmir).expect("parses io+park R-MIR");
    let custom = CustomIoParkModel;
    let models: [&dyn TargetCostModel; 1] = [&custom];
    let rep = report_with_models("custom_io_park", &m, &models);
    assert!(rep.all_bounded());
    let ap = rep
        .main
        .arch_projection(TargetArch::Adiabatic2Lal)
        .expect("arch");
    assert_eq!(ap.breakdown.io.count, 2);
    assert_eq!(ap.breakdown.io.cost, 38);
    assert_eq!(ap.breakdown.park_wake.count, 4);
    assert_eq!(ap.breakdown.park_wake.cost, 88);
    let expected_exec = 2 * 19 + 4 * 13;
    assert_eq!(ap.projection.execution_cost, expected_exec);
    let park_switch_bidir = 2 * 7 + 2 * 11;
    assert_eq!(
        ap.breakdown.io.cost + ap.breakdown.park_wake.cost,
        expected_exec + park_switch_bidir
    );
    assert_eq!(
        ap.total_cost,
        ap.projection.weighted_cost + park_switch_bidir
    );
    let pw_term = ap
        .symbolic
        .terms
        .iter()
        .find(|t| t.category == "park_wake")
        .expect("park_wake term");
    assert_eq!(
        pw_term.weight_formula,
        "park_weights(park=5, wake=7, parkz=3, wakez=11)"
    );
    let io_term = ap
        .symbolic
        .terms
        .iter()
        .find(|t| t.category == "io")
        .expect("io term");
    assert_eq!(io_term.count, 2);
    assert_eq!(io_term.cost, 38);
    assert_strict_rfc8259(
        &rep.to_json(),
        "ap = doc['main']['projections'][0]\n\
assert ap['breakdown']['io'] == {'count': 2, 'cost': 38}\n\
assert ap['breakdown']['park_wake'] == {'count': 4, 'cost': 88}",
    );
}
