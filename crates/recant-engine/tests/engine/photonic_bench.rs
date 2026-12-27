//! Cross-check physical mappings, execution costs, selection and serialization.

use crate::spatial_fabric_report::strict_json::parse_strict;

use recant_engine::optical_map::HybridTarget;
use recant_engine::photonic_bench::{BenchConfig, Kernel, run_benchmarks};
use recant_sim::optical_budget::{ModulatorTech, clements_mzi_count};
use recant_sim::optical_yield::sweep_optical_yield;
use recant_sim::photonic::{Complex, MziNoiseModel};

fn config() -> BenchConfig {
    BenchConfig {
        seed: u64::MAX,
        samples: 64,
        ..BenchConfig::default()
    }
}

#[test]
fn optical_transforms_match_known_vectors_and_reverse() {
    let input = [1.0, 2.0, 3.0, 4.0].map(|x| Complex::new(x, 0.0));
    for (kernel, expected) in [
        (Kernel::BitPermutation, [1., 3., 2., 4.]),
        (Kernel::Haar, [3., -1., 7., -1.]),
        (Kernel::Walsh, [10., -2., -4., 0.]),
        (Kernel::SboxLinear, [1., 2., 4., 3.]),
        (Kernel::RationalButterfly, [11., -2., 25., 0.]),
    ] {
        let mesh = kernel.mesh().unwrap();
        let noise = MziNoiseModel::ideal();
        let out = mesh
            .propagate_forward(&input, &noise)
            .unwrap()
            .output_amplitudes;
        let phase = out[0].scale(kernel.denominator() / expected[0]);
        assert!((phase.norm() - 1.0).abs() < 1e-12);
        for (z, v) in out.into_iter().zip(expected) {
            assert!((z.scale(kernel.denominator()) - phase.scale(v)).norm() < 1e-12);
        }
        assert!(mesh.round_trip_identity_error(&input, &noise).unwrap() < 1e-12);
    }
}

#[test]
fn every_run_prices_the_programmed_geometry_and_replays() {
    let report = run_benchmarks(config()).unwrap();
    let replay = run_benchmarks(config()).unwrap();
    assert_eq!(report, replay);
    assert_eq!(report.to_json().as_bytes(), replay.to_json().as_bytes());
    let md = report.to_markdown();
    assert_eq!(md.as_bytes(), replay.to_markdown().as_bytes());
    assert!(md.contains("[I] UNCALIBRATED") && md.contains("2LAL/S2LAL"));
    assert!(md.contains("Thermo-Optic Si") && md.contains("Electro-Optic LiNbO3"));
    assert_eq!(report.kernels.len(), 5);
    for (k, kernel) in report.kernels.iter().zip(Kernel::ALL) {
        assert_eq!(k.kernel, kernel);
        assert!(md.contains(kernel.key()));
        let ad = &k.adiabatic;
        assert!(ad.issued_ops > 0 && ad.cycles > 0 && ad.issued_stage_equivalents > 0);
        assert_eq!(ad.clock_hz, 10.0e6);
        assert_eq!(ad.cycle_latency_s, ad.cycles as f64 / ad.clock_hz);
        assert_eq!(
            ad.energy_per_op_j,
            k.digital_energy_j() / ad.issued_ops as f64
        );
        let mesh = kernel.mesh().unwrap();
        assert_eq!(k.depth, mesh.stages().len());
        assert_eq!(k.points.len(), 6);
        for (i, p) in k.points.iter().enumerate() {
            assert_eq!(p.si.config.phase_dac_bits, [6, 9, 12][i / 2]);
            assert_eq!(p.si.config.delta_temp_k, [0.0, 3.0][i % 2]);
            assert_eq!(p.si.config.tech, ModulatorTech::ThermoOpticSi);
            assert_eq!(p.ln.config.tech, ModulatorTech::ElectroOpticLiNbO3);
            assert_eq!(p.si.mzi_count, clements_mzi_count(4, k.depth).unwrap());
            assert!(p.si.trimmed.total_power_w > p.ln.trimmed.total_power_w);
            assert!(p.si.trimmed.trim_power_w > 0.0);
            let replay = sweep_optical_yield(&mesh, &[p.si.config, p.ln.config]).unwrap();
            assert_eq!(replay, [p.si, p.ln]);
        }
    }
    let walsh = &report.kernels[2];
    assert!(walsh.adiabatic.issued_ops > report.kernels[0].adiabatic.issued_ops);
    assert!(walsh.points[4].si.trimmed.fidelity.p50 > walsh.points[0].si.trimmed.fidelity.p50);
    assert!(walsh.points[5].ln.trimmed.fidelity.p50 > walsh.points[5].si.trimmed.fidelity.p50);
}

#[test]
fn ranks_by_vector_energy_with_inclusive_yield_floor() {
    let report = run_benchmarks(config()).unwrap();
    let mut p = report.kernels[0].points[0];
    p.si.trimmed.fidelity.yield_99 = 0.90;
    p.ln.trimmed.fidelity.yield_99 = 0.89;
    p.si.trimmed.energy_per_vector_j = 2.0;
    p.ln.trimmed.energy_per_vector_j = 1.0;
    assert_eq!(p.best_target(3.0, true), HybridTarget::PhotonicThermoOptic);
    assert_eq!(p.best_target(2.0, true), HybridTarget::Adiabatic2Lal);
    p.ln.trimmed.fidelity.yield_99 = 0.91;
    assert_eq!(p.best_target(2.0, true), HybridTarget::PhotonicElectroOptic);
    p.ln.trimmed.energy_per_vector_j = 2.0;
    assert_eq!(p.best_target(3.0, true), HybridTarget::PhotonicThermoOptic);
    p.ln.untrimmed.fidelity.yield_99 = 0.0;
    p.si.untrimmed.fidelity.yield_99 = 0.0;
    assert_eq!(p.best_target(3.0, false), HybridTarget::Adiabatic2Lal);
}

#[test]
fn rejects_invalid_process_inputs_before_execution() {
    let cfg = config();
    for samples in [0, 4097, usize::MAX] {
        assert!(run_benchmarks(BenchConfig { samples, ..cfg }).is_err());
    }
    for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, f64::MAX, -1.0] {
        for bad in [
            BenchConfig {
                sigma_phase_rad: x,
                ..cfg
            },
            BenchConfig {
                sigma_kappa: x,
                ..cfg
            },
            BenchConfig {
                trim_w_per_pi: x,
                ..cfg
            },
            BenchConfig { f_sym_hz: x, ..cfg },
        ] {
            assert!(run_benchmarks(bad).is_err());
        }
    }
}

#[test]
fn strict_json_escapes_labels_and_replaces_nonfinite_fields() {
    let mut report = run_benchmarks(config()).unwrap();
    let canonical = report.to_json();
    report.kernels[0].adiabatic.provenance_label = "quote\"\\\r\n\t\u{0000}\u{001f}π".into();
    report.kernels[0].adiabatic.clock_hz = f64::NAN;
    report.kernels[0].points[0].ln.trimmed.fidelity.p50 = f64::INFINITY;
    report.kernels[0].points[0].si.untrimmed.total_power_w = f64::NEG_INFINITY;
    report.config.f_sym_hz = f64::NAN;
    let edited = report.to_json();
    assert!(!edited.contains("NaN") && !edited.contains("inf"));
    let a = parse_strict(&canonical).unwrap();
    let b = parse_strict(&edited).unwrap();
    let prov = a.get("provenance").as_str();
    assert!(prov.contains("[I] UNCALIBRATED") && prov.contains("[SIM on I]"));
    assert_eq!(a.get("seed").as_u64(), u64::MAX);
    assert_eq!(a.get("samples").as_u64(), 64);
    let f_sym_hz = a.get("f_sym_hz").as_f64();
    let kernels = a.get("kernels").as_arr();
    assert_eq!(kernels.len(), 5);
    for k in kernels {
        let digital = k.get("digital_energy_j").as_f64();
        let points = k.get("points").as_arr();
        assert!(digital > 0.0 && points.len() == 6);
        for p in points {
            for policy in ["trimmed", "untrimmed"] {
                let mut best = (digital, "adiabatic_2lal");
                for (tech, target) in [
                    ("si", "photonic_thermo_optic"),
                    ("ln", "photonic_electro_optic"),
                ] {
                    let m = p.get(tech).get(policy);
                    let f = m.get("fidelity");
                    let chain = [
                        0.0,
                        f.get("min").as_f64(),
                        f.get("p10").as_f64(),
                        f.get("p50").as_f64(),
                        f.get("p90").as_f64(),
                        f.get("max").as_f64(),
                        1.0,
                    ];
                    assert!(chain.windows(2).all(|w| w[0] <= w[1]));
                    let yields = [
                        0.0,
                        f.get("yield_99").as_f64(),
                        f.get("yield_95").as_f64(),
                        f.get("yield_90").as_f64(),
                        1.0,
                    ];
                    assert!(yields.windows(2).all(|w| w[0] <= w[1]));
                    let epv = m.get("energy_per_vector_j").as_f64();
                    assert_eq!(epv, m.get("total_power_w").as_f64() / f_sym_hz);
                    if yields[1] >= 0.90 && epv < best.0 {
                        best = (epv, target);
                    }
                }
                assert_eq!(p.get(&format!("best_{policy}")).as_str(), best.1);
            }
        }
    }
    let k = &b.get("kernels").as_arr()[0];
    assert_eq!(
        k.get("adiabatic_2lal").get("provenance_label").as_str(),
        "quote\"\\\r\n\t\u{0000}\u{001f}π"
    );
    assert!(b.get("f_sym_hz").is_null() && k.get("adiabatic_2lal").get("clock_hz").is_null());
    let pt0 = &k.get("points").as_arr()[0];
    assert!(
        pt0.get("ln")
            .get("trimmed")
            .get("fidelity")
            .get("p50")
            .is_null()
    );
    assert!(
        pt0.get("si")
            .get("untrimmed")
            .get("total_power_w")
            .is_null()
    );
}
