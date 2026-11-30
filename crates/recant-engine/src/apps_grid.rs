//! App 1, `grid_phasor_monitor` (#45, slice 1): the energy of one grid
//! cycle of a grid sensor. Each grid cycle runs the report kernels
//! ([`crate::cases::all`]) [`GRID_KERNELS`] once each: the 64-point Q15
//! FFT (the phasor), the 114-byte ChaCha20 packet and its CRC-32.
//!
//! **Ledger.** The grid cycle's energy is the sum of the three kernels'
//! [`Ledger::of`] totals at every stage-2 operating point (pick and every
//! η of its set) and both modes, against the exact sum of the matching
//! Baseline A rows ([`crate::baseline::rows_for`]). CRC-32 has two
//! Baseline A rows (`crc32`, `crc32_table`), so each row carries two
//! Baseline A sums. Every row carries its set's label ([`Prices::label`]):
//! CALIBRATED at 10 MHz, UNCALIBRATED at 1 MHz (#23's gate state at each pick).
//!
//! **Continuous vs burst.** The three kernels' tank over one grid period
//! at [`GRID_HZ`] [I] is [`apps_tank::profile`]: the #18 reference bank on
//! the kernels' real tank traces, continuous (a LOWER BOUND) vs burst (an
//! UPPER BOUND) (see [`crate::apps_tank`]).
//!
//! The harmonic detector of #45 is [`HARMONIC_DETECTOR`]: it has no golden
//! reference yet.

use std::fmt::Write;

use recant_energy::calibrate::Pair;
use recant_spice::tank_schema::PHASES;

use crate::apps_orbital::{mid_eta, run_of};
use crate::apps_tank::{self, STARTUP_TAUS, TankProfile, pair};
use crate::baseline::{self, Baseline};
use crate::cases::Case;
use crate::ledger::{Ledger, Mode};
use crate::prices::Prices;

/// The kernels of one grid cycle, by [`Case::name`].
pub const GRID_KERNELS: [&str; 3] = ["Q15 FFT", "ChaCha20", "CRC-32"];

/// The grid frequency, Hz [I].
pub const GRID_HZ: f64 = 50.0;

/// The harmonic detector's state in every table.
pub const HARMONIC_DETECTOR: &str = "not measured (no golden reference)";

/// One Baseline A sum of a grid cycle.
#[derive(Clone, Debug, PartialEq)]
pub struct GridBaseline {
    /// The Baseline A workloads summed, in [`GRID_KERNELS`] order.
    pub workloads: Vec<&'static str>,
    /// Their energy per grid cycle, J.
    pub energy_j: f64,
    /// The array's energy over Baseline A's (low..high).
    pub ratio: Pair,
}

/// One grid cycle at one pick, η and mode.
#[derive(Clone, Debug, PartialEq)]
pub struct GridRow {
    /// The stage-2 set.
    pub set: String,
    /// Its label.
    pub label: String,
    /// The ledger mode.
    pub mode: Mode,
    /// The η.
    pub eta: f64,
    /// Each kernel's ledger total, J (low..high), in [`GRID_KERNELS`] order.
    pub parts: Vec<(&'static str, Pair)>,
    /// Their sum, J (low..high).
    pub energy_j: Pair,
    /// The array cycles of the three runs.
    pub cycles: u64,
    /// Every Baseline A sum (one per CRC-32 row).
    pub baseline: Vec<GridBaseline>,
}

/// The grid kernels of `cases`, in [`GRID_KERNELS`] order.
pub fn grid_cases(cases: &[Case]) -> Result<Vec<&Case>, String> {
    GRID_KERNELS
        .iter()
        .map(|n| {
            cases
                .iter()
                .find(|c| c.name == *n)
                .ok_or_else(|| format!("no {n} case"))
        })
        .collect()
}

/// Every Baseline A sum of a grid cycle: one per combination of the
/// kernels' Baseline A rows.
pub fn baseline_sums() -> Result<Vec<(Vec<&'static str>, f64)>, String> {
    let mut sums = vec![(Vec::new(), 0.0)];
    for n in GRID_KERNELS {
        let rows: Vec<Baseline> = baseline::rows_for(n)?;
        if rows.is_empty() {
            return Err(format!("{n}: no Baseline A row"));
        }
        let mut next = Vec::new();
        for (w, e) in &sums {
            for b in &rows {
                let mut w = w.clone();
                w.push(b.workload);
                next.push((w, e + b.energy));
            }
        }
        sums = next;
    }
    Ok(sums)
}

fn add(a: Pair, b: Pair) -> Pair {
    (a.0 + b.0, a.1 + b.1)
}

fn ledger(cs: &[&Case], p: &Prices, eta: f64, mode: Mode) -> Vec<(&'static str, Pair)> {
    cs.iter()
        .map(|c| {
            let (k, sh) = run_of(c);
            (c.name, Ledger::of(k, &sh, p, eta, mode).total())
        })
        .collect()
}

fn sum(parts: &[(&'static str, Pair)]) -> Pair {
    parts.iter().fold((0.0, 0.0), |a, x| add(a, x.1))
}

/// The grid rows: every pick of `prices`, every η of its set, both modes.
pub fn rows(cases: &[Case], prices: &[Prices]) -> Result<Vec<GridRow>, String> {
    let cs = grid_cases(cases)?;
    let sums = baseline_sums()?;
    let cycles = cs.iter().map(|c| run_of(c).0.cycles).sum();
    let mut out = Vec::new();
    for p in prices {
        for mode in Mode::ALL {
            for &eta in p.etas() {
                let parts = ledger(&cs, p, eta, mode);
                let e = sum(&parts);
                let baseline = sums
                    .iter()
                    .map(|(w, a)| GridBaseline {
                        workloads: w.clone(),
                        energy_j: *a,
                        ratio: (e.0 / a, e.1 / a),
                    })
                    .collect();
                out.push(GridRow {
                    set: p.name.clone(),
                    label: p.label(),
                    mode,
                    eta,
                    parts,
                    energy_j: e,
                    cycles,
                    baseline,
                });
            }
        }
    }
    Ok(out)
}

/// The tank profiles: every pick of `prices`, both modes (module docs).
pub fn tank(cases: &[Case], prices: &[Prices]) -> Result<Vec<TankProfile>, String> {
    let cs = grid_cases(cases)?;
    let cfgs: Vec<_> = cs.iter().map(|c| c.run.engine.array().config()).collect();
    let mut out = Vec::new();
    for p in prices {
        for mode in Mode::ALL {
            let eta = mid_eta(p);
            let e = sum(&ledger(&cs, p, eta, mode));
            out.push(apps_tank::profile(&cfgs, p, mode, GRID_HZ, eta, e)?);
        }
    }
    Ok(out)
}

/// App 1's markdown section: the ledger table per set, then the tank.
pub fn markdown(rows: &[GridRow], tank: &[TankProfile]) -> String {
    let mut s = format!(
        "## App 1: grid_phasor_monitor (#45)\n\nOne grid cycle = {} once each, priced by the ledger at every η of the set; Baseline A = the exact sum of the matching Baseline A rows (one sum per CRC-32 row). Ratio = the array's energy over Baseline A's. Harmonic detector: {HARMONIC_DETECTOR}.\n",
        GRID_KERNELS.join(" + ")
    );
    let mut set = String::new();
    for r in rows {
        if r.set != set {
            set.clone_from(&r.set);
            let _ = writeln!(
                s,
                "\n### {} ({})\n\n| Mode | η | {} | Grid cycle (nJ) | Baseline A | Baseline A (nJ) | Ratio | Harmonic detector |\n|---|---|---|---|---|---|---|---|---|---|",
                r.set,
                r.label,
                GRID_KERNELS.map(|k| format!("{k} (nJ)")).join(" | ")
            );
        }
        let parts: Vec<String> = r.parts.iter().map(|x| pair(x.1, 1e9, 3)).collect();
        for b in &r.baseline {
            let _ = writeln!(
                s,
                "| {} | {} | {} | {} | `{}` | {:.3} | {} | {HARMONIC_DETECTOR} |",
                r.mode.name(),
                r.eta,
                parts.join(" | "),
                pair(r.energy_j, 1e9, 3),
                b.workloads.join(" + "),
                b.energy_j * 1e9,
                pair(b.ratio, 1.0, 4)
            );
        }
    }
    let _ = writeln!(
        s,
        "\n### Continuous vs burst, one grid period at {GRID_HZ} Hz [I]\n\nAssumed: three kernels back to back on one tank, configuration load not priced [I]. Tank: one #18 reference bank per rail, {PHASES} rails (`recant_spice::bank::Design::new`, equal Q), trimmed for the burst's mean data load and ballast; stored energy, motional loss per cycle and the slowest harmonic's envelope τ from its steady state. Continuous = idle cycles × the banks' loss per cycle, a LOWER BOUND; burst = stored (drained, none recovered) + the {STARTUP_TAUS}-τ ring-up [I] cycles × the loss per cycle, an UPPER BOUND. Both bounds are of the banks' own loss; the rails' resistive loss in idle and ring-up cycles, the idle ballast and the array's idle energy are not priced in either. Both add the burst's ballast enables.\n"
    );
    apps_tank::table(&mut s, tank);
    s
}
