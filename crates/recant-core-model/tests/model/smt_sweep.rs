//! Integration tests for `recant_core_model::smt_sweep`:
//! multi-thread S2LAL/2LAL barrel sweep, park-at-peak retention breakeven
//! analyzer, fail-closed validation, and RFC 8259 JSON / Markdown rendering.

use crate::trace::json::{self, Value};
use recant_core_model::energy::{Gating, Hold, Prices, Tables};
use recant_core_model::pipeline::UnFetch;
use recant_core_model::smt_sweep::{
    Family, MAX_RETENTION_WINDOW, RetentionConfig, RetentionPolicy, SMT_SWEEP_SCHEMA_VERSION,
    SmtSweepConfig, analyze_retention_policies, render_retention_json, render_retention_markdown,
    render_smt_sweep_json, render_smt_sweep_markdown, run_smt_sweep, run_smt_sweep_with,
};
use recant_core_model::stop::breakeven;
use recant_emu::asm::assemble;
use recant_emu::machine::{Dir, Machine};
use recant_energy::calibrate::TYPICAL;

fn reversible_arx_park_machine() -> Machine {
    let src = "\
.mem 2
.data 0, 17, 29
.reg r1, 5
.reg r2, 9
.reg r3, 0
.reg r4, 1
ADDI r1, 3
ADDI r2, 7
XOR r5, r1
ADD r6, r2
PARK r5
EXCH r1, [r3]
ADDI r6, 11
MXOR r2, [r4]
ADDI r7, 13
ADDI r8, 19
WAKE r5
XOR r6, r5
HALT
";
    assemble(src).expect("valid reversible program").machine
}

#[test]
fn smt_sweep_scales_throughput_and_conserves_tank_energy_across_1_2_4_8_threads() {
    let template = reversible_arx_park_machine();
    for family in Family::ALL {
        for (gating, hold, dual_issue) in [
            (Gating::Clocked, Hold::All, true),
            (Gating::Ideal, Hold::Stopped, true),
            (Gating::Clocked, Hold::Stopped, false),
        ] {
            let cfg = SmtSweepConfig {
                thread_counts: vec![1, 2, 4, 8],
                family,
                limit_per_thread: 2_000,
                gating,
                hold,
                dual_issue,
                unfetch: UnFetch::Carried,
                stagger_stride_turns: 0,
            };
            let report = run_smt_sweep(&cfg, "arx_park_sweep", std::slice::from_ref(&template))
                .expect("valid sweep");
            assert_eq!(report.schema_version, SMT_SWEEP_SCHEMA_VERSION);
            assert_eq!(report.points.len(), 4);

            let expected_slots = [5, 5, 5, 8];
            let expected_phases = match family {
                Family::S2lal => 8,
                Family::Lal2 => 4,
            };
            for (pt, &slots) in report.points.iter().zip(&expected_slots) {
                assert_eq!(pt.barrel_slots, slots);
                assert_eq!(pt.family, family);
                assert_eq!(pt.phases_per_cycle, expected_phases);
                assert_eq!(pt.total_retired, 24 * pt.threads as u64);
                assert!(pt.total_cycles > 0);
                assert!((pt.ipc - pt.total_retired as f64 / pt.total_cycles as f64).abs() < 1e-12);
                assert!(pt.conservation_ok);
                assert!(pt.symmetry_ok);
                assert!(pt.peak_parked_regs >= pt.threads);
                assert!(pt.forward_core_j > 0.0 && pt.reverse_core_j > 0.0);
                let expected_e = (pt.forward_core_j + pt.reverse_core_j) / pt.total_retired as f64;
                assert!((pt.energy_per_retired_j - expected_e).abs() < 1e-24);

                let lhs = i128::try_from(pt.tank_input_aj).unwrap();
                let rhs = i128::try_from(pt.tank_recovered_aj).unwrap()
                    + i128::try_from(pt.tank_dissipated_aj).unwrap()
                    + pt.tank_stored_delta_aj;
                assert_eq!(lhs, rhs, "exact attojoule tank conservation");

                let expected_eta = pt.tank_recovered_aj as f64 / pt.tank_input_aj as f64;
                assert!((pt.effective_eta - expected_eta).abs() < 1e-12);
                assert!(pt.effective_eta > 0.5 && pt.effective_eta < 1.0);
                if dual_issue {
                    assert!(pt.pair_blocked_cycles > 0);
                } else {
                    assert_eq!(pt.pair_blocked_cycles, 0);
                }
            }

            assert!(report.points[0].ipc < report.points[1].ipc);
            assert!(report.points[1].ipc < report.points[2].ipc);
            if hold == Hold::All {
                assert!(
                    report.points[0].energy_per_retired_j > report.points[1].energy_per_retired_j
                );
                assert!(
                    report.points[1].energy_per_retired_j > report.points[2].energy_per_retired_j
                );
            }
        }
    }

    let staggered = SmtSweepConfig {
        thread_counts: vec![2, 4],
        stagger_stride_turns: 1,
        ..SmtSweepConfig::default()
    };
    let rep = run_smt_sweep(&staggered, "staggered", &[template]).expect("staggered sweep");
    assert!(rep.points.iter().all(|p| p.stall_cycles > 0));
    assert!(
        rep.points
            .iter()
            .all(|p| p.conservation_ok && p.symmetry_ok)
    );
}

#[test]
fn smt_sweep_fails_closed_on_invalid_configs_and_broken_cores() {
    let valid = reversible_arx_park_machine();
    let bad_configs = [
        SmtSweepConfig {
            thread_counts: vec![],
            ..SmtSweepConfig::default()
        },
        SmtSweepConfig {
            thread_counts: vec![0, 2],
            ..SmtSweepConfig::default()
        },
        SmtSweepConfig {
            thread_counts: vec![1, 17],
            ..SmtSweepConfig::default()
        },
        SmtSweepConfig {
            thread_counts: vec![2, 4, 2],
            ..SmtSweepConfig::default()
        },
        SmtSweepConfig {
            limit_per_thread: 0,
            ..SmtSweepConfig::default()
        },
        SmtSweepConfig {
            thread_counts: vec![8],
            stagger_stride_turns: 200_000,
            ..SmtSweepConfig::default()
        },
    ];
    for cfg in bad_configs {
        assert!(
            run_smt_sweep(&cfg, "invalid", std::slice::from_ref(&valid)).is_err(),
            "expected error for {cfg:?}"
        );
    }

    let default_cfg = SmtSweepConfig {
        thread_counts: vec![1, 2],
        ..SmtSweepConfig::default()
    };
    assert!(run_smt_sweep(&default_cfg, "empty", &[]).is_err());

    let wrong_len = run_smt_sweep_with(&default_cfg, "wrong_len", |_| Ok(vec![valid.clone()]));
    assert!(wrong_len.is_err());

    let empty_prog = Machine::new(Vec::new(), 32, 0);
    assert!(run_smt_sweep(&default_cfg, "empty_prog", &[empty_prog]).is_err());

    let mut backward = valid.clone();
    backward.dir = Dir::Backward;
    assert!(run_smt_sweep(&default_cfg, "backward", &[backward]).is_err());

    let burn_prog = assemble(".reg r1, 3\nBURN r1\nHALT").unwrap().machine;
    assert!(run_smt_sweep(&default_cfg, "burn", &[burn_prog]).is_err());

    let tiny_limit = SmtSweepConfig {
        thread_counts: vec![1],
        limit_per_thread: 2,
        ..SmtSweepConfig::default()
    };
    assert!(run_smt_sweep(&tiny_limit, "short_limit", &[valid]).is_err());
}

#[test]
fn retention_policy_analyzer_verifies_exact_breakeven_crossover() {
    let tables = Tables::committed().expect("committed tables");
    let prices = Prices::at(&tables, 10e6, TYPICAL, "stage2-10MHz").expect("10 MHz prices");
    let eta = prices.etas()[0];
    let expected_be = breakeven(&prices.restart, prices.hold_at(eta).0);
    let below = expected_be.floor() as u64;
    let above = expected_be.ceil() as u64;
    assert!((below as f64) < expected_be && (above as f64) > expected_be);

    let cfg = RetentionConfig {
        idle_windows: vec![1, 5, 10, below, above, 100, 500],
        gatings: vec![Gating::Ideal, Gating::Clocked],
    };
    let report = analyze_retention_policies(&cfg).expect("retention analysis");
    assert_eq!(report.schema_version, SMT_SWEEP_SCHEMA_VERSION);
    assert!(report.crossover_verified);
    assert!((report.breakeven_cycles - expected_be).abs() < 1e-12);
    assert_eq!(report.rows.len(), 14);

    for row in &report.rows {
        assert!(row.wake_verified);
        assert!((row.delta_j - (row.held_core_j - row.stopped_core_j)).abs() < 1e-24);
        if (row.idle_cycles as f64) < report.breakeven_cycles {
            assert!(row.held_core_j < row.stopped_core_j);
            assert!(row.delta_j < 0.0);
            assert_eq!(row.winner, RetentionPolicy::Held);
            assert!((row.policy_gated_core_j - row.held_core_j).abs() < 1e-24);
        } else {
            assert!(row.stopped_core_j < row.held_core_j);
            assert!(row.delta_j > 0.0);
            assert_eq!(row.winner, RetentionPolicy::Stopped);
            assert!((row.policy_gated_core_j - row.stopped_core_j).abs() < 1e-24);
        }
    }

    let bad_ret_configs = [
        RetentionConfig {
            idle_windows: vec![],
            gatings: vec![Gating::Ideal],
        },
        RetentionConfig {
            idle_windows: vec![0, 10],
            gatings: vec![Gating::Ideal],
        },
        RetentionConfig {
            idle_windows: vec![MAX_RETENTION_WINDOW + 1],
            gatings: vec![Gating::Ideal],
        },
        RetentionConfig {
            idle_windows: vec![10, 10],
            gatings: vec![Gating::Ideal],
        },
        RetentionConfig {
            idle_windows: vec![10],
            gatings: vec![],
        },
        RetentionConfig {
            idle_windows: vec![10],
            gatings: vec![Gating::Ideal, Gating::Ideal],
        },
    ];
    for bad in bad_ret_configs {
        assert!(analyze_retention_policies(&bad).is_err(), "{bad:?}");
    }
}

#[test]
fn json_and_markdown_renderers_are_deterministic_rfc8259_and_escaped() {
    let template = reversible_arx_park_machine();
    let cfg = SmtSweepConfig {
        thread_counts: vec![1, 2, 4],
        ..SmtSweepConfig::default()
    };
    let nasty_name = "arx|pipe\\slash`tick\"quote\nline2";
    let sweep = run_smt_sweep(&cfg, nasty_name, &[template]).expect("sweep");

    let json_a = sweep.to_json();
    let json_b = render_smt_sweep_json(&sweep);
    assert_eq!(json_a, json_b);
    let Value::Obj(doc) = json::parse(&json_a).expect("valid RFC 8259 JSON") else {
        panic!("expected root JSON object");
    };
    assert_eq!(
        doc["schema_version"],
        Value::Str(SMT_SWEEP_SCHEMA_VERSION.into())
    );
    assert_eq!(doc["workload"], Value::Str(nasty_name.into()));
    let Value::Arr(pts) = &doc["points"] else {
        panic!("expected points array");
    };
    assert_eq!(pts.len(), 3);

    let md = sweep.to_markdown();
    assert_eq!(md, render_smt_sweep_markdown(&sweep));
    assert!(md.contains("arx\\|pipe\\\\slash\\`tick\"quote line2"));

    let mut non_finite = sweep.clone();
    non_finite.points[0].ipc = f64::NAN;
    non_finite.points[0].forward_core_j = f64::INFINITY;
    non_finite.points[0].effective_eta = f64::NEG_INFINITY;
    let nf_json = non_finite.to_json();
    let Value::Obj(nf_doc) = json::parse(&nf_json).expect("non-finite floats serialize as null")
    else {
        panic!("expected object");
    };
    let Value::Arr(nf_pts) = &nf_doc["points"] else {
        panic!("expected points");
    };
    let Value::Obj(p0) = &nf_pts[0] else {
        panic!("expected point object");
    };
    assert_eq!(p0["ipc"], Value::Null);
    assert_eq!(p0["forward_core_j"], Value::Null);
    assert_eq!(p0["effective_eta"], Value::Null);
    assert!(non_finite.to_markdown().contains("n/a"));

    let ret = analyze_retention_policies(&RetentionConfig::default()).expect("retention");
    let ret_json = ret.to_json();
    assert_eq!(ret_json, render_retention_json(&ret));
    let Value::Obj(ret_doc) = json::parse(&ret_json).expect("valid retention JSON") else {
        panic!("expected object");
    };
    assert_eq!(
        ret_doc["schema_version"],
        Value::Str(SMT_SWEEP_SCHEMA_VERSION.into())
    );
    assert_eq!(ret_doc["crossover_verified"], Value::Bool(true));
    let ret_md = ret.to_markdown();
    assert_eq!(ret_md, render_retention_markdown(&ret));
    assert!(ret_md.contains("| Gating | Idle Cycles |"));

    println!("RFC8259_SWEEP={}", json_a.trim_end());
    println!("RFC8259_NONFINITE={}", nf_json.trim_end());
    println!("RFC8259_RETENTION={}", ret_json.trim_end());
}
