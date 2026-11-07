//! The loss-split and per-source sections of the slice-2 report (issue
//! #269 review; [`crate::lal2_split`]).

use std::fmt::Write;

use crate::clocks::Shape;
use crate::harmonic::Bank;
use crate::lal2::Family;
use crate::lal2_report::{aj, header, ns};
use crate::lal2_split::{self, FIT_RAMPS};
use crate::lal2_sweep::{self as sw, Results, Run};

/// Ramps of the per-source table, seconds (10 and 1 MHz).
const SOURCE_RAMPS: [f64; 2] = [10e-9, 100e-9];

/// Orders of the per-source table (plain and Lanczos each).
const SOURCE_ORDER: usize = 9;

fn per_op(o: &crate::energy::Flow, run: &Run) -> f64 {
    o.net() / run.outcome.ops as f64
}

fn split_section(out: &mut String, r: &Results) {
    let ramps: Vec<String> = FIT_RAMPS.iter().map(|x| ns(*x)).collect();
    let _ = writeln!(
        out,
        "## Parts of the waveform loss [SIM]\n\nLeast-squares fits over the ramps {} ns (cycles 100 ns–1 µs, 10–1 MHz): ΔE = a + b·T and, with the trapezoid, D = D₀ + d·T (T = cycle). **a** is the per-cycle part (independent of the cycle time), **b** a static current term of either sign (e.g. leakage changed by the bank's plateau levels); D₀ is the energy the resonators circulate per cycle without the clock-fed leakage. ± = one standard error; residual = rms / largest deviation of ΔE from the line.\n",
        ramps.join(", ")
    );
    header(
        out,
        &[
            "family",
            "bank",
            "a (aJ)",
            "D₀ (aJ)",
            "a / D₀",
            "b (pW)",
            "b / P_leak",
            "residual (aJ)",
        ]
        .map(String::from),
    );
    for fam in Family::ALL {
        let leak = r.leak_of(fam).map_or(f64::NAN, |l| l.power);
        for b in sw::banks() {
            let s = Shape::Harmonic(b);
            let Some(x) = lal2_split::split(r, fam, &s) else {
                continue;
            };
            let l = &x.loss;
            let _ = writeln!(
                out,
                "| {} | {} | {:+.2} ± {:.2} | {} | {:+.2}% | {:+.1} ± {:.2} | {:+.1}% | {:.2} / {:.2} |",
                fam.name(),
                s.label(),
                l.a * 1e18,
                l.se.0 * 1e18,
                aj(x.circulating.a),
                100.0 * x.per_cycle_fraction(),
                l.b * 1e12,
                l.se.1 * 1e12,
                100.0 * l.b / leak,
                l.residual.0 * 1e18,
                l.residual.1 * 1e18
            );
        }
    }
    let _ = writeln!(out);
}

fn source_section(out: &mut String, r: &Results) {
    let _ = writeln!(
        out,
        "## Waveform loss by source [SIM]\n\nΔ of each source's net energy per operation, bank minus trapezoid (aJ): the 8 clock phases, the 2LAL helper clamps, the data drivers and the supply; then the net energy the ideal data drivers and helper clamps themselves supply under the bank (their generators are not modelled, so this part of the loss belongs to whatever drives them). In S2LAL a large static exchange runs between the supply and the clocks (Δ clocks ≈ −Δ supply, growing with the cycle; its sign follows the bank): it is not dissipated in the cell, but the resonators must sink or source it.\n"
    );
    header(
        out,
        &[
            "family",
            "bank",
            "ramp (ns)",
            "ΔE",
            "Δ clocks",
            "Δ clamps",
            "Δ data",
            "Δ supply",
            "data net",
            "clamps net",
        ]
        .map(String::from),
    );
    for fam in Family::ALL {
        for b in [Bank::ideal(SOURCE_ORDER), Bank::lanczos(SOURCE_ORDER)] {
            let s = Shape::Harmonic(b);
            for ramp in SOURCE_RAMPS {
                let (Some(x), Some(t)) = (
                    r.energy_at(fam, &s, ramp),
                    r.energy_at(fam, &Shape::Trapezoid, ramp),
                ) else {
                    continue;
                };
                let (o, p) = (&x.outcome, &t.outcome);
                let d = |f: fn(&crate::s2lal_bench::Outcome) -> crate::energy::Flow| {
                    aj(per_op(&f(o), x) - per_op(&f(p), t))
                };
                let _ = writeln!(
                    out,
                    "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
                    fam.name(),
                    s.label(),
                    ns(ramp),
                    aj(o.per_op() - p.per_op()),
                    d(|o| o.clocks()),
                    d(|o| o.clamps),
                    d(|o| o.data),
                    d(|o| o.supply),
                    aj(per_op(&o.data, x)),
                    aj(per_op(&o.clamps, x)),
                );
            }
        }
    }
    let _ = writeln!(out);
}

/// Append the split and per-source sections to `out`.
pub fn render(out: &mut String, r: &Results) {
    split_section(out, r);
    source_section(out, r);
}
