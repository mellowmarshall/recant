//! The rail load per cycle of a recorded program run (issue #18, slice 3).
//!
//! **The trace.** One PISA-T step per clock cycle, each with the class
//! `recant profile` gives it (crates/recant-cli/src/profile.rs, Classes),
//! recorded from the emulator's own run of a real program (the bin
//! `recant-bank` and the cli test `bank` record it; `recant-bank --tsv`
//! reads the frozen copies of [`crate::bank_traces`]). A run shorter than
//! the simulation repeats (the kernel in a loop).
//!
//! **The mapping.** A Q2LAL stage that carries a value pulses exactly one
//! of its two output wires per cycle, so its clock load does not depend on
//! the bit it carries (crates/recant-spice/src/lal2.rs); what changes from
//! cycle to cycle is how many stages carry a value, that is which units the
//! step uses, under per-unit rail gating (a unit's rail tap is open while it
//! idles, its outputs resting at 0). The rail load of class `c` is
//! `K_c · C_ref` [I], with `K_c` the factor of the class's cost in
//! recant-energy's assumed class costs
//! (`crates/recant-energy/params/assumed.params`, every value [I]; its
//! memory and control factors are CMOS whole-instruction ratios, priced
//! there on the cmos base, read here as rail-load ratios) and `C_ref` the
//! reference design's rail load of one data step ([`crate::bank::C_REF`]).
//! Each end of a class's range gives one trace ([`End`]). Per-unit rail
//! gating is an architecture assumption of this model, not a design of
//! the chip, and the ballast must know the next step's class one cycle
//! early. A class whose cost is on the CMOS basis (`burn`: nothing
//! recovered) has no rail-load model and is refused; no trace has one (the
//! backend emits no `BURN`).
//!
//! **The stage.** The clock load of one carrying stage is its active output
//! wire (the next stage's gates, the T-gate's own capacitance, the in-cell
//! net and the routed wire, #17's buffer on the median net,
//! [`crate::wire_preset::total`]) plus its share of the phase rail's wire
//! ([`crate::lal2_wire::StageLoad::rail`]); its time constant is the
//! T-gate's highest on-resistance (the #94 LVT TT row) times that load. So
//! `C_ref` is [`Stage::count`] stages per phase.

use crate::bank::C_REF;
use crate::lal2_wire::{Quantile, WIRES_PER_SIGNAL};
use crate::lal2_wire_report::{CAPS, NETS, TAU};
use crate::s2lal::Cell;
use crate::wire::Rc;
use crate::wire_preset;
use recant_energy::Base;

/// One end of the class costs' ranges.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// Every class at its low end.
    Lo,
    /// Every class at its high end.
    Hi,
}

impl End {
    /// Both ends.
    pub const ALL: [End; 2] = [End::Lo, End::Hi];

    /// Label.
    pub fn name(self) -> &'static str {
        match self {
            End::Lo => "low",
            End::Hi => "high",
        }
    }
}

/// One carrying 2LAL stage's clock load.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stage {
    /// Capacitance, F.
    pub c: f64,
    /// `R_on c`, s.
    pub tau: f64,
    /// The gate capacitance of one stage's T-gate pair (the enable load of
    /// a ballast stage), F.
    pub c_gate: f64,
}

impl Stage {
    /// The stage of the module notes, from the repository's data files.
    pub fn of_data() -> Result<Stage, String> {
        let r = wire_preset::tau_row(TAU)?;
        let rows = crate::wire_nets::parse(NETS)?;
        let rc = Rc::asap7();
        let cell = Cell::Buffer;
        let q = Quantile::Median;
        let t = wire_preset::total(cell, q, &r, CAPS, &rows, &rc)?;
        let l = wire_preset::load(cell, q, &r, &rows, &rc)?;
        let per_wire = t.lal2 / (cell.outputs().len() * WIRES_PER_SIGNAL) as f64;
        let c = per_wire + l.rail.c;
        Ok(Stage {
            c,
            tau: r.num("r_on_max_ohm")? * c,
            c_gate: r.num("c_gates_f")?,
        })
    }

    /// Stages per phase in the reference load.
    pub fn count(&self) -> f64 {
        (C_REF / self.c).round()
    }
}

/// The class costs `K_c` at `end`, by class name, as rail-load ratios: every
/// step class (whatever base the energy model prices it on: each step is a
/// cycle of the adiabatic core, so it loads the rail) and the data classes
/// on the adiabatic (rev) basis; `burn` (erased, on the cmos basis) has no
/// rail-load model.
pub fn costs(end: End) -> Vec<(String, f64)> {
    recant_energy::assumed()
        .iter()
        .filter(|c| !(c.data && c.base == Base::Cmos))
        .map(|c| {
            let k = match end {
                End::Lo => c.k.lo,
                End::Hi => c.k.hi,
            };
            (c.class.clone(), k)
        })
        .collect()
}

/// The rail load of each cycle (F) for the recorded classes `steps`,
/// repeated to `cycles` cycles, at `end`, with `stage`'s quantized count.
pub fn loads(steps: &[&str], cycles: usize, end: End, stage: &Stage) -> Result<Vec<f64>, String> {
    if steps.is_empty() {
        return Err("an empty trace".into());
    }
    let k = costs(end);
    let unit = stage.count() * stage.c;
    steps
        .iter()
        .cycle()
        .take(cycles)
        .map(|s| {
            k.iter()
                .find(|(c, _)| c == s)
                .map(|(_, k)| (k * stage.count()).round() / stage.count() * unit)
                .ok_or(format!("no rail load for class {s}"))
        })
        .collect()
}

/// The worst-case trace at `end`: the cheapest and the dearest class in
/// turn, every cycle (a synthetic bound, not a program).
pub fn alternating(end: End) -> Vec<String> {
    let k = costs(end);
    let lo = k
        .iter()
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|c| c.0.clone());
    let hi = k
        .iter()
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|c| c.0.clone());
    vec![lo.unwrap_or_default(), hi.unwrap_or_default()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stage_from_the_data_files() {
        let s = Stage::of_data().expect("stage");
        // #17's buffer, median net: 1.911 fF per function over 2 wires, plus
        // the rail share (0.081 fF)
        assert!((s.c * 1e15 - (1.911 / 2.0 + 0.081)).abs() < 0.005, "{s:?}");
        assert!(s.tau > 5e-12 && s.tau < 2e-11, "{s:?}");
        assert!(s.count() > 15_000.0 && s.count() < 25_000.0);
    }

    #[test]
    fn loads_follow_the_classes() {
        let s = Stage::of_data().expect("stage");
        let steps = ["forward", "memory", "control", "uncompute"];
        let unit = s.count() * s.c;
        for end in End::ALL {
            let l = loads(&steps, 8, end, &s).expect("loads");
            assert_eq!(l.len(), 8);
            assert_eq!(l[0], l[4]); // the trace repeats
            let k = costs(end);
            for (load, step) in l.iter().zip(steps) {
                let kc = k.iter().find(|c| c.0 == step).expect("class").1;
                // whole stages
                assert!((load / unit - kc).abs() < 1.0 / s.count(), "{end:?} {step}");
                assert!((load / s.c - (load / s.c).round()).abs() < 1e-6);
            }
            let alt = alternating(end);
            assert_ne!(alt[0], alt[1]);
        }
        assert!(loads(&["nonsense"], 1, End::Lo, &s).is_err());
        assert!(
            loads(&["burn"], 1, End::Lo, &s).is_err(),
            "a CMOS-basis class"
        );
        assert!(loads(&[], 1, End::Lo, &s).is_err());
    }
}
