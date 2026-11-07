//! The glitch share (#22, #276). Each gate-level run of the flow runs
//! twice on the same post-route netlist, over the same cycles and bus
//! transactions: with the post-route SDF delays and with zero delays. In
//! the zero-delay run a net changes at most once per clock edge, so the
//! timed run's extra toggles, and the energy they cost, are glitches.
//! The figure, for every workload, is
//!
//! `glitch share = (E_sdf − E_zero) / E_sdf`,
//!
//! the part of the timed run's energy that the zero-delay run lacks, and
//! the same with the data-net toggles in place of the energy. For a full
//! run, `E` is the run's energy; for a sampled workload, the estimates
//! ([`crate::sample::estimate`]) of its timed and zero-delay windows,
//! resumed from the same checkpoints.

use crate::energy::Run;
use crate::suite;
use crate::summary::Summary;
use std::fmt::Write as _;

/// The glitch share of the energy: `(E_sdf − E_zero) / E_sdf`.
pub fn share(timed: &Run, zero: &Run) -> f64 {
    1.0 - zero.energy() / timed.energy()
}

/// The glitch share of the data-net toggles per period.
pub fn toggle_share(timed: &Run, zero: &Run) -> f64 {
    let per_period = |r: &Run| r.toggles.data_toggles as f64 / r.periods();
    1.0 - per_period(zero) / per_period(timed)
}

/// The check that the timed run toggled more than the zero-delay run
/// (`at` names the runs): otherwise its delays were not applied, or the
/// zero-delay run had delays.
pub fn failure(at: &str, timed: &Run, zero: &Run) -> Option<String> {
    let (t, z) = (timed.toggles.data_toggles, zero.toggles.data_toggles);
    (t <= z).then(|| {
        format!(
            "{at}: the SDF run toggled no more than the zero-delay run ({t} <= {z}): delays not applied?"
        )
    })
}

/// The glitch share of every workload with gate-level activity: full runs
/// as measured, sampled workloads from their windows; a validated
/// workload has both rows.
pub fn section(s: &mut String, all: &Summary) {
    for d in &all.designs {
        let mut rows: Vec<(usize, &str, &Run, &Run)> = Vec::new();
        for &(w, _) in &all.rtl {
            if let Some(wr) = d.runs.iter().find(|r| r.workload == w)
                && let (Some(t), Some(z)) = (wr.get("sdf"), wr.get("zero"))
            {
                rows.push((w, "measured", &t.run, &z.run));
            }
            if let Some(x) = d.sampled.iter().find(|x| x.workload == w)
                && let (Some(t), Some(z)) = (&x.estimate, &x.zero_estimate)
            {
                rows.push((w, "sampled", t, z));
            }
        }
        if rows.is_empty() {
            continue;
        }
        let _ = writeln!(
            s,
            "\n## Glitch share: {}\n\nGlitch share = (E_sdf − E_zero) / E_sdf: the part of the timed run's energy (or data-net toggles) that the zero-delay run of the same cycles lacks. Sampled: the stratum-weighted estimates of the timed and zero-delay windows (same checkpoints).\n\n| workload | figure | energy/run sdf (nJ) | zero (nJ) | glitch share, energy | α_CMOS sdf | zero | glitch share, toggles |\n|---|---|---|---|---|---|---|---|",
            d.gating.name()
        );
        for (w, figure, t, z) in rows {
            let _ = writeln!(
                s,
                "| {} | {figure} | {:.3} | {:.3} | {:.2} % | {:.5} | {:.5} | {:.2} % |",
                suite::NAMES[w],
                t.energy() * 1e9,
                z.energy() * 1e9,
                share(t, z) * 100.0,
                t.alpha(),
                z.alpha(),
                toggle_share(t, z) * 100.0
            );
        }
    }
}
