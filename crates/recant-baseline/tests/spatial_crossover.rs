#![doc = "Edition 2028 multi-island energy, schedule and threshold checks."]

use recant_baseline::core::Core;
use recant_baseline::spatial_crossover::{
    Config, Energy, Fabric, Scorecard, Workload, evaluate, scorecard, solve, workloads,
};
use recant_workloads::spatial_pipelines::verify;

fn near(a: f64, b: f64) {
    assert!((a / b - 1.0).abs() < 1e-11, "{a} != {b}");
}

#[test]
fn forward_runs_match_the_checked_capacity_two_round_robin_cases() {
    let golden = verify().unwrap().render_json();
    let traces = workloads().unwrap();
    assert_eq!(traces.len(), 5);
    let expected = [
        ("fft8_q15", &[9, 17, 17, 9][..], 3, 768, 299, 155),
        ("fir_q15", &[96, 128, 48], 48, 7168, 602, 362),
        ("chacha20_arx", &[170, 330, 330, 170], 0, 15360, 1470, 1470),
        ("haar_lift", &[15, 25, 15], 0, 640, 30, 30),
        ("rev_transformer", &[75, 147, 147, 75], 0, 1728, 6921, 3033),
    ];
    for (w, (name, steps, commits, bits, cycles, slots)) in traces.iter().zip(expected) {
        assert_eq!(w.name, name);
        let actual: Vec<_> = w.islands.iter().map(|i| i.steps).collect();
        assert_eq!(actual, steps);
        assert_eq!(w.islands.iter().map(|i| i.commits).sum::<usize>(), commits);
        assert_eq!(w.payload_bits(), bits as f64);
        assert_eq!((w.makespan_cycles, w.issue_slots), (cycles, slots));
        let case = golden
            .split_once(&format!("\"name\":\"{name}\""))
            .unwrap()
            .1;
        let (topology, runs) = case.split_once("\"runs\":").unwrap();
        for i in &w.islands {
            assert!(topology.contains(&format!("\"{}\"", i.name)));
        }
        let forward = runs
            .split_once("\"capacity\":2,\"policy\":\"RoundRobin\",\"forward\":")
            .unwrap()
            .1
            .split_once(",\"backward\"")
            .unwrap()
            .0;
        assert!(forward.contains(&format!(
            "\"island_steps\":{},\"zero_residual\":true",
            steps.iter().sum::<usize>()
        )));
        let links: Vec<_> = forward.split("\"transfers\":").skip(1).collect();
        assert_eq!(w.channels.len(), links.len());
        for (link, raw) in w.channels.iter().zip(links) {
            assert_eq!(link.capacity, 2);
            assert!(raw.starts_with(&format!("{},\"peak_occupancy\":{},", link.words, link.peak)));
        }
    }
}

#[test]
fn calibrated_prices_and_issued_work_come_from_the_right_core_and_image() {
    let sources = [
        (Core::Cv32e40p, 102.905, 13064., 14978., 176),
        (Core::Cv32e40p, 60.346, 6954., 9014., 672),
        (Core::PicoRV32, 105.185, 6688., 37297., 1920),
        (Core::PicoRV32, 56.356, 3614., 21236., 60),
        (Core::Cv32e40p, 38.073, 4603., 5664., 3240),
    ];
    for (w, (core, nj, retired, cycles, instructions)) in workloads().unwrap().iter().zip(sources) {
        assert_eq!(w.anchor.core, core);
        assert_eq!(w.anchor.clock_mhz, 500.);
        assert_eq!(w.anchor.keys.is_some(), core == Core::Cv32e40p);
        near(w.anchor.pj_per_instruction, nj * 1e3 / retired);
        near(w.anchor.cpi, cycles / retired);
        assert_eq!(
            w.islands.iter().map(|i| i.instructions).sum::<usize>(),
            instructions
        );
        let p = evaluate(w, Fabric::Wire, Config::default()).unwrap();
        near(p.cmos.compute_pj, instructions as f64 * nj * 1e3 / retired);
        near(
            p.cmos.latency_ns,
            2.0 * w.issue_slots as f64 * cycles / retired,
        );
    }
}

fn balance(e: Energy) {
    for n in [
        e.compute_pj,
        e.clock_pj,
        e.leakage_pj,
        e.link_pj,
        e.total_pj,
        e.latency_ns,
    ] {
        assert!(n.is_finite() && n > 0.0);
    }
    assert_eq!(
        e.total_pj,
        e.compute_pj + e.link_pj + e.clock_pj + e.leakage_pj
    );
}

#[test]
fn all_twenty_ledgers_conserve_energy_and_price_each_medium_once() {
    let cfg = Config::default();
    for w in workloads().unwrap() {
        let mut last_cost = 0.0;
        let mut last_ratio = f64::INFINITY;
        for (fabric, bit_cost) in [
            (Fabric::HybridBond, 0.005 + 0.006 * 2.0),
            (Fabric::Wire, 0.010 * 2.0),
            (Fabric::Interposer, 0.010 + 0.020 * 2.0),
            (Fabric::Wdm, 0.08 + 0.04 * 10_f64.powf(0.04)),
        ] {
            let p = evaluate(&w, fabric, cfg).unwrap();
            balance(p.cmos);
            balance(p.adiabatic);
            near(p.cmos.link_pj, w.payload_bits() * bit_cost);
            near(p.adiabatic.link_pj, w.payload_bits() * 2.0 * bit_cost);
            near(p.adiabatic.latency_ns, 100.0 * w.makespan_cycles as f64);
            near(p.energy_ratio, p.cmos.total_pj / p.adiabatic.total_pj);
            near(
                p.edp_ratio,
                p.cmos.total_pj * p.cmos.latency_ns
                    / (p.adiabatic.total_pj * p.adiabatic.latency_ns),
            );
            assert!(p.cmos.link_pj > last_cost && p.energy_ratio < last_ratio);
            last_cost = p.cmos.link_pj;
            last_ratio = p.energy_ratio;
        }
    }
}

#[test]
fn ramp_commit_sustainer_and_leakage_have_separate_costs() {
    let cfg = Config::default();
    for w in workloads().unwrap() {
        let p = evaluate(&w, Fabric::Wire, cfg).unwrap().adiabatic;
        let fast = evaluate(
            &w,
            Fabric::Wire,
            Config {
                frequency_mhz: 20.,
                ..cfg
            },
        )
        .unwrap()
        .adiabatic;
        let commits =
            w.islands.iter().map(|i| i.commits).sum::<usize>() as f64 * w.anchor.pj_per_instruction;
        near(fast.compute_pj - commits, 2.0 * (p.compute_pj - commits));
        near(fast.leakage_pj * 2.0, p.leakage_pj);
        let low_q = evaluate(&w, Fabric::Wire, Config { tank_q: 60., ..cfg })
            .unwrap()
            .adiabatic;
        assert!(low_q.clock_pj > p.clock_pj);
        assert_eq!(p.compute_pj, low_q.compute_pj);
        assert_eq!(p.link_pj, low_q.link_pj);
    }
    let p = evaluate(&workloads().unwrap()[0], Fabric::Wire, cfg)
        .unwrap()
        .adiabatic;
    near(p.compute_pj, 131.03022294678027);
    near(p.clock_pj, 571.7097639636274);
    near(p.leakage_pj, 15.885095457345534);
}

#[test]
fn both_frequency_roots_and_the_distance_root_replay_at_unity() {
    let cfg = Config::default();
    let mut count = 0;
    for w in workloads().unwrap() {
        for fabric in Fabric::ALL {
            let b = solve(&w, fabric, cfg).unwrap();
            let at_f = |frequency_mhz| {
                evaluate(
                    &w,
                    fabric,
                    Config {
                        frequency_mhz,
                        ..cfg
                    },
                )
                .unwrap()
                .energy_ratio
            };
            let at_d = |distance_mm| {
                evaluate(&w, fabric, Config { distance_mm, ..cfg })
                    .unwrap()
                    .energy_ratio
            };
            let lo = b.leakage_edge_mhz.unwrap();
            let hi = b.f_breakeven_mhz.unwrap();
            let d = b.d_breakeven_mm.unwrap();
            assert!(lo < b.minimum_mhz && b.minimum_mhz < hi);
            for ratio in [at_f(lo), at_f(hi), at_d(d)] {
                assert!((ratio - 1.0).abs() < 1e-6);
            }
            assert!(at_f(lo * 0.999) < 1.0 && at_f(lo * 1.001) > 1.0);
            assert!(at_f(hi * 0.999) > 1.0 && at_f(hi * 1.001) < 1.0);
            assert!(at_d(d * 0.999) > 1.0 && at_d(d * 1.001) < 1.0);
            let mut ratio = at_f(hi);
            for k in (0..24).rev() {
                let f = b.minimum_mhz + (hi - b.minimum_mhz) * k as f64 / 24.;
                assert!(at_f(f) > ratio);
                ratio = at_f(f);
            }
            assert!(at_f(b.minimum_mhz / 2.) < ratio);
            count += 1;
        }
    }
    assert_eq!(count, 20);
}

#[test]
fn no_crossing_is_distinct_from_an_invalid_point() {
    let w = workloads().unwrap().remove(0);
    let cfg = Config {
        distance_mm: 1_000.,
        frequency_mhz: 1_000.,
        ..Config::default()
    };
    for fabric in Fabric::ALL {
        let roots = solve(&w, fabric, cfg).unwrap();
        assert!(roots.f_breakeven_mhz.is_none());
        assert!(roots.leakage_edge_mhz.is_none());
        assert!(roots.d_breakeven_mm.is_none());
        assert!(roots.point.energy_ratio < 1.);
    }
    let card = Scorecard::new(vec![w], cfg).unwrap();
    assert_eq!(
        card.to_json().matches("\"f_breakeven_mhz\":null").count(),
        4
    );
    assert_eq!(card.to_markdown().matches("| — | — |").count(), 4);
}

const BAD: [f64; 6] = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0, 0.0, -0.0];

#[test]
fn rejects_invalid_electrical_inputs_and_arithmetic_overflow() {
    let w = &workloads().unwrap()[0];
    let fields: [fn(&mut Config, f64); 8] = [
        |c, x| c.frequency_mhz = x,
        |c, x| c.distance_mm = x,
        |c, x| c.tank_q = x,
        |c, x| c.wire_pj_per_bit_mm = x,
        |c, x| c.bump_pj_per_bit = x,
        |c, x| c.eoe_pj_per_bit = x,
        |c, x| c.launch_pj_per_bit = x,
        |c, x| c.wall_plug = x,
    ];
    for value in BAD {
        for change in fields {
            let mut c = Config::default();
            change(&mut c, value);
            assert!(c.validate().is_err());
            assert!(evaluate(w, Fabric::Wire, c).is_err());
            assert!(solve(w, Fabric::Wdm, c).is_err());
        }
        let inputs: [fn(&mut Workload, f64); 3] = [
            |w, x| w.anchor.pj_per_instruction = x,
            |w, x| w.anchor.clock_mhz = x,
            |w, x| w.anchor.cpi = x,
        ];
        for set in inputs {
            let mut trace = w.clone();
            set(&mut trace, value);
            assert!(evaluate(&trace, Fabric::Wire, Config::default()).is_err());
        }
    }
    let cfg = Config::default();
    for c in [
        Config {
            wall_plug: 1.1,
            ..cfg
        },
        Config {
            distance_mm: f64::MAX,
            ..cfg
        },
        Config {
            frequency_mhz: f64::MAX,
            ..cfg
        },
        Config {
            frequency_mhz: f64::from_bits(1),
            ..cfg
        },
        Config {
            eoe_pj_per_bit: f64::MAX,
            ..cfg
        },
    ] {
        assert!(solve(w, Fabric::Wdm, c).is_err());
        assert!(evaluate(w, Fabric::Wdm, c).is_err());
    }
    for f in Fabric::ALL {
        assert_eq!(f.key().parse::<Fabric>().unwrap(), f);
    }
    for key in ["", "WDM", "wire ", "bogus", "serdes"] {
        assert!(key.parse::<Fabric>().is_err());
    }
}

#[test]
fn rejects_empty_work_inconsistent_topology_and_changed_provenance() {
    let cfg = Config::default();
    assert!(Scorecard::new(vec![], cfg).is_err());
    let trace = &workloads().unwrap()[0];
    let corrupt: &[fn(&mut Workload)] = &[
        |w| w.name.clear(),
        |w| w.islands.clear(),
        |w| w.islands.truncate(1),
        |w| w.channels.clear(),
        |w| w.issue_slots = 0,
        |w| w.makespan_cycles = 0,
        |w| w.makespan_cycles = 1,
        |w| w.issue_slots = 1,
        |w| w.islands[0].steps = 0,
        |w| w.islands[0].steps = w.channels[0].words,
        |w| w.islands[0].instructions = 0,
        |w| w.islands[0].stages = 0,
        |w| w.islands[0].commits = 2,
        |w| w.channels[0].words = 0,
        |w| w.channels[0].word_bits = 0,
        |w| w.channels[0].word_bits = 65,
        |w| w.channels[0].capacity = 0,
        |w| w.channels[0].peak = 0,
        |w| w.channels[0].peak = 3,
        |w| w.channels[0].words = usize::MAX,
        |w| {
            w.islands[0].steps = usize::MAX;
            w.islands[0].instructions = usize::MAX;
            w.makespan_cycles = usize::MAX;
            w.issue_slots = usize::MAX;
        },
    ];
    for change in corrupt {
        let mut w = trace.clone();
        change(&mut w);
        assert!(w.validate().is_err(), "{w:?}");
        assert!(solve(&w, Fabric::Wire, cfg).is_err());
        assert!(Scorecard::new(vec![w], cfg).is_err());
    }
    let mut w = trace.clone();
    w.anchor.keys = None;
    assert!(Scorecard::new(vec![w], cfg).is_err());
}

#[test]
fn report_is_stable_complete_and_distinguishes_sources_from_projections() {
    let first = scorecard().unwrap();
    let second = scorecard().unwrap();
    let json = first.to_json();
    let md = first.to_markdown();
    assert_eq!(json, second.to_json());
    assert_eq!(md, second.to_markdown());
    assert_eq!(
        json.matches("\"calibrated\":true,\"provenance_tag\":\"[S]\"")
            .count(),
        5
    );
    assert_eq!(
        json.matches("\"calibrated\":false,\"provenance_tag\":\"[I]\"")
            .count(),
        20
    );
    assert_eq!(json.matches("\"d_breakeven_mm\":").count(), 20);
    assert_eq!(json.matches("\"f_breakeven_mhz\":").count(), 20);
    assert!(json.contains("\"netlist\":\"3ebef36e4f4dd913\",\"power\":\"a61012c2a9c83e38\""));
    for tag in ["[M]", "[S]", "[I] UNCALIBRATED"] {
        assert!(json.contains(tag) && md.contains(tag));
    }
    for w in workloads().unwrap() {
        for fabric in Fabric::ALL {
            assert_eq!(
                md.matches(&format!("| {} | {} |", w.name, fabric.key()))
                    .count(),
                1
            );
            assert_eq!(
                json.matches(&format!("\"fabric\":\"{}\"", fabric.key()))
                    .count(),
                5
            );
        }
    }
}

#[test]
fn labels_cannot_break_json_strings_or_gfm_table_cells() {
    let mut traces = workloads().unwrap();
    let cfg = Config::default();
    let plain = Scorecard::new(traces.clone(), cfg).unwrap().to_markdown();
    traces[0].name = "π|\u{60}\\\"\r\n\t\0\u{1f}\u{85}\u{2028}\u{2029}<b>&[x](y)*~".into();
    let card = Scorecard::new(traces, cfg).unwrap();
    let json = card.to_json();
    assert!(json.contains(r#"π|`\\\"\u000d\u000a\u0009\u0000\u001f\u0085\u2028\u2029<b>"#));
    assert!(!json.trim_end().chars().any(char::is_control));
    let md = card.to_markdown();
    assert_eq!(md.lines().count(), plain.lines().count());
    assert_eq!(md.matches('|').count(), plain.matches('|').count());
    assert!(md.contains("π&#124;&#96;&#92;"));
    assert!(md.contains("&#60;b&#62;&#38;"));
    assert!(md.contains("&#91;x&#93;(y)&#42;&#126;"));
    assert!(!md.contains(['`', '\r', '\u{2028}', '\u{2029}']));
}

#[test]
fn distance_at_the_energy_minimum_gives_a_tangent_frequency() {
    for w in workloads().unwrap() {
        for fabric in Fabric::ALL {
            let mut c = Config::default();
            c.frequency_mhz = solve(&w, fabric, c).unwrap().minimum_mhz;
            c.distance_mm = solve(&w, fabric, c).unwrap().d_breakeven_mm.unwrap();
            let roots = solve(&w, fabric, c).unwrap();
            near(roots.point.energy_ratio, 1.0);
            for f in [roots.leakage_edge_mhz, roots.f_breakeven_mhz] {
                assert!((f.unwrap() / c.frequency_mhz - 1.0).abs() < 1e-5);
            }
            c.distance_mm *= 1.00001;
            assert!(solve(&w, fabric, c).unwrap().f_breakeven_mhz.is_none());
        }
    }
}
