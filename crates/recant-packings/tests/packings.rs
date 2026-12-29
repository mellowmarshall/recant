//! Integration tests porting `scripts/packings/test_packings.py` plus native Rust edge cases.

use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;

use recant_packings::constructions::{polynomial, schoolbook};
use recant_packings::dyadic::{Dyadic, I256};
use recant_packings::energy::crossover;
use recant_packings::fixed::{execute, extremes, layout, multiply_int};
use recant_packings::linear::{Linear, Tap};
use recant_packings::photonic::{
    Complex64, PyRandom, Receiver, analytical_l1_noise_factor, detect, field, noise_metrics,
    quantize, samples, simulate,
};
use recant_packings::proof::prove;
use recant_packings::report::{
    PackingsReport, SchemeRow, build_report, to_json_pretty, validate_finite,
};
use recant_packings::reversible::{GateCounts, linear as rev_linear, replay};
use recant_packings::search::frontier_u64;
use recant_packings::short_schedule::short_schedule;

fn run_cli(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_recant-packings"))
        .args(args)
        .output()
        .expect("recant-packings binary runs")
}

fn tile_map(report: &PackingsReport, n: usize) -> BTreeMap<&str, &SchemeRow> {
    report.tiles[&n]
        .iter()
        .map(|row| (row.scheme.as_str(), row))
        .collect()
}

#[test]
fn all_28_circuits_proved_replayed_and_deterministic() {
    let report = build_report(&[4, 8], 3, 314_159, Receiver::default()).expect("report builds");
    let repeat = build_report(&[4, 8], 3, 314_159, Receiver::default()).expect("deterministic");
    assert_eq!(report, repeat, "fixed seed must be deterministic");

    assert_eq!(report.tiles[&4].len(), 11);
    assert_eq!(report.tiles[&8].len(), 17);

    for (&n, rows) in &report.tiles {
        for r in rows {
            assert_eq!(r.entries_checked, n.pow(6));
            assert_eq!(r.max_rational_residual, "0");
            for f in r.fixed.values() {
                assert_eq!(f.guarded_mismatches, 0);
                assert_eq!(f.entries, 7 * n * n);
                assert!(f.narrow_mismatches > 0);
                assert_eq!(f.replay.gates.adder_cnot, 2 * f.replay.gates.adder_toffoli);
                assert_eq!(
                    f.replay.gates.total_cnot,
                    f.replay.gates.adder_cnot
                        + f.replay.gates.copy_cnot
                        + f.replay.gates.multiplier_cnot
                );
            }
            let configs: BTreeSet<(usize, u64)> = r
                .mzi
                .iter()
                .map(|m| (m.input_bits, (m.sigma * 1000.0).round() as u64))
                .collect();
            assert_eq!(
                configs,
                BTreeSet::from([(8, 1), (8, 10), (16, 1), (16, 10)])
            );
            for m in &r.mzi {
                assert!(m.min_snr_db <= m.snr_db);
                let reconstructed = m.enob_loss * 20.0 * 2.0f64.log10();
                assert!((reconstructed - m.loss_db).abs() < 1e-12);
            }
        }
    }

    let four = tile_map(&report, 4);
    let eight = tile_map(&report, 8);
    for (n, rows) in [(4usize, &four), (8usize, &eight)] {
        let levels = usize::BITS - n.leading_zeros() - 1;
        let sb_adds = n * n * (n - 1);
        let p7 = 7usize.pow(levels);
        let p4 = 4usize.pow(levels);
        for (name, rank, adds) in [
            ("schoolbook", n.pow(3), sb_adds),
            ("Strassen", p7, 6 * (p7 - p4)),
            ("Winograd", p7, 5 * (p7 - p4)),
        ] {
            assert_eq!(
                (rows[name].tile_metrics.rank, rows[name].tile_metrics.adds),
                (rank, adds)
            );
        }
        for bits in [8usize, 16usize] {
            let f = &rows["schoolbook"].fixed[&bits];
            assert_eq!(f.accumulator_bits, 2 * bits + levels as usize);
            assert_eq!(f.observed_peak_abs, (n as u128) * (1u128 << (2 * bits - 2)));
            assert_eq!(
                f.replay.gates.adder_cnot,
                8 * (2 * bits + levels as usize) as u64 * (n * n * (n - 1)) as u64
            );
            let partial_sum: u64 = ((bits + 1)..=(2 * bits)).map(|x| x as u64).sum();
            assert_eq!(
                f.replay.gates.multiplier_toffoli,
                8 * (n.pow(3) as u64) * partial_sum
            );
        }
        assert_eq!(rows["polynomial"].tile_metrics.max_denominator, n as u128);
        assert_eq!(rows["polynomial"].tile_metrics.max_abs_w, format!("1/{n}"));
        assert_eq!(
            rows["polynomial"].tile_metrics.frobenius_product_squared,
            n.pow(9).to_string()
        );
        assert!(rows["schoolbook"].mzi.iter().all(|m| m.loss_db == 0.0));
    }

    for name in ["accurate", "sparse", "shear", "short"] {
        assert_eq!(four[name].tile_metrics.rank, 48);
        for inner in ["Strassen", "Winograd"] {
            let key = format!("{name} x {inner}");
            let child = eight[key.as_str()];
            assert_eq!(child.tile_metrics.rank, 336);
            assert_eq!(child.tile_metrics.max_denominator, 2);
        }
    }
    assert_eq!(four["short"].tile_metrics.adds, 197);
    assert!((four["accurate"].tile_metrics.frobenius_product - 1440.0).abs() < 1e-12);
    assert!(
        four["shear"].tile_metrics.frobenius_product
            < four["sparse"].tile_metrics.frobenius_product
    );
    let shear_amp: u128 = four["shear"]
        .tile_metrics
        .unit_box_amplification_bound
        .parse()
        .unwrap();
    let sparse_amp: u128 = four["sparse"]
        .tile_metrics
        .unit_box_amplification_bound
        .parse()
        .unwrap();
    assert!(shear_amp < sparse_amp);

    let pts: Vec<(u64, u64)> = report.tiles[&4]
        .iter()
        .map(|r| (r.tile_metrics.rank as u64, r.tile_metrics.adds as u64))
        .collect();
    let kept: BTreeSet<(u64, u64)> = pts
        .iter()
        .zip(frontier_u64(&pts))
        .filter_map(|(&p, k)| k.then_some(p))
        .collect();
    assert_eq!(
        kept,
        BTreeSet::from([(64, 48), (56, 88), (49, 165), (48, 197)])
    );

    for (n, name, threshold, first, mcnot) in [
        (4usize, "short", ">1427/8", 42usize, 99_840u64),
        (8usize, "short x Winograd", ">6295/44", 37usize, 927_360u64),
        (
            8usize,
            "accurate x Strassen",
            ">4261/22",
            32usize,
            698_880u64,
        ),
    ] {
        let rows = if n == 4 { &four } else { &eight };
        let row = rows[name];
        assert_eq!(row.first_win_bits.schoolbook_total_gates, Some(first));
        assert!(row.first_win_bits.schoolbook_both_gate_types.unwrap() >= first);
        assert_eq!(row.energy[&8].bit_add_break_even_vs_schoolbook, threshold);
        assert_eq!(row.energy[&8].gates.multiplier_cnot, mcnot);
        for bits in [8usize, 16usize] {
            let cost = &row.energy[&bits];
            let base = &rows["schoolbook"].energy[&bits];
            assert!(cost.gates.total_cnot > base.gates.total_cnot);
            assert!(cost.gates.total_toffoli > base.gates.total_toffoli);
            assert_eq!(cost.gates, row.fixed[&bits].replay.gates);
            assert!((cost.cnot_fj - (cost.gates.total_cnot as f64) * 1.07).abs() < 1e-9);
            assert!((cost.equal_gate_fj - (cost.total_gates as f64) * 1.07).abs() < 1e-9);
            assert!(cost.bit_add_delta_vs_schoolbook_at_30 > 0);
        }
    }

    assert_eq!(
        four["schoolbook"].fixed[&8].replay.workspace.ancilla_bits,
        64 * 16 + 49 * 18 + 1
    );
    assert!(four["schoolbook"].energy[&8].pareto_gates);
    assert!(!four["polynomial"].pareto_exact);
    assert!(!four["polynomial"].pareto_with_noise);

    // Width-scaled MAC comparison honestly reflects 8-bit operand growth vs 64-bit win.
    assert!(
        four["short"].energy[&8].width_scaled_mac_equivalent
            > four["schoolbook"].energy[&8].width_scaled_mac_equivalent
    );
    assert!(
        four["short"].energy[&8].word_add_width_scaled_pj
            > four["schoolbook"].energy[&8].word_add_width_scaled_pj
    );
    assert!(
        four["short"].energy[&64].width_scaled_mac_equivalent
            < four["schoolbook"].energy[&64].width_scaled_mac_equivalent
    );
    assert!(
        four["short"].energy[&64].word_add_width_scaled_pj
            < four["schoolbook"].energy[&64].word_add_width_scaled_pj
    );
}

#[test]
fn proof_detects_tiny_spurious_monomial_and_bad_denominator() {
    let mut tile = schoolbook(4);
    let d: u128 = 1u128 << 90;
    tile.w.denominator = d;
    tile.w.outputs = tile.w.outputs.iter().map(|t| t.times(d as i128)).collect();
    let last = *tile.w.outputs.last().unwrap();
    let combined = tile.w.combine(last, Tap::unit(0));
    *tile.w.outputs.last_mut().unwrap() = combined;
    let (checked, residual) = prove(&tile).expect("exact dyadic proof runs");
    assert_eq!(checked, 4096);
    assert_eq!(residual, Dyadic::new(I256::ONE, 90));
    assert_eq!(residual.to_string(), format!("1/{d}"));

    tile.w.denominator = 3;
    assert!(prove(&tile).is_err());
}

#[test]
fn receiver_input_limits_and_order_independent_reference() {
    assert_eq!(quantize(&[-1.0, 0.5, 1.0], 8), vec![-128, 64, 127]);
    let r = Receiver::default();
    let bright = field(1.0, 0.0, 0.0, 0.01);
    let dark = field(0.0, 0.0, 0.0, 0.01);
    assert!((bright.norm_sq() / dark.norm_sq() - 1e4).abs() < 1e-6);
    assert!((detect(bright, Complex64::new(-bright.re, -bright.im), &r, 0.0) + 1.0).abs() < 1e-12);
    assert!((detect(dark, dark, &r, 0.0) - 1e-4).abs() < 1e-12);
    assert!((detect(dark, dark.conj(), &r, 0.0) + 1e-4).abs() < 1e-12);
    assert!(r.variance(2.0) > r.variance(0.0));
    assert!(r.variance(0.0) > 0.0);
    assert!((field(1.0, std::f64::consts::PI, 0.5, 0.0).re + 1.5).abs() < 1e-12);

    let src = samples(2, 4, 17);
    let cases: Vec<(Vec<i128>, Vec<i128>)> = src
        .iter()
        .map(|(a, b, _)| (quantize(a, 8), quantize(b, 8)))
        .collect();
    let targets: Vec<Vec<f64>> = src.into_iter().map(|(_, _, c)| c).collect();
    let poly_run = simulate(&polynomial(), &cases, &targets, 8, 0.01, 18, &r);
    let sb_run = simulate(&schoolbook(2), &cases, &targets, 8, 0.01, 18, &r);
    let sb_m = noise_metrics(8, 0.01, &sb_run, &sb_run);
    let poly_m = noise_metrics(8, 0.01, &poly_run, &sb_run);
    assert_eq!(sb_m.loss_db, 0.0);
    assert!(poly_m.loss_db > 0.0);
    assert!(
        analytical_l1_noise_factor(&polynomial()) >= analytical_l1_noise_factor(&schoolbook(2))
    );
}

#[test]
fn output_shift_zero_second_operand_and_width_boundary_41_42() {
    let mut plane = Linear::new(1, 1);
    let wire = plane.combine(Tap::unit(0), Tap::new(0, 0));
    plane.finish([wire.times(2)]);
    assert_eq!(execute(&plane, &[-3], 4), (vec![-6], 6));
    let mut counts = GateCounts::default();
    let mut wires = vec![vec![1, 0, 1, 1]];
    let out = rev_linear(&plane, &mut wires, 4, &mut counts, false).unwrap();
    assert_eq!(out, vec![vec![0, 1, 0, 1]]);
    assert_eq!(counts.copy_cnot, 4);
    rev_linear(&plane, &mut wires, 4, &mut counts, true).unwrap();
    assert_eq!(wires, vec![vec![1, 0, 1, 1]]);

    assert_eq!(crossover(64, 144, 64, 48), "never");
    assert_eq!(crossover(64, 48, 49, 198), "<10");

    let sb = schoolbook(4);
    let sh = short_schedule();
    for bits in [41usize, 42usize] {
        let cases = extremes(4, bits);
        let expected: Vec<Vec<i128>> = cases.iter().map(|(a, b)| multiply_int(a, b, 4)).collect();
        let sb_c = replay(&sb, bits, layout(&sb, bits, None), &cases, &expected).unwrap();
        let sh_c = replay(&sh, bits, layout(&sh, bits, None), &cases, &expected).unwrap();
        let sb_tot = sb_c.gates.total_cnot + sb_c.gates.total_toffoli;
        let sh_tot = sh_c.gates.total_cnot + sh_c.gates.total_toffoli;
        assert_eq!(sh_tot < sb_tot, bits == 42);
    }
}

#[test]
fn py_random_matches_cpython_and_non_finite_json_is_rejected() {
    let mut rng = PyRandom::new(314_159);
    let got: Vec<f64> = (0..4).map(|_| rng.random()).collect();
    let want = [
        0.19236379321481523,
        0.2868424512347926,
        0.11815528251671126,
        0.3062919199970693,
    ];
    for (a, b) in got.iter().zip(want) {
        assert!((a - b).abs() < 1e-16, "random mismatch: {a} vs {b}");
    }
    let mut grng = PyRandom::new(314_159);
    let g_got: Vec<f64> = (0..4).map(|_| grng.gauss(0.0, 1.0)).collect();
    let g_want = [
        0.291305168564113,
        0.7689259604812969,
        0.6301751065164051,
        0.578175939540361,
    ];
    for (a, b) in g_got.iter().zip(g_want) {
        assert!((a - b).abs() < 1e-15, "gauss mismatch: {a} vs {b}");
    }

    let mut report = build_report(&[4], 1, 314_159, Receiver::default()).unwrap();
    assert!(to_json_pretty(&report).is_ok());
    report.receiver.extinction_db = f64::NAN;
    assert!(validate_finite(&report).is_err());
    assert!(to_json_pretty(&report).is_err());
    report.receiver.extinction_db = f64::INFINITY;
    assert!(to_json_pretty(&report).is_err());
}

#[test]
fn cli_replay_csv_and_rejects_invalid_trials() {
    let tmp = std::env::temp_dir().join(format!("recant-packings-cli-{}.csv", std::process::id()));
    let out = run_cli(&[
        "--size",
        "4",
        "--seed",
        "314159",
        "--trials",
        "3",
        "--csv",
        tmp.to_str().unwrap(),
    ]);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let parsed: serde_json::Value = serde_json::from_slice(&out.stdout).expect("valid JSON output");
    assert_eq!(parsed["tiles"]["4"].as_array().unwrap().len(), 11);
    assert!(parsed["tiles"].get("8").is_none());

    let csv_text = std::fs::read_to_string(&tmp).expect("csv created");
    let _ = std::fs::remove_file(&tmp);
    let lines: Vec<&str> = csv_text.lines().collect();
    assert_eq!(lines.len(), 1 + 11 * 6);
    assert!(lines[0].contains("word_add_width_scaled_pj"));
    assert!(lines[0].contains("mzi_0.01_snr_db"));

    let bad = run_cli(&["--trials", "0"]);
    assert!(!bad.status.success());
    let err = String::from_utf8_lossy(&bad.stderr);
    assert!(err.contains("trials must be positive"), "got: {err}");
}
