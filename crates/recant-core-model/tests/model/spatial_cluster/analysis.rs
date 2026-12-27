use crate::trace::json::{self, Value};
use recant_core_model::energy::{Gating, Hold, Prices, Tables};
use recant_core_model::events::Bits;
use recant_core_model::front_measured::{FrontPrices, MeasuredLedger};
use recant_core_model::spatial_cluster::*;
use recant_core_model::tank::analyze_snaps;
use recant_core_model::timing::Timing;
use recant_core_model::workload_suite::PipelineMode;

#[test]
fn phase_shift_preserves_charge_and_strictly_reduces_asymmetric_bursts() {
    let timing = Timing::at(10e6).unwrap();
    for dual in [false, true] {
        for mut t in canonical_clusters(dual) {
            let f = exec_forward(&t, SchedulePolicy::RoundRobin, 100).unwrap();
            let p = f.phases().unwrap();
            let bits = Bits::of(&timing, 32, &[], 0);
            let bits = if dual {
                bits.with_second_lane(&timing, 32)
            } else {
                bits
            };
            let floor = bits.core() * t.islands.len() as u64;
            assert_eq!(p.hold_stages, floor);
            let ticks = 8 * f.cycles() as usize;
            let mut aligned = vec![floor; ticks];
            let mut offset = aligned.clone();
            let mut c = 0.0;
            for (island, spec) in f.islands().iter().zip(&t.islands) {
                let trace = analyze_snaps(island.samples(), bits.core()).unwrap();
                c = trace.stage.c;
                let mut active: Vec<_> = trace
                    .rows
                    .into_iter()
                    .flat_map(|x| x.op_stages)
                    .map(|v| v.ceil() as u64)
                    .collect();
                for (x, y) in aligned.iter_mut().zip(&active) {
                    *x += y;
                }
                active.rotate_right(spec.phase_offset_ticks as usize);
                for (x, y) in offset.iter_mut().zip(active) {
                    *x += y;
                }
            }
            assert_eq!(p.synchronous.stages, aligned);
            assert_eq!(p.staggered.stages, offset);
            assert_eq!(aligned.iter().sum::<u64>(), offset.iter().sum::<u64>());
            assert_eq!(p.synchronous.mean_f, p.staggered.mean_f);
            for envelope in [&p.synchronous, &p.staggered] {
                assert_eq!(
                    envelope.peak_f,
                    *envelope.stages.iter().max().unwrap() as f64 * c
                );
                assert_eq!(
                    envelope.mean_f,
                    envelope.stages.iter().sum::<u64>() as f64 / ticks as f64 * c
                );
                assert!((envelope.peak_f / envelope.mean_f - envelope.papr).abs() < 1e-14);
            }
            assert!(p.staggered.papr < p.synchronous.papr);
            assert!(p.reduction_pct > 0.0);
            assert!(
                (p.reduction_pct - 100.0 * (1.0 - p.staggered.peak_f / p.synchronous.peak_f)).abs()
                    < 1e-12
            );
            for i in &mut t.islands {
                i.phase_offset_ticks = 0;
            }
            let zero = exec_forward(&t, SchedulePolicy::RoundRobin, 100)
                .unwrap()
                .phases()
                .unwrap();
            assert_eq!(zero.synchronous, p.synchronous);
            assert_eq!(zero.staggered, p.synchronous);
            assert_eq!(zero.reduction_pct, 0.0);
        }
    }
}

#[test]
fn measured_breakdown_and_full_clocked_memory_charges_match() {
    let tables = Tables::committed().unwrap();
    let p = Prices::all(&tables)
        .unwrap()
        .into_iter()
        .find(|p| p.hz == 10e6)
        .unwrap();
    let fp = FrontPrices::at(&tables, &p).unwrap();
    let timing = Timing::at(p.hz).unwrap();
    for mode in [PipelineMode::SingleIssue, PipelineMode::DualIssue] {
        let [_, _, t] = canonical_clusters(mode.dual());
        let f = exec_forward(&t, SchedulePolicy::ConsumerFirst, 100).unwrap();
        let costs = f.energy().unwrap();
        let mut sum = (0.0, 0.0);
        for (island, point) in f.islands().iter().zip(&costs.islands) {
            let bits = Bits::of(&timing, 32, &[1], island.machine().prog.len());
            let bits = if mode.dual() {
                bits.with_second_lane(&timing, 32)
            } else {
                bits
            };
            let l = MeasuredLedger::of(
                island.events(),
                &bits,
                (&p, &fp),
                p.etas()[0],
                Gating::Clocked,
                Hold::All,
            )
            .unwrap();
            assert_eq!(point.provenance, recant_energy::CALIBRATED);
            assert_eq!(point.clock_hz, 10e6);
            assert_eq!(point.eta, p.etas()[0]);
            assert_eq!(point.ledger, l);
            assert_eq!(point.measured.core_j, l.core());
            let total = [
                l.base.hold_mem,
                l.base.memory,
                l.base.rom_reads,
                l.base.imem_reads,
            ]
            .into_iter()
            .fold(l.core(), |(a, b), (x, y)| (a + x, b + y));
            assert_eq!(point.measured.total_j, total);
            let tank = analyze_snaps(island.samples(), bits.core()).unwrap();
            assert_eq!(point.ends[0].tank, tank.summary());
            sum.0 += total.0;
            sum.1 += total.1;
        }
        assert_eq!(costs.compute_j, sum);
        assert_eq!(costs.interconnect_fj, 13840);
        let links = 13840.0 * 1e-15;
        assert_eq!(costs.total_j, (sum.0 + links, sum.1 + links));
        let b = exec_backward(&f, SchedulePolicy::HighestChannelFirst)
            .unwrap()
            .energy()
            .unwrap();
        for (x, y) in costs.bridges.iter().zip(b.bridges) {
            assert_eq!(
                (x.oe_fj, x.eo_fj, x.total_fj()),
                (y.eo_fj, y.oe_fj, y.total_fj())
            );
        }
    }
}

#[test]
fn both_optical_boundaries_and_each_transport_are_charged_once() {
    use ArchDomain::*;
    use BridgeLinkKind::*;
    let [mut t, ..] = canonical_clusters(false);
    let bridge = &mut t.bridges[0];
    bridge.word_bits = 7;
    for (kind, rate) in [
        (SyncWire, 10),
        (HybridBond, 5),
        (SerDes, 625),
        (OpticalWdm, 25),
    ] {
        bridge.link = kind;
        for from in [Lal2, Optical] {
            for to in [Rtwo, Optical] {
                let energy = BridgeEnergy::of(bridge, from, to, 3);
                let path = [from == Optical, kind == OpticalWdm, to == Optical];
                let cost =
                    |pair: [bool; 2]| path.windows(2).filter(|&w| w == pair).count() as u128 * 2100;
                assert_eq!(energy.transport_fj, 21 * rate);
                assert_eq!(energy.eo_fj, cost([false, true]));
                assert_eq!(energy.oe_fj, cost([true, false]));
                assert_eq!(
                    energy.total_fj(),
                    21 * rate + cost([false, true]) + cost([true, false])
                );
                assert_eq!(BridgeEnergy::of(bridge, from, to, 0).total_fj(), 0);
            }
        }
    }
}

fn check_numbers(value: &Value) {
    match value {
        Value::Num(v) => assert!(v.is_finite() && v.to_bits() != (-0.0f64).to_bits()),
        Value::Obj(o) => o.values().for_each(check_numbers),
        Value::Arr(a) => a.iter().for_each(check_numbers),
        _ => {}
    }
}

#[test]
fn reports_reexecute_byte_exactly_and_parse_without_duplicate_keys() {
    let report = canonical_report().unwrap();
    let replay = canonical_report().unwrap();
    let encoded = report.to_json();
    let markdown = report.to_markdown();
    assert_eq!(encoded, replay.to_json());
    assert_eq!(markdown, replay.to_markdown());
    for output in [&encoded, &markdown] {
        assert!(output.contains("[I] UNCALIBRATED"));
        assert!(output.contains("[S] CALIBRATED 10 MHz"));
    }
    let doc = json::parse(&encoded).unwrap();
    check_numbers(&doc);
    let Value::Obj(doc) = doc else { panic!() };
    let Value::Arr(rows) = &doc["clusters"] else {
        panic!()
    };
    assert_eq!(rows.len(), 6);
    for (row, c) in rows.iter().zip(report.clusters) {
        let Value::Obj(row) = row else { panic!() };
        assert_eq!(row["policy_pairs"], Value::Num(16.0));
        assert_eq!(row["violations"], Value::Num(0.0));
        assert_eq!(row["retired_forward"], row["retired_backward"]);
        let Value::Obj(tank) = &row["tank"] else {
            panic!()
        };
        assert_eq!(
            tank["peak_reduction_pct"],
            Value::Num(c.phases.reduction_pct)
        );
        for key in ["tank", "bridges", "cluster"] {
            let Value::Obj(group) = &row[key] else {
                panic!()
            };
            assert_eq!(group["provenance"], Value::Str(PROVENANCE.into()));
        }
    }
    let [mut t, ..] = canonical_clusters(true);
    t.islands[0].name = "a|b\n\t\"\\🌐".into();
    t.bridges[0].name = "\u{0000}<z>".into();
    let report = Report {
        clusters: vec![ClusterReport::for_leg(&t, 100, true).unwrap()],
    };
    json::parse(&report.to_json()).unwrap();
    assert!(report.to_markdown().contains("a&#124;b"));
    assert!(!report.to_markdown().contains("<z>"));
}
