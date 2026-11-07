//! The second logic family of #15 (issue #269): 2LAL in its 2-wire form,
//! built by the same cell builders, bench, checks and energy harness as
//! S2LAL, selected by [`Family`].
//!
//! # Sources
//!
//! - **2LAL.** V. Anantharam, M. He, K. Natarajan, H. Xie, M. P. Frank,
//!   "Driving fully-adiabatic logic circuits using custom high-Q MEMS
//!   resonators", Proc. ESA/VLSI 2004, Las Vegas, pp. 5–11: the T-gate
//!   shift register Frank renamed 2-Level Adiabatic Logic. Each stage is a
//!   T-gate pair passing a trapezoidal clock to the output; AND is two
//!   T-gates in series, OR two in parallel; there is no inversion and no
//!   hold device, so outputs float between pulses (E. P. DeBenedictis,
//!   "Enhancements to Adiabatic Logic for Quantum Computer Control
//!   Electronics", Zettaflops report ZF002 v1.03, 2020, §"Baseline 2LAL").
//! - **S2LAL** (the static form): M. P. Frank et al., "Reversible Computing
//!   with Fast, Fully Static, Fully Adiabatic CMOS", ICRC 2020
//!   (arXiv:2009.00448); see [`crate::s2lal`].
//! - **The 2-wire form used here (Q2LAL).** E. P. DeBenedictis, "Quiet
//!   2-Level Adiabatic Logic", Zettaflops report ZF009, 2021-04-09 (its
//!   ref. [1]: "Inversion for S2LAL", ZF004). A signal is **two wires**, both
//!   resting at 0; a positive pulse on one wire sends 1, on the other 0
//!   (dual rail, no electrically complemented rail). It uses S2LAL's 8-phase
//!   clocks and data timing. The circuits are S2LAL's with every active-low
//!   input (`Ǎ^L`) replaced by the *other* symbol's wire (`Â^{1−L}`), which
//!   is at the complementary level whenever the gate must conduct or hold,
//!   and only the active-high side kept. Between pulses both wires are at 0,
//!   so each output (and internal node) gets one more clamp, an NMOS to
//!   ground gated by a data-independent helper `č_{a−1}`, high while the
//!   stage's outputs must rest ("Waveform č_k is the electrical inverse of
//!   D̂_k", ZF009 Fig. 4c–d; generated once per phase from four clocks and
//!   shared by up to about 10 gates). Inversion is a wire swap.
//!
//! # Choices made here
//!
//! - **The boosted-nFET question.** #2 §4.3 names the alternative "2-wire
//!   dual-rail with nFET-only pass gates and boosted control clocks"
//!   (`V_ctrl ≥ V_dd + V_th`). In Q2LAL the pass gate's PMOS is gated by
//!   the other symbol's wire: it is the device that lifts the NMOS-passed
//!   level from `V − V_th` to the full rail, the job #2 gives to boosted
//!   gate drive. An NMOS-only pass gate needs its gate above the level it
//!   passes; in a pipeline of identical stages that gate is the previous
//!   stage's output, itself a passed clock, so the levels do not close
//!   (ZF002 §"nFET-only stages": deleting a stage's PMOSes shifts its levels
//!   down by `V_N,on − V_N,off` and needs full T-gate stages around it, or
//!   back-biased FD-SOI devices, to restore them; ASAP7 FinFETs have no
//!   back gate). So the 2LAL family here keeps the PMOS ([`BOOST`]); the
//!   test suite removes it to show the swing loss it prevents.
//! - **Null cycles.** A Q2LAL signal always carries a value (constant load);
//!   with both wires at 0 every pass PMOS would conduct. The 2LAL benches
//!   apply every input combination with no null cycles ([`Family::has_null`]).
//! - **Cells.** The six S2LAL cells carry over ([`crate::s2lal::Cell`]):
//!   inverter = buffer with its output wires swapped; AND and OR from
//!   S2LAL's Figs. 8 and 9 (= ZF009 Fig. 5b–c); the latch is the Fig. 6
//!   forward/reverse pair (ZF009's `qLatch`: the buffer plus Frank's enable
//!   T-gates, whose controls are clock pairs); the CSWAP is the slice-1 mux
//!   construction transformed the same way (ZF002 Fig. 7 draws a 2LAL
//!   Fredkin gate; the 2-wire form needs no second circuit copy).
//! - **The helper `č`** is an ideal source per activation phase ([`clamp`]),
//!   its energy metered with the clocks ([`crate::s2lal_bench::Outcome`]).

use crate::clocks::{TICKS, Timing};
use crate::s2lal_gates::Rails;

/// The role of the device that the 2LAL pass gate needs beyond its NMOS:
/// the PMOS gated by the other symbol's wire (see the module notes).
pub const BOOST: &str = "pass PMOS on the other wire";

/// The logic family of a netlist or bench.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Family {
    /// Quad-rail static S2LAL (issue #88).
    #[default]
    S2lal,
    /// 2-wire 2LAL (Q2LAL form; see the module notes).
    Lal2,
}

impl Family {
    /// Both families.
    pub const ALL: [Family; 2] = [Family::S2lal, Family::Lal2];

    /// Short name.
    pub fn name(self) -> &'static str {
        match self {
            Family::S2lal => "S2LAL",
            Family::Lal2 => "2LAL",
        }
    }

    /// The gate-control pair of symbol `l` of signal `s`: in S2LAL its
    /// complementary pair `(Ŝ^l, Š^l)`; in 2LAL the symbol's wire and the
    /// other symbol's wire `(Ŝ^l, Ŝ^{1−l})`.
    pub fn control(self, s: &str, l: u8) -> Rails {
        match self {
            Family::S2lal => Rails::of(s, l),
            Family::Lal2 => Rails {
                hat: format!("{s}{l}h"),
                cup: format!("{s}{}h", 1 - l),
            },
        }
    }

    /// The wires of symbol `l` of signal `s` and whether each is
    /// active-high.
    pub fn wires(self, s: &str, l: u8) -> Vec<(String, bool)> {
        let r = Rails::of(s, l);
        match self {
            Family::S2lal => vec![(r.hat, true), (r.cup, false)],
            Family::Lal2 => vec![(r.hat, true)],
        }
    }

    /// Whether a signal can be null (no symbol active).
    pub fn has_null(self) -> bool {
        self == Family::S2lal
    }

    /// Whether the netlists keep S2LAL's active-low side.
    pub fn quad(self) -> bool {
        self == Family::S2lal
    }
}

/// The node of the 2LAL helper `č_{a−1}` of the stages activated on phase
/// `a`.
pub fn clamp(a: usize) -> String {
    format!("cl{}", a % TICKS)
}

/// The helper `č_{a−1}` at time `x` (volts) of a run of `cycles` cycles
/// with clocks `wave(i, t)`: `Vdd` minus the input pulse of a stage on
/// phase `a` that is active in every cycle (so it is high from the end of
/// the input's fall in tick `a + 5` to the start of its rise in tick
/// `a + 7`, with the same ramps), periodic from one cycle before the run.
pub fn clamp_at(
    t: &Timing,
    a: usize,
    cycles: usize,
    x: f64,
    wave: &dyn Fn(usize, f64) -> f64,
) -> f64 {
    let c = t.cycle();
    t.vdd - t.data_with(a, &vec![true; cycles + 1], x + c, &|i, y| wave(i, y - c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controls_and_wires() {
        let r = Family::Lal2.control("a", 0);
        assert_eq!((r.hat.as_str(), r.cup.as_str()), ("a0h", "a1h"));
        assert_eq!(Family::S2lal.control("a", 1).cup, "a1c");
        assert_eq!(Family::Lal2.wires("q", 1), [("q1h".to_string(), true)]);
        assert_eq!(Family::S2lal.wires("q", 0).len(), 2);
        assert!(!Family::Lal2.has_null() && Family::S2lal.quad());
        assert_eq!(clamp(9), "cl1");
    }

    #[test]
    fn clamp_rests_between_input_pulses() {
        let t = Timing::new(0.7, 100e-12);
        let tick = t.tick();
        let w = |i: usize, x: f64| t.hat_at(i, x);
        let at = |k: f64| clamp_at(&t, 1, 3, k * tick, &w);
        // stage on φ_1: input valid ticks 1..5, falls in 6, rises in 8 (= 0)
        for k in [1.5, 3.0, 5.9, 8.9, 13.5] {
            assert!(at(k).abs() < 1e-12, "low at {k}");
        }
        for k in [6.9, 7.5, 14.9, 15.5] {
            assert!((at(k) - 0.7).abs() < 1e-12, "high at {k}");
        }
        // periodic at the start: high in tick 7 of cycle −1, falling in tick 0
        assert!((at(-0.5) - 0.7).abs() < 1e-12 && (at(0.4) - 0.35).abs() < 1e-12);
    }
}
