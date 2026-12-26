//! Check the exported stream against independent observers and the priced ledger.

#[path = "../../../recant-syntax/tests/support/json.rs"]
#[allow(dead_code)]
pub(crate) mod json;

use crate::support::{core, timing};
use json::Value;
use recant_core_model::pipeline::Core;
use recant_core_model::tank;
use recant_core_model::trace::{
    Family, MAX_CYCLES, TraceConfig, trace_core, verify_forward_reverse_symmetry,
};
use recant_core_model::uop::Stage;
use recant_emu::asm::assemble;
use recant_emu::machine::Dir;

fn example() -> Core {
    let m =
        assemble(".mem 1\n.data 0, 13\nADDI r1, 7\nADDI r2, 3\nEXCH r1, [r4]\nADD r3, r2\nHALT")
            .unwrap()
            .machine;
    core(timing(), vec![m.clone(), m], true)
}

#[test]
fn phase_index_and_activity_match_the_pipeline_tank() {
    let tank = tank::trace_core(&mut example(), 100, true).unwrap();
    for (family, width) in [(Family::S2lal, 1), (Family::Lal2, 2)] {
        let config = TraceConfig {
            family,
            ..TraceConfig::default()
        };
        let trace = trace_core(&mut example(), 100, config).unwrap();
        assert_eq!(trace.cycles.len(), tank.rows.len());
        for (c, expected) in trace.cycles.iter().zip(&tank.rows) {
            assert_eq!(c.cycle, expected.cycle);
            assert_eq!(c.thread, c.cycle as usize % timing().threads);
            assert_eq!(c.phases.len(), 8 / width);
            assert_eq!(c.tank.cycle, c.cycle);
            assert_eq!(
                c.tank.stored_aj,
                (0.5 * expected.data_f * tank.vdd.powi(2) * 1e18).round() as u64
            );
            for (i, phase) in c.phases.iter().enumerate() {
                assert_eq!(phase.index, i);
                assert_eq!(
                    phase.active_se,
                    expected.op_stages[i * width..(i + 1) * width].iter().sum()
                );
            }
        }
    }
}

#[test]
fn dual_lanes_cross_each_latch_and_charge_once() {
    let result = verify_forward_reverse_symmetry(example(), 100, TraceConfig::default()).unwrap();
    let f = &result.forward;
    let first = &f.trace.cycles[0].stages[0];
    assert_eq!(first.lane_count(), 2);
    let [Some(a), Some(b)] = first.lanes else {
        panic!()
    };
    assert_eq!((a.thread, b.thread, a.pc, b.pc), (1, 1, 0, 1));
    let stages = [
        Stage::If,
        Stage::Id,
        Stage::Ex(0),
        Stage::Ex(1),
        Stage::Mem(0),
        Stage::Wb,
    ];
    for (k, stage) in stages.into_iter().enumerate() {
        let s = &f.trace.cycles[k].stages[k];
        assert_eq!(s.stage, stage);
        assert_eq!(s.lanes, first.lanes);
    }
    assert_eq!(f.trace.cycles.last().unwrap().stopped_threads, 2);
    for (leg, dir) in [(f, Dir::Forward), (&result.reverse, Dir::Backward)] {
        let mut totals = [0.0; 5];
        for row in &leg.trace.cycles {
            for s in &row.stages {
                assert!(s.lanes.iter().flatten().all(|op| op.dir == dir));
                let k = match s.stage {
                    Stage::If => 0,
                    Stage::Id => 1,
                    Stage::Ex(_) => 2,
                    Stage::Mem(_) => 3,
                    Stage::Wb => 4,
                };
                if s.lane_count() == 0 {
                    assert_eq!(s.energy.joules, 0.0);
                }
                totals[k] += s.energy.joules;
            }
        }
        for (sum, priced) in [
            (totals[0], leg.ledger.imem_reads.0),
            (totals[2], leg.ledger.datapath.0),
            (totals[3], leg.ledger.memory.0),
        ] {
            assert!((sum - priced).abs() <= 4.0 * f64::EPSILON * priced);
        }
        assert!(totals.iter().all(|j| *j > 0.0));
    }
}

#[test]
fn json_and_tsv_preserve_the_same_cycles_lanes_and_tags() {
    for family in Family::ALL {
        let config = TraceConfig {
            family,
            ..TraceConfig::default()
        };
        let t = trace_core(&mut example(), 100, config).unwrap();
        let replay = trace_core(&mut example(), 100, config).unwrap();
        let (encoded, tabular) = (t.to_json(), t.to_tsv());
        assert_eq!(encoded, replay.to_json());
        assert_eq!(tabular, replay.to_tsv());
        let Value::Obj(doc) = json::parse(&encoded).unwrap() else {
            panic!()
        };
        assert_eq!(doc["family"], Value::Str(family.name().into()));
        assert_eq!(doc["truncated"], Value::Bool(false));
        let Value::Arr(rows) = &doc["cycles"] else {
            panic!()
        };
        assert_eq!(rows.len(), t.cycles.len());
        let mut lines = tabular.lines();
        let header: Vec<_> = lines.next().unwrap().split('\t').collect();
        let col = |key: &str| header.iter().position(|s| *s == key).unwrap();
        let mut tags = std::collections::BTreeSet::new();
        for (row, c) in rows.iter().zip(&t.cycles) {
            let Value::Obj(row) = row else { panic!() };
            assert_eq!(row["cycle"], Value::Num(c.cycle as f64));
            let Value::Arr(stages) = &row["stages"] else {
                panic!()
            };
            let Value::Arr(phases) = &row["phases"] else {
                panic!()
            };
            assert_eq!(stages.len(), c.stages.len());
            assert_eq!(phases.len(), c.phases.len());
            for (i, p) in phases.iter().enumerate() {
                let Value::Obj(p) = p else { panic!() };
                let fields: Vec<_> = lines.next().unwrap().split('\t').collect();
                assert_eq!(fields.len(), header.len());
                assert_eq!(fields[col("cycle")], c.cycle.to_string());
                assert_eq!(fields[col("phase")], i.to_string());
                assert_eq!(p["phase"], Value::Num(i as f64));
                assert_eq!(
                    p["active_se"],
                    Value::Num(fields[col("active_se")].parse().unwrap())
                );
                assert_eq!(fields[col("recovered_aj")], c.tank.recovered_aj.to_string());
                for (s, actual) in stages.iter().zip(&c.stages) {
                    let Value::Obj(s) = s else { panic!() };
                    let Value::Str(name) = &s["stage"] else {
                        panic!()
                    };
                    let field = |suffix| fields[col(&format!("{name}_{suffix}"))];
                    assert_eq!(s["lanes"], Value::Num(actual.lane_count() as f64));
                    assert_eq!(field("lanes"), actual.lane_count().to_string());
                    assert_eq!(s["tag"], Value::Str(field("tag").into()));
                    assert_eq!(s["energy_j"], Value::Num(field("j").parse().unwrap()));
                    if actual.energy.joules > 0.0 {
                        tags.insert(field("tag"));
                    }
                    let Value::Arr(ops) = &s["ops"] else { panic!() };
                    assert_eq!(ops.len(), actual.lane_count());
                    for (k, op) in ops.iter().enumerate() {
                        let Value::Obj(op) = op else { panic!() };
                        let lane = actual.lanes[k].unwrap();
                        let kind = lane.instr.mnemonic();
                        assert_eq!(op["kind"], Value::Str(kind.into()));
                        assert_eq!(
                            field("ops").split(',').nth(k).unwrap(),
                            format!("{}:1:{}:{kind}", lane.thread, lane.pc)
                        );
                    }
                }
            }
        }
        assert_eq!(tags.into_iter().collect::<Vec<_>>(), ["[I]", "[M]", "[S]"]);
        assert!(lines.next().unwrap().contains("truncated=false"));
        assert_eq!(lines.next(), None);
    }
}

#[test]
fn cap_retains_a_complete_prefix_and_checks_the_suffix() {
    let full = trace_core(&mut example(), 100, TraceConfig::default()).unwrap();
    let n = full.cycles.len();
    for max_cycles in [0, 1, n - 1, n, n + 1] {
        let config = TraceConfig {
            max_cycles,
            ..TraceConfig::default()
        };
        let trace = trace_core(&mut example(), 100, config).unwrap();
        assert_eq!(trace.cycles, full.cycles[..n.min(max_cycles)]);
        assert_eq!(trace.closing, full.closing);
        assert_eq!(trace.truncated, max_cycles < n);
        let Value::Obj(doc) = json::parse(&trace.to_json()).unwrap() else {
            panic!()
        };
        assert_eq!(doc["truncated"], Value::Bool(max_cycles < n));
        assert_eq!(doc["total_cycles"], Value::Num(n as f64));
        assert!(
            trace
                .to_tsv()
                .lines()
                .last()
                .unwrap()
                .contains(&format!("truncated={}", max_cycles < n))
        );
    }
    let mut delayed = example().with_launch_offsets(&[20_000, 20_000]);
    let config = TraceConfig {
        max_cycles: usize::MAX,
        ..TraceConfig::default()
    };
    let trace = trace_core(&mut delayed, 100, config).unwrap();
    assert_eq!(trace.cycles.len(), MAX_CYCLES);
    assert!(trace.truncated);
    assert_eq!(trace.total_cycles(), delayed.cycle);
    assert_eq!(delayed.events.retired, 8);
    let mut bad = example().with_rom(0..1);
    let err = trace_core(
        &mut bad,
        100,
        TraceConfig {
            max_cycles: 1,
            ..config
        },
    )
    .unwrap_err();
    assert!(err.contains("ReadOnly"), "{err}");
}
