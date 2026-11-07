//! The device sections of the Vdd × flavor report (issue #16,
//! [`crate::vdd_flavor_report`]): the calibration each flavor ran with,
//! the T-gate conduction rule and the RC chains (the harmonic-clock
//! margins at the picks are [`crate::vdd_flavor_harmonic`]'s).

use std::fmt::Write;

use crate::asap7::Flavor;
use crate::lal2_report::{header, ns};
use crate::tgate_sweep::VDDS;
use crate::vdd_flavor::{CHAIN_CONDS, CHAIN_RAMPS, Cond, FLAVORS};
use crate::vdd_flavor_chain::{self as chain, Chain};
use crate::vdd_flavor_report::{grid, mhz};
use crate::vdd_flavor_results::Results;

/// The largest difference (V) between a flavor's corner-fitted shift and
/// its TT shift, over the flavors fitted at their own corners.
pub fn corner_shift_spread(r: &Results) -> f64 {
    let tt = |f: Flavor| {
        r.shifts
            .iter()
            .find(|s| s.0 == f && s.1 == "TT")
            .map(|s| s.3)
    };
    r.shifts
        .iter()
        .filter(|s| s.1 != "TT" && s.2 == s.1)
        .filter_map(|s| {
            let t = tt(s.0)?;
            Some((s.3.0 - t.0).abs().max((s.3.1 - t.1).abs()))
        })
        .fold(0.0, f64::max)
}

/// The shifts each flavor and corner ran with.
pub fn calibration(out: &mut String, r: &Results) {
    let borrowed: Vec<String> = r
        .shifts
        .iter()
        .filter(|s| s.1 != s.2)
        .map(|s| format!("{} {}", s.0.lib(), s.1))
        .collect();
    let _ = writeln!(
        out,
        "## Calibration\n\nEach flavor and corner uses the PDK's cards of that corner with a `dvtshift` pair fitted to its INVx1 Liberty leakage (#94). {} = the PDK cards of that corner with the TT-fitted shift (no Liberty file exists for them to check against); for the other flavors the corner-fitted shift differs from TT by ≤ {:.1} mV.\n",
        if borrowed.is_empty() {
            "None".into()
        } else {
            borrowed.join(", ")
        },
        corner_shift_spread(r) * 1e3
    );
    header(
        out,
        &["flavor", "corner", "fitted at", "dvtshift n / p (mV)"].map(String::from),
    );
    for s in &r.shifts {
        let _ = writeln!(
            out,
            "| {} | {} | {} | {:.2} / {:.2} |",
            s.0.lib(),
            s.1,
            s.2,
            s.3.0 * 1e3,
            s.3.1 * 1e3
        );
    }
    out.push('\n');
}

/// The T-gate conduction tables.
pub fn conduction(out: &mut String, r: &Results) {
    let _ = writeln!(
        out,
        "## T-gate conduction against Vdd ≳ 2|Vt|\n\nDC sweep of #86 on the cell devices (bare 1-fin T-gate, the case's fitted shifts). Entry: worst over the grid's corners and temperatures of the mid-swing on-resistance (kΩ) / `2·max(Vtn, |Vtp|)` (V, constant-current threshold, worst case); `✓` where Vdd ≥ that; `*`: the DC sweep could not finish at some corner–temperature pair (its reason is in the cache; the thresholds are kept), so the R_on worst is over the others only.\n"
    );
    let figures = |f: Flavor, v: f64| -> Vec<_> {
        Cond::grid()
            .into_iter()
            .filter_map(|c| r.tgate_at(f, c, v))
            .collect()
    };
    grid(out, &|f, v| {
        let ts = figures(f, v);
        if ts.is_empty() {
            return "—".into();
        }
        let rm = ts
            .iter()
            .filter_map(|t| t.r)
            .map(|x| x.0)
            .fold(0.0, f64::max);
        let vt2 = ts
            .iter()
            .map(|t| 2.0 * t.vt.0.max(t.vt.1))
            .fold(0.0, f64::max);
        let ok = if v >= vt2 { " ✓" } else { "" };
        let part = if ts.iter().any(|t| t.r.is_none()) || ts.len() < Cond::grid().len() {
            "*"
        } else {
            ""
        };
        format!("{:.1}{part} / {vt2:.3}{ok}", rm * 1e-3)
    });
    let _ = writeln!(
        out,
        "Worst-point on-resistance of 1 / 2 / 3 T-gates in series (kΩ), worst over the grid's corners and temperatures (the `*` pairs above omitted):\n"
    );
    grid(out, &|f, v| {
        let w = |k: usize| {
            figures(f, v)
                .iter()
                .filter_map(|t| t.r)
                .map(|x| x.1[k])
                .fold(0.0, f64::max)
        };
        format!(
            "{:.1} / {:.1} / {:.1}",
            w(0) * 1e-3,
            w(1) * 1e-3,
            w(2) * 1e-3
        )
    });
}

fn chain_entry(r: &Results, f: Flavor, v: f64, ramp: f64, c: Chain) -> String {
    let runs: Vec<_> = r
        .chain
        .iter()
        .filter(|x| x.flavor == f && x.timing.vdd == v && x.timing.ramp == ramp && x.chain == c)
        .collect();
    if runs.is_empty() || runs.iter().any(|x| x.arrival.is_none()) {
        return "—".into();
    }
    let lag = runs
        .iter()
        .filter_map(|x| x.arrival)
        .map(|a| a.lag)
        .fold(0.0, f64::max);
    let loss = runs
        .iter()
        .filter_map(|x| x.arrival)
        .map(|a| a.loss)
        .fold(0.0, f64::max);
    format!("{:.1} / {:.2}", lag * 1e12, loss * 100.0)
}

/// The RC chain tables.
pub fn chains(out: &mut String, r: &Results) {
    let _ = writeln!(
        out,
        "## Series depth and fan-out: RC chains (transient)\n\nRC chains, not logic: one trapezoid clock phase through `d` T-gates held on (NMOS gate at Vdd, PMOS gate at 0) into a linear capacitor of `n` downstream buffers' gates ([`vdd_flavor_chain`]). Entry: phase lag (ps) / amplitude loss (% of Vdd), worst over {}; `—`: the run could not finish.\n",
        CHAIN_CONDS.map(|c| c.label()).join(", ")
    );
    let configs = chain::configurations();
    for ramp in CHAIN_RAMPS {
        let mut cols = vec!["flavor".to_string(), "Vdd (V)".to_string()];
        cols.extend(
            configs
                .iter()
                .map(|c| format!("d={} n={}", c.depth, c.fanout)),
        );
        let _ = writeln!(out, "### Ramp {} ns ({})\n", ns(ramp), mhz(ramp));
        header(out, &cols);
        for f in FLAVORS {
            for v in VDDS {
                let e: Vec<String> = configs
                    .iter()
                    .map(|&c| chain_entry(r, f, v, ramp, c))
                    .collect();
                let _ = writeln!(out, "| {} | {v:.2} | {} |", f.lib(), e.join(" | "));
            }
        }
        out.push('\n');
    }
}
