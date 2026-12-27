//! Independent enumeration of every placement and pricing cross-checks.

use crate::spatial_fabric_report::strict_json::{Json, parse_strict};
use recant_engine::hybrid_partition::Domain::*;
use recant_engine::hybrid_partition::PartitionObjective::*;
use recant_engine::hybrid_partition::StageKind::*;
use recant_engine::hybrid_partition::*;
use recant_engine::photonic_bench::{BenchConfig, Kernel, run_benchmarks};
use recant_sim::optical_budget::{ModulatorTech, OpticalBudgetConfig, evaluate_optical_budget};

fn spec(kinds: &[StageKind]) -> PipelineSpec {
    PipelineSpec {
        stages: kinds
            .iter()
            .enumerate()
            .map(|(i, &kind)| StageSpec {
                kind,
                name: format!("step {i}"),
            })
            .collect(),
        f_sym_hz: 25e9,
        overhead: EoeOverhead {
            e_to_o_energy_j: 2.0e-13,
            e_to_o_latency_s: 1.0e-10,
            o_to_e_energy_j: 4.0e-13,
            o_to_e_latency_s: 3.0e-10,
            chip_crossing_energy_j: 1.0e-14,
            chip_crossing_latency_s: 1.0e-12,
        },
        host_entry: true,
        host_exit: true,
        objective: MinEnergy,
        max_latency_s: None,
        min_cumulative_fidelity: None,
    }
}

#[derive(Debug, Default)]
struct Totals {
    energy: f64,
    latency: f64,
    fidelity: f64,
    eoe: usize,
    chips: usize,
}

impl Totals {
    fn score(&self, objective: PartitionObjective) -> f64 {
        match objective {
            MinEnergy => self.energy,
            MinLatency => self.latency,
            MinEdp => self.energy * self.latency,
        }
    }
}

fn enumerate_cost(s: &PipelineSpec, prices: &[StagePrices], path: &[Domain]) -> Option<Totals> {
    let mut t = Totals {
        fidelity: 1.0,
        ..Totals::default()
    };
    let b = s.overhead;
    let mut last = if s.host_entry { Adiabatic2Lal } else { path[0] };
    for (i, &d) in path.iter().enumerate() {
        if d != last {
            if last == Adiabatic2Lal {
                t.energy += b.e_to_o_energy_j;
                t.latency += b.e_to_o_latency_s;
                t.eoe += 1;
            } else if d == Adiabatic2Lal {
                t.energy += b.o_to_e_energy_j;
                t.latency += b.o_to_e_latency_s;
                t.eoe += 1;
            } else {
                t.energy += b.chip_crossing_energy_j;
                t.latency += b.chip_crossing_latency_s;
                t.chips += 1;
            }
        }
        last = d;
        let c = match d {
            Adiabatic2Lal => prices[i].digital,
            PhotonicSi => prices[i].si?,
            PhotonicLn => prices[i].ln?,
        };
        t.energy += c.energy_j;
        t.latency += c.latency_s;
        t.fidelity *= c.fidelity;
    }
    if s.host_exit && last != Adiabatic2Lal {
        t.energy += b.o_to_e_energy_j;
        t.latency += b.o_to_e_latency_s;
        t.eoe += 1;
    }
    if t.latency > s.max_latency_s.unwrap_or(f64::INFINITY)
        || t.fidelity < s.min_cumulative_fidelity.unwrap_or(0.0)
    {
        return None;
    }
    Some(t)
}

fn check_all(s: &PipelineSpec, prices: &[StagePrices]) {
    let k = s.stages.len();
    let mut best = f64::INFINITY;
    for mut code in 0..3_usize.pow(k as u32) {
        let path: Vec<_> = (0..k)
            .map(|_| {
                let d = [Adiabatic2Lal, PhotonicSi, PhotonicLn][code % 3];
                code /= 3;
                d
            })
            .collect();
        if let Some(t) = enumerate_cost(s, prices, &path) {
            best = best.min(t.score(s.objective));
        }
    }
    let result = solve_optimal_partition(s);
    if !best.is_finite() {
        assert_eq!(result, Err(PartitionError::Infeasible));
        return;
    }
    let r = result.unwrap();
    let p = r.optimal_hybrid;
    assert_eq!(p.assignment.len(), k);
    let t = enumerate_cost(s, prices, &p.assignment).unwrap();
    assert_eq!(t.score(s.objective), best, "{s:?}");
    assert_eq!(p.total_energy_j, t.energy);
    assert_eq!(p.total_latency_s, t.latency);
    assert_eq!(p.cumulative_fidelity, t.fidelity);
    assert_eq!(p.edp_js, t.energy * t.latency);
    assert_eq!((p.eoe_crossings, p.chip_crossings), (t.eoe, t.chips));
    assert_eq!(
        p.energy_savings_vs_2lal,
        1.0 - t.energy / r.all_2lal.total_energy_j
    );
    assert!(p.meets_constraints);
}

#[test]
fn every_assignment_through_six_stages_for_all_objectives() {
    for kinds in [
        [
            ButterflyFft,
            WalshHadamard,
            BitPermutation,
            LinearSbox,
            ButterflyFft,
            LinearSbox,
        ],
        [
            ArxMix,
            LinearSbox,
            ButterflyFft,
            ControlBranch,
            WalshHadamard,
            QuantizedRelu,
        ],
    ] {
        for k in 1..=6 {
            let mut s = spec(&kinds[..k]);
            s.host_entry = k % 2 == 0;
            s.host_exit = k % 3 != 0;
            let reference = solve_optimal_partition(&s).unwrap();
            let cap = reference.all_2lal.total_latency_s * 0.8;
            for objective in [MinEnergy, MinLatency, MinEdp] {
                s.objective = objective;
                for (time, fidelity) in [
                    (None, None),
                    (Some(cap), None),
                    (None, Some(0.9995)),
                    (Some(cap), Some(0.9992)),
                ] {
                    s.max_latency_s = time;
                    s.min_cumulative_fidelity = fidelity;
                    check_all(&s, &reference.prices);
                }
            }
        }
    }
}

#[test]
fn digital_ledger_and_optical_mesh_prices_match_the_benchmarks() {
    let s = spec(&[ButterflyFft, WalshHadamard, BitPermutation, LinearSbox]);
    let report = solve_optimal_partition(&s).unwrap();
    assert_eq!(report.stage2_label, crate::want_label("stage2-10MHz"));
    let bench = run_benchmarks(BenchConfig {
        samples: 1,
        ..Default::default()
    })
    .unwrap();
    let kernels = [
        Kernel::Haar,
        Kernel::Walsh,
        Kernel::BitPermutation,
        Kernel::SboxLinear,
    ];
    for (row, kernel) in report.prices.iter().zip(kernels) {
        let anchor = bench.kernels.iter().find(|k| k.kernel == kernel).unwrap();
        assert_eq!(row.digital.energy_j, anchor.digital_energy_j());
        assert_eq!(row.digital.latency_s, anchor.adiabatic.cycle_latency_s);
        for (tech, price) in [
            (ModulatorTech::ThermoOpticSi, row.si.unwrap()),
            (ModulatorTech::ElectroOpticLiNbO3, row.ln.unwrap()),
        ] {
            let link = OpticalBudgetConfig::preset(tech, 4, anchor.depth, s.f_sym_hz);
            let full = evaluate_optical_budget(&link).unwrap();
            let core = (full.p_laser_wallplug_w + full.p_tuning_w) / s.f_sym_hz;
            assert_eq!(price.energy_j, core);
            assert_eq!(price.latency_s, full.tof_latency_s + 1.0 / s.f_sym_hz);
            assert_eq!(price.fidelity, full.unitary_fidelity);
        }
    }
}

#[test]
fn nonlinear_stages_are_digital_only() {
    let r = solve_optimal_partition(&spec(&[ArxMix, QuantizedRelu, ControlBranch])).unwrap();
    assert_eq!(r.optimal_hybrid, r.all_2lal);
    assert_eq!(r.optimal_hybrid.assignment, [Adiabatic2Lal; 3]);
    assert_eq!(r.optimal_hybrid.cumulative_fidelity, 1.0);
    assert!(r.all_photonic_si.is_none() && r.all_photonic_ln.is_none());
    for row in r.prices {
        assert!(row.si.is_none() && row.ln.is_none());
        assert!(row.digital.energy_j > 0.0 && row.digital.latency_s > 0.0);
    }
}

#[test]
fn eoe_costs_can_eliminate_an_optical_island() {
    let mut s = spec(&[ArxMix, ButterflyFft, BitPermutation, ControlBranch]);
    let low = solve_optimal_partition(&s).unwrap();
    assert_eq!(
        low.optimal_hybrid.assignment,
        [Adiabatic2Lal, PhotonicLn, PhotonicLn, Adiabatic2Lal]
    );
    assert_eq!(low.optimal_hybrid.eoe_crossings, 2);
    assert!(low.optimal_hybrid.energy_savings_vs_2lal > 0.0);
    s.overhead.o_to_e_energy_j = low.all_2lal.total_energy_j;
    let high = solve_optimal_partition(&s).unwrap();
    assert_eq!(high.optimal_hybrid, high.all_2lal);
    s.objective = MinLatency;
    s.overhead.e_to_o_latency_s = low.all_2lal.total_latency_s;
    let slow = solve_optimal_partition(&s).unwrap();
    assert_eq!(slow.optimal_hybrid, slow.all_2lal);
}

#[test]
fn host_options_and_inclusive_constraints_apply_to_complete_paths() {
    let mut s = spec(&[BitPermutation, WalshHadamard]);
    for (entry, exit) in [(false, false), (false, true), (true, false), (true, true)] {
        s.host_entry = entry;
        s.host_exit = exit;
        let r = solve_optimal_partition(&s).unwrap();
        for path in [r.all_photonic_si.unwrap(), r.all_photonic_ln.unwrap()] {
            let t = enumerate_cost(&s, &r.prices, &path.assignment).unwrap();
            assert_eq!(path.eoe_crossings, usize::from(entry) + usize::from(exit));
            assert_eq!(path.total_energy_j, t.energy);
            assert_eq!(path.total_latency_s, t.latency);
            assert_eq!(path.cumulative_fidelity, t.fidelity);
        }
    }
    s.objective = MinLatency;
    let fast = solve_optimal_partition(&s).unwrap().optimal_hybrid;
    s.max_latency_s = Some(fast.total_latency_s);
    s.min_cumulative_fidelity = Some(fast.cumulative_fidelity);
    let at_bound = solve_optimal_partition(&s).unwrap();
    assert_eq!(at_bound.optimal_hybrid, fast);
    assert!(!at_bound.all_2lal.meets_constraints);
    s.max_latency_s = Some(fast.total_latency_s.next_down());
    assert_eq!(solve_optimal_partition(&s), Err(PartitionError::Infeasible));
    s.max_latency_s = None;
    s.min_cumulative_fidelity = Some(1.0);
    let perfect = solve_optimal_partition(&s).unwrap();
    assert_eq!(perfect.optimal_hybrid, perfect.all_2lal);
    assert!(!perfect.all_photonic_ln.unwrap().meets_constraints);
}

#[test]
fn invalid_geometry_charges_constraints_and_overflow_fail_closed() {
    for n in [0, MAX_STAGES + 1] {
        assert_eq!(
            solve_optimal_partition(&spec(&vec![LinearSbox; n])),
            Err(PartitionError::InvalidInput)
        );
    }
    for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0] {
        for index in 0..9 {
            let mut s = spec(&[LinearSbox]);
            let b = &mut s.overhead;
            match index {
                0 => b.e_to_o_energy_j = x,
                1 => b.e_to_o_latency_s = x,
                2 => b.o_to_e_energy_j = x,
                3 => b.o_to_e_latency_s = x,
                4 => b.chip_crossing_energy_j = x,
                5 => b.chip_crossing_latency_s = x,
                6 => s.max_latency_s = Some(x),
                7 => s.min_cumulative_fidelity = Some(x),
                _ => s.f_sym_hz = x,
            }
            assert_eq!(
                solve_optimal_partition(&s),
                Err(PartitionError::InvalidInput)
            );
        }
    }
    let mut s = spec(&[LinearSbox]);
    s.min_cumulative_fidelity = Some(1.01);
    assert_eq!(
        solve_optimal_partition(&s),
        Err(PartitionError::InvalidInput)
    );
    s.min_cumulative_fidelity = None;
    s.overhead.e_to_o_energy_j = f64::MAX;
    s.overhead.o_to_e_energy_j = f64::MAX;
    assert_eq!(
        solve_optimal_partition(&s),
        Err(PartitionError::NumericOverflow)
    );
}

#[test]
fn strict_json_and_markdown_preserve_boundaries_and_escape_labels() {
    let mut s = spec(&[ButterflyFft, ControlBranch]);
    s.stages[0].name = "Ω|<>`code`\u{2028}\u{2029}\n\"\\\t\r\0\x1f".into();
    let mut r = solve_optimal_partition(&s).unwrap();
    let again = solve_optimal_partition(&s).unwrap();
    let md = r.to_markdown();
    assert_eq!(md, again.to_markdown());
    assert!(md.contains("Ω&#124;&lt;&gt;&#96;code&#96;  ") && md.contains("unsupported"));
    assert!(!md.contains('`') && !md.contains('\u{2028}') && !md.contains('\u{2029}'));
    assert!(md.contains("[S]") && md.contains("[I] UNCALIBRATED"));
    let original = r.to_json();
    assert_eq!(original, again.to_json());
    r.spec.overhead.e_to_o_energy_j = f64::NAN;
    r.prices[0].si.as_mut().unwrap().fidelity = f64::INFINITY;
    r.optimal_hybrid.total_latency_s = f64::NEG_INFINITY;
    let edited = r.to_json();
    let a = parse_strict(&original).unwrap();
    let b = parse_strict(&edited).unwrap();
    assert_eq!(a.get("schema_version").as_str(), "1.0.0");
    let prov = a.get("provenance").as_str();
    assert!(prov.contains("[S]") && prov.contains("[I] UNCALIBRATED"));
    let stages = a.get("stages").as_arr();
    assert_eq!(
        stages[0].get("name").as_str(),
        "Ω|<>`code`\u{2028}\u{2029}\n\"\\\t\r\0\x1f"
    );
    assert!(stages[1].get("photonic_ln").is_null() && a.get("all_photonic_si").is_null());
    let p = a.get("optimal_hybrid");
    let assign: Vec<&str> = p
        .get("assignment")
        .as_arr()
        .iter()
        .map(Json::as_str)
        .collect();
    assert_eq!(assign, ["PhotonicLn", "Adiabatic2Lal"]);
    assert_eq!(p.get("eoe_crossings").as_u64(), 2);
    assert_eq!(
        p.get("edp_js").as_f64(),
        p.get("total_energy_j").as_f64() * p.get("total_latency_s").as_f64()
    );
    assert!(b.get("overhead").get("e_to_o_energy_j").is_null());
    assert!(
        b.get("stages").as_arr()[0]
            .get("photonic_si")
            .get("fidelity")
            .is_null()
    );
    assert!(b.get("optimal_hybrid").get("total_latency_s").is_null());
}
