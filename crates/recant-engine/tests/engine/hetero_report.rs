//! Independent workload oracles, exact placement checks and portable reports.

use crate::spatial_fabric_report::strict_json::parse_strict;

use recant_ast::runs::{Outcome, runs};
use recant_engine::gals_exec::{Dir, IslandClock};
use recant_engine::hetero_bridge::IslandTech;
use recant_engine::hetero_report::{Architecture::*, Conditions, compare_fft8, compare_workloads};
use recant_engine::hybrid_partition::Domain::{Adiabatic2Lal as E, PhotonicLn as P};
use recant_workloads::chacha20::quarter_round;
use recant_workloads::fft::{Cq15, fft_q15};

fn fft_output() -> Vec<u32> {
    let x: [Cq15; 8] = std::array::from_fn(|i| Cq15 {
        re: (i as i16 - 3) * 1000,
        im: [0, -500, 1000, -1500, 2000, -2500, 3000, -3500][i],
    });
    fft_q15(&x)
        .iter()
        .flat_map(|z| [z.re as u32, z.im as u32])
        .collect()
}

#[test]
fn real_kernels_match_oracles_and_conserve_every_crossing() {
    let report = compare_workloads(Conditions::default()).unwrap();
    let (a, b, c, d) = quarter_round(7, 5, 11, 3);
    let expected = [
        ("fft8_q15", fft_output(), vec![P; 3], vec![P; 3]),
        ("fir", vec![30, 1, 2, 3, 4], vec![P; 4], vec![P; 4]),
        (
            "arx_feistel",
            vec![0x45e6_be50, 0x6e56_5634],
            vec![E; 4],
            vec![E; 4],
        ),
        (
            "linear_arx",
            vec![a, c, b, d],
            vec![P, P, E, P],
            vec![P, P, E, E],
        ),
    ];
    assert_eq!(report.rows.len(), 12);
    for (rows, (name, output, photonic, hybrid)) in
        report.rows.as_chunks::<3>().0.iter().zip(expected)
    {
        let cases = [
            (Monolithic2Lal, vec![E; hybrid.len()]),
            (MonolithicPhotonic, photonic),
            (OptimalHybrid, hybrid),
        ];
        for (row, (architecture, domains)) in rows.iter().zip(cases) {
            assert_eq!(row.workload, name);
            assert_eq!(row.architecture, architecture);
            assert_eq!(row.output, output);
            assert_eq!(row.placement.assignment, domains);
            assert_eq!(row.words_per_crossing, output.len() as u64);
            let path: Vec<_> = [E].into_iter().chain(domains).chain([E]).collect();
            let cuts = path.windows(2).filter(|p| p[0] != p[1]).count();
            assert_eq!(row.placement.eoe_crossings, cuts);
            for (direction, run) in [(Dir::Forward, &row.forward), (Dir::Backward, &row.backward)] {
                assert_eq!(run.direction, direction);
                assert_eq!(run.islands.len(), path.len());
                for (i, &domain) in run.islands.iter().zip(&path) {
                    assert_eq!(i.spec.tech, IslandTech::from(domain));
                    assert!(i.ticks.active_ticks > 0);
                }
                assert_eq!(run.eoe_events(), (cuts * output.len()) as u128);
                assert_eq!(run.eo_events, run.oe_events);
                let mut counts = vec![0; path.len() - 1];
                for b in &run.bridges {
                    let (from, to) = (b.bridge.from.0, b.bridge.to.0);
                    counts[from.min(to)] += b.traffic.words;
                    let eo = path[from] == E && path[to] == P;
                    let oe = path[from] == P && path[to] == E;
                    assert_eq!(b.eo_events, u64::from(eo) * b.traffic.words);
                    assert_eq!(b.oe_events, u64::from(oe) * b.traffic.words);
                    assert_eq!(b.traffic.energy_pj, b.transport_pj + b.conversion_pj);
                }
                assert_eq!(counts, vec![row.words_per_crossing; path.len() - 1]);
                let compute: f64 = run.islands.iter().map(|i| i.compute_pj).sum();
                let communication: f64 = run.bridges.iter().map(|b| b.traffic.energy_pj).sum();
                assert_eq!(run.total_pj, compute + communication);
                let common = run.islands[0].compute_pj
                    + run.islands.last().unwrap().compute_pj
                    + run.bridges.iter().map(|b| b.transport_pj).sum::<f64>();
                assert!((row.placement.total_energy_j * 1e12 + common - run.total_pj).abs() < 1e-9);
            }
        }
        assert!(rows[2].forward.total_pj <= rows[1].forward.total_pj);
        assert!(rows[2].forward.total_pj <= rows[0].forward.total_pj);
    }
}

#[test]
fn converter_prices_change_the_exact_optimum() {
    for (price, want) in [(0.125, [P, P, E, P]), (0.5, [P, P, E, E]), (2.0, [E; 4])] {
        let mut conditions = Conditions::default();
        conditions.transceiver.eo.pj_per_word = price;
        conditions.transceiver.oe.pj_per_word = price;
        let report = compare_workloads(conditions).unwrap();
        let row = &report.rows[11];
        assert_eq!(row.placement.assignment, want);
        let mut best = f64::INFINITY;
        for bits in 0..8 {
            let mut total = 0.0;
            let mut last = E;
            for (i, mask) in [1, 2, 0, 4].into_iter().enumerate() {
                let domain = if bits & mask == 0 { E } else { P };
                let ops = row.forward.islands[i + 1].issued_ops;
                total += ops as f64 * if domain == E { 0.5 } else { 0.125 };
                if domain != last {
                    total += 4.0 * price;
                }
                last = domain;
            }
            if last == P {
                total += 4.0 * price;
            }
            best = best.min(total);
        }
        assert!((best - row.placement.total_energy_j * 1e12).abs() < 1e-10);
    }
}

#[test]
fn clocks_phases_and_fifo_depth_change_only_the_calendar() {
    let original = compare_workloads(Conditions::default()).unwrap();
    for (a, b) in [(1, 1), (3, 2), (2, 5), (7, 4), (1, 9)] {
        for depth in [1, 3] {
            let conditions = Conditions {
                electrical: IslandClock {
                    period_ps: 50 * a,
                    phase_ps: 7,
                },
                optical: IslandClock {
                    period_ps: 50 * b,
                    phase_ps: 13,
                },
                depth,
                wavelength_lanes: 1,
                ..Default::default()
            };
            let report = compare_workloads(conditions).unwrap();
            for (row, base) in report.rows.iter().zip(&original.rows) {
                assert_eq!(row.output, base.output);
                assert_eq!(row.placement.assignment, base.placement.assignment);
                assert_eq!(row.forward.total_pj, base.forward.total_pj);
                assert_eq!(row.backward.total_pj, base.backward.total_pj);
                assert_eq!(row.forward.eoe_events(), base.forward.eoe_events());
                assert_ne!(row.forward.elapsed_ps, base.forward.elapsed_ps);
            }
        }
    }
    let tiny = Conditions {
        max_ticks: 1,
        ..Default::default()
    };
    assert!(
        compare_workloads(tiny)
            .unwrap_err()
            .contains("StepLimitExceeded")
    );
}

#[test]
fn scoped_fft_records_include_both_saturation_limits() {
    let records = runs(include_str!(
        "../../../../spec/lang/examples/scoped/fft8_q15.rc"
    ))
    .unwrap();
    assert_eq!(records.len(), 3);
    for record in records {
        let input = std::array::from_fn(|i| Cq15 {
            re: record.start[2 * i] as i16,
            im: record.start[2 * i + 1] as i16,
        });
        let Outcome::Ok(end) = record.want else {
            panic!("FFT record failed")
        };
        let report = compare_fft8(input, Conditions::default()).unwrap();
        for row in report.rows {
            assert_eq!(row.output, end[48..64]);
        }
    }
}

#[test]
fn strict_json_and_safe_markdown_are_deterministic() {
    let mut report = compare_workloads(Conditions::default()).unwrap();
    let again = compare_workloads(Conditions::default()).unwrap();
    assert_eq!(report.to_json(), again.to_json());
    assert_eq!(report.to_markdown(), again.to_markdown());
    let label = format!(
        "Ω&<>|`\\\"{}\x7f\u{2028}\u{2029}",
        (0..32u8).map(char::from).collect::<String>()
    );
    report.rows[0].workload = label.clone();
    report.rows[0].forward.islands[0].spec.name = label;
    report.conditions.transceiver.eo.pj_per_word = f64::NAN;
    report.rows[0].forward.total_pj = f64::INFINITY;
    report.rows[0].backward.bridges[0].conversion_pj = f64::NEG_INFINITY;
    let md = report.to_markdown();
    assert!(md.contains("[I] UNCALIBRATED"));
    assert_eq!(md.matches("Ω&amp;&lt;&gt;&#124;&#96;&#92;").count(), 3);
    assert_eq!(md.lines().count(), again.to_markdown().lines().count());
    assert!(md.chars().all(|c| c == '\n' || !c.is_control()));
    assert!(!md.contains(['`', '<', '>', '\u{2028}', '\u{2029}']));
    let a = parse_strict(&again.to_json()).unwrap();
    let b = parse_strict(&report.to_json()).unwrap();
    let a_rows = a.get("rows").as_arr();
    assert_eq!(a_rows.len(), 12);
    assert!(a.get("provenance").as_str().contains("[I] UNCALIBRATED"));
    for row in a_rows {
        let dp_events =
            row.get("static_dp_eoe_crossings").as_u64() * row.get("words_per_crossing").as_u64();
        for direction in ["forward", "backward"] {
            let run = row.get(direction);
            let eoe = run.get("eoe_events").as_u64();
            assert_eq!(eoe, dp_events);
            let bridges = run.get("bridges").as_arr();
            let bridge_eoe: u64 = bridges
                .iter()
                .map(|x| x.get("eo_events").as_u64() + x.get("oe_events").as_u64())
                .sum();
            assert_eq!(eoe, bridge_eoe);
            let islands_pj: f64 = run
                .get("islands")
                .as_arr()
                .iter()
                .map(|i| i.get("compute_pj").as_f64())
                .sum();
            let bridges_pj: f64 = bridges.iter().map(|x| x.get("energy_pj").as_f64()).sum();
            assert_eq!(run.get("total_pj").as_f64(), islands_pj + bridges_pj);
        }
    }
    let r = &b.get("rows").as_arr()[0];
    let workload = r.get("workload").as_str();
    assert_eq!(
        workload,
        r.get("forward").get("islands").as_arr()[0]
            .get("name")
            .as_str()
    );
    let ctrl: String = (0..32u8)
        .map(char::from)
        .chain(std::iter::once('\x7f'))
        .collect();
    assert!(workload.contains(&ctrl));
    assert!(b.get("eo_pj_per_word").is_null());
    assert!(r.get("forward").get("total_pj").is_null());
    assert!(
        r.get("backward").get("bridges").as_arr()[0]
            .get("conversion_pj")
            .is_null()
    );
}
