//! App A (#42, orbital) and App B (#43, 3D stack) on the report's real
//! kernels (`cases::all`), the committed tables and `recant-sim`'s
//! physics: the winners of the 10 MHz Clocked ledger (ChaCha20, the Q15
//! FIR and FFT) need less radiator and stack taller than Baseline A,
//! CRC-32 needs more radiator and loses stacked throughput in Clocked
//! mode, the kernels without a Baseline A row report none, and every
//! figure carries the set's UNCALIBRATED label.

use recant_engine::apps_orbital::{self, OrbitalRow};
use recant_engine::apps_stack3d::{self, STACK_THERMAL_LIMIT_W_PER_CM2, StackRow};
use recant_engine::cases;
use recant_engine::ledger::{Ledger, Mode};
use recant_engine::prices::{Prices, Tables};
use recant_sim::stack_3d::MAX_STACK_TIERS;

struct Apps {
    prices: Vec<Prices>,
    orbital: Vec<OrbitalRow>,
    stack: Vec<StackRow>,
}

fn apps() -> Apps {
    let t = Tables::committed().expect("tables");
    let prices = Prices::all(&t).expect("prices");
    let cs = cases::all().expect("cases");
    assert!(cs.iter().all(|c| c.matches_golden));
    Apps {
        orbital: apps_orbital::rows(&t, &cs, &prices).expect("App A"),
        stack: apps_stack3d::rows(&cs, &prices).expect("App B"),
        prices,
    }
}

const WINNERS: [&str; 3] = ["ChaCha20", "Q15 FIR", "Q15 FFT"];
const NO_BASELINE: [&str; 2] = ["INT8 GEMM tile", "ChaCha20 quarter round"];

fn ten_clocked<T>(rows: &[T], set: impl Fn(&T) -> (&str, Mode)) -> Vec<&T> {
    rows.iter()
        .filter(|r| set(r) == ("stage2-10MHz", Mode::Clocked))
        .collect()
}

#[test]
fn orbital_covers_every_kernel_pick_and_mode() {
    let a = apps();
    let names: Vec<&str> = cases::all()
        .expect("cases")
        .iter()
        .map(|c| c.name)
        .collect();
    for p in &a.prices {
        for mode in Mode::ALL {
            for n in &names {
                let k = a
                    .orbital
                    .iter()
                    .filter(|r| r.set == p.name && r.mode == mode && r.kernel == *n)
                    .count();
                // CRC-32 has two Baseline A rows (`crc32`, `crc32_table`).
                assert_eq!(k, if *n == "CRC-32" { 2 } else { 1 }, "{n} {mode:?}");
            }
        }
    }
    for r in &a.orbital {
        assert!(r.energy_j.0 > 0.0 && r.energy_j.0 <= r.energy_j.1, "{r:?}");
        assert!(r.radiator_cm2.0 <= r.radiator_cm2.1);
        assert!(r.radiator_g.0 > 0.0 && r.leo_upsets_per_day > 0.0);
        // Compute per radiator area times energy is the radiator flux.
        let f = r.runs_per_s_per_m2.0 * r.energy_j.0;
        assert!((f / (r.runs_per_s_per_m2.1 * r.energy_j.1) - 1.0).abs() < 1e-12);
        if let Some(b) = &r.baseline {
            // Matched-throughput radiator over Baseline A's is E / E_A.
            let m = b.matched_radiator_cm2.0 / b.radiator_cm2;
            assert!((m / b.area_ratio.0 - 1.0).abs() < 1e-9, "{r:?}");
            assert!(b.area_ratio.0 <= b.area_ratio.1);
        }
    }
}

#[test]
fn orbital_winners_need_less_radiator_and_crc32_more() {
    let a = apps();
    let rows = ten_clocked(&a.orbital, |r| (r.set.as_str(), r.mode));
    for r in &rows {
        match r.baseline.as_ref() {
            Some(b) if WINNERS.contains(&r.kernel) => {
                assert!(b.area_ratio.1 < 1.0, "{} {:?}", r.kernel, b.area_ratio);
                assert!(b.matched_radiator_cm2.1 < b.radiator_cm2);
            }
            Some(b) if r.kernel == "CRC-32" => {
                assert!(b.area_ratio.0 > 1.0, "{} {:?}", b.workload, b.area_ratio);
                assert!(b.matched_radiator_cm2.0 > b.radiator_cm2);
            }
            Some(b) => panic!("{} has Baseline A row {}", r.kernel, b.workload),
            None => assert!(NO_BASELINE.contains(&r.kernel), "{}", r.kernel),
        }
    }
    assert!(
        rows.iter()
            .any(|r| r.kernel == "INT8 GEMM tile" && r.baseline.is_none())
    );
}

#[test]
fn stack_tiers_are_sustainable_and_winners_stack_taller() {
    let a = apps();
    for r in &a.stack {
        assert!(r.max_tiers.1 <= r.max_tiers.0 && r.max_tiers.0 <= MAX_STACK_TIERS);
        assert!(r.tier_load_f > 0.0 && r.eta_3d > 0.0 && r.eta_3d <= r.eta);
        // The stack at its own eta_3d stays under the thermal limit.
        let w = r.w_per_cm2_per_tier.1 * f64::from(r.max_tiers.1);
        assert!(w <= STACK_THERMAL_LIMIT_W_PER_CM2 * (1.0 + 1e-12), "{r:?}");
        if let Some(b) = &r.baseline {
            let wb = b.w_per_cm2_per_tier;
            assert!(f64::from(b.max_tiers) * wb <= STACK_THERMAL_LIMIT_W_PER_CM2);
            assert!(f64::from(b.max_tiers + 1) * wb > STACK_THERMAL_LIMIT_W_PER_CM2);
        }
    }
    let rows = ten_clocked(&a.stack, |r| (r.set.as_str(), r.mode));
    for r in rows.iter().filter(|r| WINNERS.contains(&r.kernel)) {
        let b = r.baseline.as_ref().expect("a winner has Baseline A");
        assert!(
            r.max_tiers.1 > b.max_tiers,
            "{} {}",
            r.kernel,
            r.interconnect
        );
        assert!(r.w_per_cm2_per_tier.1 < b.w_per_cm2_per_tier);
    }
    for r in rows.iter().filter(|r| r.kernel == "CRC-32") {
        let b = r.baseline.as_ref().expect("CRC-32 has Baseline A");
        assert!(
            b.throughput_ratio.0 < 1.0 && b.throughput_ratio.1 < 1.0,
            "{} {} {:?}",
            b.workload,
            r.interconnect,
            b.throughput_ratio
        );
    }
    for r in rows.iter().filter(|r| NO_BASELINE.contains(&r.kernel)) {
        assert!(r.baseline.is_none(), "{}", r.kernel);
    }
}

#[test]
fn stack_derating_reprices_the_ledger() {
    let a = apps();
    let t = Tables::committed().expect("tables");
    let p = Prices::all(&t).expect("prices").remove(0);
    let cs = cases::all().expect("cases");
    let fft = cs.iter().find(|c| c.name == "Q15 FFT").expect("FFT");
    let (k, sh) = apps_orbital::run_of(fft);
    let r = a
        .stack
        .iter()
        .find(|r| r.kernel == "Q15 FFT" && r.set == p.name && r.mode == Mode::Clocked)
        .expect("row");
    let one = Ledger::of(k, &sh, &p, r.eta, Mode::Clocked).total();
    let top = Ledger::of(k, &sh, &p, r.eta_3d, Mode::Clocked).total();
    assert!(
        top.1 >= one.1,
        "a derated stack costs at least one tier's energy"
    );
    let area = apps_orbital::array_area_cm2(sh.pes).expect("area");
    let w = one.1 / apps_orbital::run_seconds(k, &p) / area;
    assert!((w / r.w_per_cm2_per_tier.1 - 1.0).abs() < 1e-12);
}

#[test]
fn every_rendered_table_carries_the_uncalibrated_label() {
    let a = apps();
    let orbital = apps_orbital::markdown(&a.orbital);
    let stack = apps_stack3d::markdown(&a.stack);
    for p in &a.prices {
        let label = p.label();
        assert!(label.starts_with("UNCALIBRATED (") && label.ends_with("; gate open)"));
        assert!(
            orbital.contains(&label) && stack.contains(&label),
            "{label}"
        );
    }
    for r in &a.orbital {
        assert!(r.label.starts_with("UNCALIBRATED"));
    }
    for r in &a.stack {
        assert!(r.label.starts_with("UNCALIBRATED"));
    }
    for md in [&orbital, &stack] {
        assert!(md.contains("| INT8 GEMM tile |") && md.contains("none |"));
    }
    assert!(
        orbital.contains("`assume pe-area`") && orbital.contains("`assume radiator-areal-density`")
    );
    assert!(stack.contains("`assume pe-area`") && stack.contains("`assume stack-thermal-limit`"));
    assert_eq!(orbital, apps_orbital::markdown(&a.orbital), "deterministic");
}
