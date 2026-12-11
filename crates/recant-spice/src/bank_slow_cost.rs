//! The slow loop's energy (issue #370, item 4; the loop:
//! [`crate::bank_slow`]): its parts as parameters, the research note's
//! table on #295 as the defaults ([`COST`], all [I]: 28–65 nm figures
//! scaled to 7 nm by judgment), the kT floor of one update's estimate
//! beside them, and η with the loop's energy in place of #18's controller.
//!
//! **The kT floor.** A sampled or charge-domain estimate of harmonic `k`
//! to a standard deviation `σ` costs at least `2 kT ⟨v²⟩ / σ²` (each
//! sample costs `C v²` and carries `kT/C` of noise; `⟨v²⟩` the mean square
//! of the node, [`V2`]; 300 K). The loop needs `σ` at half the harmonic's
//! #18 margin once per update, so per cycle the floor is that over `M`.

use crate::bank::{C_REF, Design};
use crate::bank_cosim_run::Eta;
use crate::bank_lock::{AMP_MARGIN, SUSTAINER};
use crate::bank_slow::{DC_COMP_AREA, STROBES, Slow, StrobeMode};

/// Boltzmann's constant times 300 K, J.
pub const KT: f64 = 1.380_649e-23 * 300.0;

/// The node's mean square for the floor, V²: AC and DC coupled (the note).
pub const V2: (f64, f64) = (0.10, 0.22);

/// The loop's energies, each a (low, high) range, J.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cost {
    /// One comparison (a StrongARM decision; the note's 8–20 fJ for 8
    /// comparisons every 4th cycle).
    pub comparison: (f64, f64),
    /// The counters per cycle (10 quadratures and the mean, 1–2 bit flips
    /// each at 1–2 fJ per clocked bit).
    pub counters: (f64, f64),
    /// One drive step (the DAC registers, 10 × 8 bits).
    pub step: (f64, f64),
    /// Cycles per strobe of the comparators (the note: every 4th).
    pub every: usize,
}

/// The note's table.
pub const COST: Cost = Cost {
    comparison: (4e-15, 10e-15),
    counters: (15e-15, 30e-15),
    step: (80e-15, 160e-15),
    every: 1,
};

/// Measured BSIM-CMG antipodal track/hold front-end energy per strobed cycle
/// of one phase, J (`e_gate`: switch gate drive, `e_sample`: rail sampling +
/// hold-capacitor charge-sharing dissipation across all [`STROBES`] branches).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FrontEndCost {
    /// Switch gate-drive energy per strobed cycle of one phase, J.
    pub e_gate: f64,
    /// Rail sampling + hold-capacitor dissipation per strobed cycle of one phase, J.
    pub e_sample: f64,
}

impl FrontEndCost {
    /// Total front-end energy per strobed cycle (`e_gate + e_sample`), J.
    pub fn per_strobed_cycle(&self) -> f64 {
        self.e_gate + self.e_sample
    }
}

impl Cost {
    /// The loop `s`'s energy per cycle of one phase under `SingleEnded` strobing, J (low, high).
    pub fn per_cycle(&self, s: &Slow) -> (f64, f64) {
        self.per_cycle_mode(s, StrobeMode::SingleEnded)
    }

    /// The loop `s`'s energy per cycle of one phase under `mode`, J (low, high).
    ///
    /// [`StrobeMode::SingleEnded`] runs `STROBES` (`8`) comparator shots per
    /// strobed cycle; [`StrobeMode::Antipodal`] adds `1` dedicated DC comparator
    /// sized at [`DC_COMP_AREA`] (`2×` unit StrongARM area -> `STROBES + 2 = 10`
    /// unit-shot equivalents, `+25%` comparator energy). Models StrongARM
    /// comparator energy only; does not charge half-cycle track/hold switches,
    /// hold-capacitor `kT/C` noise, or differential reference generation.
    pub fn per_cycle_mode(&self, s: &Slow, mode: StrobeMode) -> (f64, f64) {
        let shots = match mode {
            StrobeMode::SingleEnded => STROBES,
            StrobeMode::Antipodal => STROBES + DC_COMP_AREA,
        };
        let f =
            |c: f64, n: f64, st: f64| shots as f64 * c / self.every as f64 + n + st / s.m as f64;
        (
            f(self.comparison.0, self.counters.0, self.step.0),
            f(self.comparison.1, self.counters.1, self.step.1),
        )
    }

    /// The loop `s`'s total energy per cycle of one phase under `mode` plus
    /// measured T/H front-end energy `fe` (charged every `self.every` cycles),
    /// J (low, high). Equals [`Cost::per_cycle_mode`] when `fe` is zero.
    pub fn per_cycle_frontend(&self, s: &Slow, mode: StrobeMode, fe: FrontEndCost) -> (f64, f64) {
        let (lo, hi) = self.per_cycle_mode(s, mode);
        let add = fe.per_strobed_cycle() / self.every as f64;
        (lo + add, hi + add)
    }
}

/// The kT floor of one update's estimate of each harmonic (bank order), J
/// per update (low, high ⟨v²⟩).
pub fn floor(d: &Design) -> Vec<(usize, f64, f64)> {
    d.bank
        .harmonics()
        .map(|k| {
            let sigma = 0.5 * AMP_MARGIN * d.target(k).abs();
            let e = |v2: f64| 2.0 * KT * v2 / (sigma * sigma);
            (k, e(V2.0), e(V2.1))
        })
        .collect()
}

/// η of the open-loop account `open` (eight phases, #18's controller every
/// [`SUSTAINER`] interval on each) with each phase's controller replaced by
/// a loop spending `per_cycle` J per cycle.
pub fn eta(d: &Design, open: &Eta, per_cycle: f64) -> [f64; 2] {
    let ct_v2 = (d.c0() + C_REF) * d.pick.vdd * d.pick.vdd;
    let old = SUSTAINER.controller_per_cycle(d.res.len());
    open.eta.map(|e| e - (per_cycle - old) / ct_v2)
}

/// #142's loss per operation, `E_cell + (1 − η) D` (J; `kept` the energy
/// the block keeps and `delivered` the clock energy it takes per
/// operation, `eta` at the driver's two efficiencies). #142's gain over
/// CMOS is `G = E_CMOS / loss`: at the same η, a block that keeps and
/// takes more energy per operation has the lower G.
pub fn loss_per_op(kept: f64, delivered: f64, eta: [f64; 2]) -> [f64; 2] {
    eta.map(|e| kept + (1.0 - e) * delivered)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank::{Load, PICKS, QModel};
    use crate::bank_slow::SLOW;

    fn design() -> Design {
        let data = Load {
            c: C_REF,
            tau: 1e-11,
        };
        let none = Load { c: 0.0, tau: 1e-11 };
        Design::new(PICKS[0], (data, none), QModel::Equal)
    }

    #[test]
    fn the_defaults_are_the_notes_table() {
        // 8 comparisons every 4th cycle: the note's 8–20 fJ
        let every4 = Cost { every: 4, ..COST };
        let (lo, hi) = every4.per_cycle(&Slow { m: 32, ..SLOW });
        let (step_lo, step_hi) = (80e-15 / 32.0, 160e-15 / 32.0);
        assert!((lo - (8e-15 + 15e-15 + step_lo)).abs() < 1e-24, "{lo}");
        assert!((hi - (20e-15 + 30e-15 + step_hi)).abs() < 1e-24, "{hi}");
    }

    #[test]
    fn the_floor_is_the_notes_for_the_ninth() {
        // the note: 0.29–0.63 pJ per one-cycle estimate of the 9th
        let d = design();
        let f = floor(&d);
        let (k, lo, hi) = f[4];
        assert_eq!(k, 9);
        assert!(lo > 0.25e-12 && hi < 0.7e-12, "{lo:e} {hi:e}");
        // and the 1st's about 0.1 fJ
        assert!(f[0].1 < 0.2e-15, "{:e}", f[0].1);
    }

    #[test]
    fn the_loss_per_operation_is_142s() {
        let l = loss_per_op(0.2e-15, 10e-15, [0.98, 0.99]);
        assert!((l[0] - 0.4e-15).abs() < 1e-27 && (l[1] - 0.3e-15).abs() < 1e-27);
    }

    #[test]
    fn eta_trades_the_controller_for_the_loop() {
        let d = design();
        let open = Eta {
            res: 0.0,
            delivered: 1.0,
            recovered: 0.0,
            eta: [0.98, 0.99],
            per_delivered: [0.0, 0.0],
        };
        let ct_v2 = (d.c0() + C_REF) * d.pick.vdd * d.pick.vdd;
        let old = SUSTAINER.controller_per_cycle(d.res.len());
        let e = eta(&d, &open, old + 0.01 * ct_v2);
        assert!((e[0] - 0.97).abs() < 1e-12 && (e[1] - 0.98).abs() < 1e-12);
    }

    #[test]
    fn antipodal_mode_adds_dc_comparator_area_energy_per_strobed_cycle() {
        let s = Slow { m: 32, ..SLOW };
        assert_eq!(
            COST.per_cycle(&s),
            COST.per_cycle_mode(&s, StrobeMode::SingleEnded)
        );
        let (se_lo, se_hi) = COST.per_cycle_mode(&s, StrobeMode::SingleEnded);
        let (ap_lo, ap_hi) = COST.per_cycle_mode(&s, StrobeMode::Antipodal);
        assert!((ap_lo - se_lo - DC_COMP_AREA as f64 * COST.comparison.0).abs() < 1e-24);
        assert!((ap_hi - se_hi - DC_COMP_AREA as f64 * COST.comparison.1).abs() < 1e-24);
        assert_eq!(
            COST.per_cycle_frontend(&s, StrobeMode::Antipodal, FrontEndCost::default()),
            (ap_lo, ap_hi)
        );
        let fe = FrontEndCost {
            e_gate: 3.5e-15,
            e_sample: 19.6e-15,
        };
        let every4 = Cost { every: 4, ..COST };
        let (b0, b1) = every4.per_cycle_mode(&s, StrobeMode::Antipodal);
        let (f0, f1) = every4.per_cycle_frontend(&s, StrobeMode::Antipodal, fe);
        assert!((f0 - b0 - fe.per_strobed_cycle() / 4.0).abs() < 1e-24);
        assert!((f1 - b1 - fe.per_strobed_cycle() / 4.0).abs() < 1e-24);
    }
}
