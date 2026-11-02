//! Report the leakage calibration of every ASAP7 device flavor and corner on
//! the INVx1 cell (issue #14).
//!
//! For each flavor (SLVT, LVT, RVT, SRAM) and corner (TT, FF, SS) with a
//! Liberty file, this applies the LVT TT shifts of
//! [`calibration::LVT_TT`] to the flavor's NMOS and PMOS unchanged, compares
//! the leakage and all 49 delay-table points with the Liberty data,
//! and also fits the shifts to that case alone. Needs the tools of
//! `scripts/spice/setup.sh`. Run with
//! `cargo run --release -p recant-spice --example asap7_calibrate`.

use recant_spice::asap7::{self, Case, Flavor};
use recant_spice::{calibration, compare};

fn main() -> Result<(), String> {
    let t = asap7::tools_dir();
    let shift = (
        calibration::LVT_TT[0].dvtshift,
        calibration::LVT_TT[1].dvtshift,
    );
    let pct = |s: f64, l: f64| 100.0 * (s / l - 1.0);
    for corner in ["TT", "FF", "SS"] {
        for flavor in Flavor::ALL {
            let Ok(case) = Case::load(&t, flavor, corner) else {
                continue;
            };
            let l0 = case.leakage((0.0, 0.0))?;
            let l1 = case.leakage(shift)?;
            let points = case.points(shift, 0..=6)?;
            let (mean_abs, max_abs, max_floor) = (0..4).map(|k| compare::stats(&points, k)).fold(
                (0.0f64, 0.0f64, 0.0f64),
                |(m, x, f), s| {
                    (
                        m.max(s.mean_abs),
                        x.max(s.max_abs),
                        f.max(s.max_abs_over_floor),
                    )
                },
            );
            let own = case.fit().map_or("no fit".to_string(), |(dn, dp)| {
                format!("n {:+5.1} p {:+5.1} mV", dn * 1e3, dp * 1e3)
            });
            let c = case.conditions;
            println!(
                "{:<4} {corner} {:.2} V {:>3} C | leakage uncal {:+4.0}% {:+4.0}% | LVT-TT shift: leakage {:+5.1}% {:+5.1}%, delay mean|e| {mean_abs:.1}% max|e| {max_abs:.1}% (over 1 ps: {max_floor:.1}%) | own fit {own}",
                flavor.lib(),
                c.vdd,
                c.temp,
                pct(l0.sim_in_low, l0.lib_in_low),
                pct(l0.sim_in_high, l0.lib_in_high),
                pct(l1.sim_in_low, l1.lib_in_low),
                pct(l1.sim_in_high, l1.lib_in_high),
            );
        }
    }
    Ok(())
}
