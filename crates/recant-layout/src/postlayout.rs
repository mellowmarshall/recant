//! The extracted cell against its schematic on the 2LAL bench
//! ([`recant_spice::s2lal_bench`], fan-out of the buffer load, trapezoidal
//! clocks), at the picks of [`recant_spice::lal2_prefix::PICKS`]: 1 MHz
//! SRAM 0.60 V and the fast point 100 MHz LVT 0.65 V.
//!
//! Three runs of one bench deck, differing only in the cell's netlist:
//! - **schematic**: the `lal2.rs` devices, no parasitics;
//! - **extracted**: the layout's devices (from LVS) and the extracted
//!   capacitors, ground and coupling ([`crate::extract`]), with or without
//!   the nets' resistance ([`crate::resist`]);
//! - **lumped**: the schematic plus each net's extracted total as one
//!   capacitor to ground.
//!
//! **The match** ([`verdict`]): the extracted cell must be functional and
//! track its clocks by the bench's own checks ([`Outcome::functional`],
//! [`Outcome::tracks`]); its dissipated energy per operation must be within
//! [`ENERGY_TOL`] of the schematic with its extracted capacitance (the
//! lumped run: what remains is how the capacitance splits into coupling
//! and ground); and the energy all sources delivered (which grows with
//! every capacitor the clocks charge) must land on the lumped run's, within
//! [`LUMP_TOL`] of the lumped-minus-schematic step. A netlist that lost its
//! parasitics lands on the schematic instead. The ratio to the bare
//! schematic is the parasitics' cost, reported, not bounded.

use std::collections::BTreeMap;
use std::path::Path;

use recant_spice::clocks::Timing;
use recant_spice::lal2::Family;
use recant_spice::lal2_prefix::Pick;
use recant_spice::s2lal::Cell;
use recant_spice::s2lal_bench::{self, Outcome};
use recant_spice::s2lal_sweep::Bench;

use crate::extract::{self, Parasitics};

/// Largest relative difference of the extracted cell's dissipated energy
/// per operation from the lumped run's.
pub const ENERGY_TOL: f64 = 0.25;

/// Largest distance of the extracted run's delivered energy from the
/// lumped run's, as a fraction of the lumped run's step over the
/// schematic's.
pub const LUMP_TOL: f64 = 0.25;

/// The three runs at one pick.
#[derive(Debug, Clone)]
pub struct Runs {
    /// No parasitics.
    pub schematic: Outcome,
    /// The extracted netlist.
    pub extracted: Outcome,
    /// The schematic with each net's extracted total to ground.
    pub lumped: Outcome,
}

/// Energy every source delivered over the window (clocks, data drivers,
/// helper clamps, supply).
pub fn delivered(o: &Outcome) -> f64 {
    o.clocks().delivered + o.data.delivered + o.clamps.delivered + o.supply.delivered
}

/// The match of `runs` (see the module notes): `Ok` with the energy ratio
/// extracted / bare schematic, or why not.
pub fn verdict(runs: &Runs) -> Result<f64, String> {
    let (s, e, l) = (&runs.schematic, &runs.extracted, &runs.lumped);
    if !e.functional() || !e.tracks() {
        return Err(format!(
            "extracted cell fails the bench checks: swing error {:.4}, track {:?}",
            e.swing_error, e.track
        ));
    }
    let to_lumped = e.per_op() / l.per_op();
    if (to_lumped - 1.0).abs() > ENERGY_TOL {
        return Err(format!(
            "energy per op {to_lumped:.3}x the lumped run's (tolerance {ENERGY_TOL})"
        ));
    }
    let (ds, de, dl) = (delivered(s), delivered(e), delivered(l));
    let step = (dl - ds).abs();
    if step <= 0.0 || (de - dl).abs() > LUMP_TOL * step {
        return Err(format!(
            "delivered energy {de:.4e} J is not at the lumped run's {dl:.4e} J \
             (schematic {ds:.4e} J, tolerance {LUMP_TOL} of the step)"
        ));
    }
    Ok(e.per_op() / s.per_op())
}

/// The lumped netlist: the schematic's text plus one capacitor per net.
pub fn lumped(schematic: &str, p: &Parasitics) -> String {
    let mut s = schematic.to_string();
    for (k, (n, c)) in p.total().iter().enumerate() {
        s += &format!("Clump{k} {} 0 {c:e}\n", extract::node(n));
    }
    s
}

/// Run `cell` at `pick`: its `extracted` netlist (nets named as the
/// schematic's; [`extract::netlist`], or [`crate::resist::netlist`] with
/// R) with parasitics `p`, against the schematic.
pub fn run(
    tools_dir: &Path,
    cell: Cell,
    pick: &Pick,
    extracted: String,
    p: &Parasitics,
) -> Result<Runs, String> {
    let bench = Bench::load(tools_dir, pick.flavor)?.of_family(Family::Lal2);
    let t = Timing::new(pick.vdd, pick.ramp);
    let deck = s2lal_bench::deck(&bench.setup, cell, &t, false, false);
    let cell_text = deck.netlist.text().to_string();
    let with = |text: String| {
        let mut d = deck.clone();
        d.text = d.text.replace(&cell_text, &text);
        s2lal_bench::run_deck(bench.tools(), &bench.setup, cell, &t, &d)
    };
    Ok(Runs {
        schematic: s2lal_bench::run_deck(bench.tools(), &bench.setup, cell, &t, &deck)?,
        extracted: with(extracted)?,
        lumped: with(lumped(&cell_text, p))?,
    })
}

/// Each net's extracted total, femtofarads, for reports.
pub fn totals_ff(p: &Parasitics) -> BTreeMap<String, f64> {
    p.total().into_iter().map(|(n, c)| (n, c * 1e15)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use recant_spice::energy::Flow;

    fn outcome(net: f64, delivered: f64) -> Outcome {
        Outcome {
            ops: 1,
            phases: vec![Flow {
                delivered,
                returned: delivered - net,
            }],
            data: Flow::default(),
            supply: Flow::default(),
            clamps: Flow::default(),
            swing_error: 0.0,
            worst: String::new(),
            track: None,
            devices: None,
            loads: 0.0,
            transistors: 8,
            points: 1,
        }
    }

    #[test]
    fn verdicts() {
        let runs = |e: Outcome| Runs {
            schematic: outcome(1.0, 10.0),
            extracted: e,
            lumped: outcome(1.1, 12.0),
        };
        assert!(verdict(&runs(outcome(1.1, 11.9))).is_ok());
        // parasitics lost: the extracted run lands on the schematic
        assert!(verdict(&runs(outcome(1.0, 10.0))).is_err());
        // energy off the lumped run's by more than the tolerance
        assert!(verdict(&runs(outcome(1.5, 12.0))).is_err());
        assert!((verdict(&runs(outcome(1.2, 12.1))).expect("match") - 1.2).abs() < 1e-12);
        let mut bad = outcome(1.1, 12.0);
        bad.swing_error = 1.0;
        assert!(verdict(&runs(bad)).is_err());
        let p = Parasitics {
            ground: [("q0h".to_string(), 1e-16)].into(),
            coupling: [(("q0h".to_string(), "x".to_string()), 2e-17)].into(),
        };
        assert_eq!(
            lumped("N0\n", &p),
            "N0\nClump0 q0h 0 1.2e-16\nClump1 x 0 2e-17\n"
        );
    }
}
