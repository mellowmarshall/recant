//! The S2LAL quad-rail cell library, slice 1 (issue #88): Frank's static
//! 2-level adiabatic logic (Frank, Brocato, Tierney, Missert, Hsia,
//! "Reversible Computing with Fast, Fully Static, Fully Adiabatic CMOS",
//! arXiv:2009.00448, v0.6) on the calibrated ASAP7 cards.
//!
//! # Design note (from the paper)
//!
//! - **Levels and encoding (§III.A, Figs. 1–2).** Two levels, 0 and
//!   `Vdd ≳ 2|Vt|`. Each logic symbol `L` of a signal `S` is a complementary
//!   pair `S^L = (Ŝ^L, Š^L)`: `Ŝ` pulses high and `Š` pulses low while `L` is
//!   represented. A binary signal has two pairs (`L` = 0, 1): quad-rail. At
//!   most one symbol is active at a time; with none active the signal is
//!   inactive (null): `Ŝ = 0`, `Š = Vdd`, every rail static.
//! - **Clocking (§III.A, Fig. 2).** 8 ticks per cycle; `φ̂_i` rises in tick
//!   `i`, falls in tick `i + 4`, so `φ̌_i = φ̂_{i+4}` and 8 sources suffice
//!   (see [`crate::clocks`]).
//! - **T-gates (§III.B, Fig. 3).** A control pair drives the NMOS gate
//!   (active-high rail) and the PMOS gate (active-low rail). Bodies are
//!   fixed, NMOS at GND, PMOS at `Vdd`, never at a channel terminal.
//! - **Buffer (§III.C, Fig. 4).** 6 transistors: each output rail is tied to
//!   its clock rail through a T-gate on `A` or to its constant rail by a
//!   single FET on the complementary input rail. The clock pulse is active
//!   for 3 ticks; with its transitions it spans 5 ticks, through which the
//!   input must be stable, so the input may change only while the clock is
//!   inactive (`φ = (0, Vdd)`): switching then only reconnects the output
//!   between two references at the same level. The output is valid 1 tick
//!   after the input (1 tick latency per logic level).
//! - **Inverter (§III.F, eq. 3).** `NOT(A^1) = BUFFER(A^0)`: the buffer with
//!   the two symbols' outputs exchanged.
//! - **AND, OR (§III.F, Figs. 8–9).** 14 and 16 transistors per output pair,
//!   generalized activation (T-gate) and hold-inactive (single FET) networks,
//!   internal nodes tied so that none ever floats. For a quad-rail cell the
//!   other symbol comes from De Morgan (eqs. 4–5): `AND^1 = AND(A^1, B^1)`,
//!   `AND^0 = OR(A^0, B^0)`; `OR^1 = OR(A^1, B^1)`, `OR^0 = AND(A^0, B^0)`.
//! - **Latch (§III.D, Fig. 5).** The buffer clocked on `φ_i` with a T-gate
//!   on each output rail enabled by `φ_j`, `j ∈ {i−1, i−2, i−3}` (latching);
//!   `j ∈ {i+1, i+2, i+3}` gives the decomputing form. Alone the latched
//!   output would float after `φ_j` turns off; the paper keeps it static
//!   with a reverse stage (§III.E, Figs. 6–7): forward stage `F_i` activated
//!   on `φ_i`, enabled on `φ_{i−1}`; reverse stage `R_i` activated on
//!   `φ_{i+2}` (reconstructing `S_i` from `S_{i+1}`), enabled on `φ_{i+3}`
//!   while `F_i`'s enable turns off. `S_i` rises in tick `i`, stays valid for
//!   ticks `i+1 … i+5` and falls in tick `i + 6` (Fig. 7).
//! - **Reset/hold rules (§II.C).** No FET turns on across a voltage
//!   difference and none turns off while carrying current; every node is
//!   always tied to a reference through on devices (fully static).
//! - **Timing (§II.C, eq. 1).** One transition per tick of duration
//!   `τ_tr ≤ τ̄_tr`; dissipation per transition `E = ξ C V² RC / τ_tr`.
//!
//! # Choices made here (the paper leaves them open)
//!
//! - **CSWAP / Fredkin.** Not drawn in the paper. Built in one level (one
//!   tick, clocked on `φ_a`) as `C' = BUFFER(C)` and, for each symbol `L`,
//!   `A'^L = (C^0 ∧ A^L) ∨ (C^1 ∧ B^L)`, `B'^L = (C^0 ∧ B^L) ∨ (C^1 ∧ A^L)`,
//!   each a single two-branch gate ([`crate::s2lal_gates::Netlist::mux`]):
//!   12 + 4 × 36 = 156 transistors.
//! - **Latch test structure.** The latch is measured as the Fig. 6 pair:
//!   `F_1` (activation `φ_1`, enable `φ_0`) and `R_1` (activation `φ_3`,
//!   enable `φ_4`) on one output `S_1`. `F_1`'s input `S_0` and `R_1`'s input
//!   `S_2` (the same symbol, two ticks later) are adiabatic drivers, so the
//!   energy is that of two latching buffers.
//! - **Devices.** Every FET is a 1-fin device of the flavor's INVx1 models
//!   at the INVx1 gate length (as the #86 T-gates).

use crate::clocks::Timing;
use crate::s2lal_gates::{Netlist, Rails};

/// The activation phase of the cells (and of the latch's forward stage).
pub const ACT: usize = 1;

/// A quad-rail cell of the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cell {
    /// `Q = A`.
    Buffer,
    /// `Q = ¬A` (the buffer with its output symbols exchanged).
    Inverter,
    /// `Q = A ∧ B`.
    And,
    /// `Q = A ∨ B`.
    Or,
    /// `Q = A`, latched: the forward/reverse pair (see the module notes).
    Latch,
    /// Fredkin gate: `(C, A, B) → (C, C ? B : A, C ? A : B)`.
    Cswap,
}

/// One input driver: signal name, the phase of the cell it feeds, and which
/// logical input it carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Input {
    /// Signal name (rails `<name><L>h`, `<name><L>c`).
    pub name: &'static str,
    /// Activation phase of the stage it feeds.
    pub phase: usize,
    /// Index of the logical input it carries.
    pub value: usize,
}

impl Cell {
    /// Every cell.
    pub const ALL: [Cell; 6] = [
        Cell::Buffer,
        Cell::Inverter,
        Cell::And,
        Cell::Or,
        Cell::Latch,
        Cell::Cswap,
    ];

    /// Short name.
    pub fn name(self) -> &'static str {
        match self {
            Cell::Buffer => "buffer",
            Cell::Inverter => "inverter",
            Cell::And => "and",
            Cell::Or => "or",
            Cell::Latch => "latch",
            Cell::Cswap => "cswap",
        }
    }

    /// Number of logical inputs.
    pub fn arity(self) -> usize {
        match self {
            Cell::Buffer | Cell::Inverter | Cell::Latch => 1,
            Cell::And | Cell::Or => 2,
            Cell::Cswap => 3,
        }
    }

    /// The input drivers.
    pub fn inputs(self) -> Vec<Input> {
        let i = |name, phase, value| Input { name, phase, value };
        match self {
            Cell::Buffer | Cell::Inverter => vec![i("a", ACT, 0)],
            Cell::Latch => vec![i("a", ACT, 0), i("r", ACT + 2, 0)],
            Cell::And | Cell::Or => vec![i("a", ACT, 0), i("b", ACT, 1)],
            Cell::Cswap => vec![i("c", ACT, 0), i("a", ACT, 1), i("b", ACT, 2)],
        }
    }

    /// Output signal names, in [`Cell::eval`] order.
    pub fn outputs(self) -> &'static [&'static str] {
        match self {
            Cell::Cswap => &["co", "ao", "bo"],
            _ => &["q"],
        }
    }

    /// The logic function.
    pub fn eval(self, x: &[bool]) -> Vec<bool> {
        match self {
            Cell::Buffer | Cell::Latch => vec![x[0]],
            Cell::Inverter => vec![!x[0]],
            Cell::And => vec![x[0] && x[1]],
            Cell::Or => vec![x[0] || x[1]],
            Cell::Cswap => {
                let (c, a, b) = (x[0], x[1], x[2]);
                vec![c, if c { b } else { a }, if c { a } else { b }]
            }
        }
    }

    /// Times within a cycle (from its start, seconds) at which every output
    /// must be valid, and at which every output must be inactive, for the
    /// clocks `t`: the centre of the activation clock's high plateau and of
    /// its low plateau.
    pub fn samples(self, t: &Timing) -> (Vec<f64>, Vec<f64>) {
        let p = t.peak(ACT);
        let plateau = |k: f64| k * t.tick() + t.ramp + 0.5 * t.flat;
        match self {
            // F drives S_1 at the φ_1 peak; in tick 6 only R can hold it (F's
            // enable φ_0 turned off in tick 4, φ_1 fell in tick 5); in tick 7,
            // after φ_3 has fallen and before φ_0 rises, only R can have
            // pulled it back to 0 (a floating S_1 would still be high)
            Cell::Latch => (vec![p, plateau(6.0)], vec![plateau(7.0)]),
            _ => (vec![p], vec![p + 4.0 * t.tick()]),
        }
    }

    /// The activation phases of the cell's stages (the phases whose 2LAL
    /// helper clamps it uses).
    pub fn stages(self) -> &'static [usize] {
        match self {
            Cell::Latch => &[ACT, ACT + 2],
            _ => &[ACT],
        }
    }

    /// Add the cell to `n`, in `n`'s family ([`Netlist::family`]): input
    /// controls from [`crate::lal2::Family::control`], outputs named by
    /// [`Rails::of`].
    pub fn build(self, n: &mut Netlist) {
        let fam = n.family();
        let c = |s: &str, l: u8| fam.control(s, l);
        let r = Rails::of;
        match self {
            Cell::Buffer => {
                for l in 0..2 {
                    n.buffer(ACT, &c("a", l), &r("q", l));
                }
            }
            Cell::Inverter => {
                for l in 0..2 {
                    n.buffer(ACT, &c("a", 1 - l), &r("q", l));
                }
            }
            Cell::And => {
                n.and2(ACT, &c("a", 1), &c("b", 1), &r("q", 1));
                n.or2(ACT, &c("a", 0), &c("b", 0), &r("q", 0));
            }
            Cell::Or => {
                n.or2(ACT, &c("a", 1), &c("b", 1), &r("q", 1));
                n.and2(ACT, &c("a", 0), &c("b", 0), &r("q", 0));
            }
            Cell::Latch => {
                for l in 0..2 {
                    let (fi, ri) = (r("f", l), r("rv", l));
                    n.buffer(ACT, &c("a", l), &fi);
                    n.enable(&Rails::clock(ACT - 1), &fi, &r("q", l));
                    n.buffer(ACT + 2, &c("r", l), &ri);
                    n.enable(&Rails::clock(ACT + 3), &ri, &r("q", l));
                }
            }
            Cell::Cswap => {
                let (c0, c1) = (c("c", 0), c("c", 1));
                for l in 0..2 {
                    n.buffer(ACT, &c("c", l), &r("co", l));
                    n.mux(ACT, &c0, &c("a", l), &c1, &c("b", l), &r("ao", l));
                    n.mux(ACT, &c0, &c("b", l), &c1, &c("a", l), &r("bo", l));
                }
            }
        }
    }
}

/// One cycle's inputs: a value per logical input, or `None` for a null
/// cycle (no symbol of any input active).
pub type Inputs = Option<Vec<bool>>;

/// The input pattern of a run, one entry per cycle: every combination in
/// order, each followed by a null cycle if `null`.
pub fn pattern(cell: Cell, null: bool) -> Vec<Inputs> {
    combinations(cell.arity())
        .into_iter()
        .flat_map(|x| {
            let mut v = vec![Some(x)];
            if null {
                v.push(None);
            }
            v
        })
        .collect()
}

/// Whether symbol `l` of logical input `value` is active in a cycle.
pub fn input_active(x: &Inputs, value: usize, l: u8) -> bool {
    x.as_ref().is_some_and(|v| v[value] == (l == 1))
}

impl Cell {
    /// The output values of a cycle (`None` for every output if null).
    pub fn outputs_of(self, x: &Inputs) -> Vec<Option<bool>> {
        match x {
            Some(v) => self.eval(v).into_iter().map(Some).collect(),
            None => vec![None; self.outputs().len()],
        }
    }
}

/// Every input combination of `arity` inputs, input 0 the most significant.
pub fn combinations(arity: usize) -> Vec<Vec<bool>> {
    (0..1usize << arity)
        .map(|k| (0..arity).map(|i| k >> (arity - 1 - i) & 1 == 1).collect())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::{Device, Pair};
    use crate::lal2::Family;

    fn netlist(cell: Cell) -> Netlist {
        let d = |m: &str| Device {
            model: m.into(),
            l: 2e-8,
            nfin: 1,
        };
        let mut n = Netlist::new(
            &Pair {
                nmos: d("nmos_slvt"),
                pmos: d("pmos_slvt"),
            },
            false,
        );
        cell.build(&mut n);
        n
    }

    #[test]
    fn cell_sizes() {
        let sizes: Vec<usize> = Cell::ALL
            .iter()
            .map(|&c| netlist(c).transistors())
            .collect();
        assert_eq!(sizes, [12, 12, 30, 30, 40, 156]);
        let lal2: Vec<usize> = Cell::ALL
            .iter()
            .map(|&c| {
                let mut n = Netlist::new(&n_pair(), false).of_family(Family::Lal2);
                c.build(&mut n);
                n.transistors()
            })
            .collect();
        assert_eq!(lal2, [8, 8, 19, 19, 24, 96]);
    }

    fn n_pair() -> Pair {
        let d = |m: &str| Device {
            model: m.into(),
            l: 2e-8,
            nfin: 1,
        };
        Pair {
            nmos: d("nmos_slvt"),
            pmos: d("pmos_slvt"),
        }
    }

    #[test]
    fn patterns() {
        assert_eq!(
            pattern(Cell::Buffer, false),
            [Some(vec![false]), Some(vec![true])]
        );
        let p = pattern(Cell::And, true);
        assert_eq!(p.len(), 8);
        assert_eq!(p[1], None);
        assert!(input_active(&p[6], 0, 1) && !input_active(&p[6], 0, 0));
        assert!(!input_active(&None, 0, 0) && !input_active(&None, 0, 1));
        assert_eq!(Cell::Cswap.outputs_of(&None), [None, None, None]);
        assert_eq!(Cell::Or.outputs_of(&p[2]), [Some(true)]);
    }

    #[test]
    fn truth_tables() {
        assert_eq!(
            combinations(2),
            [[false, false], [false, true], [true, false], [true, true]]
        );
        let and: Vec<bool> = combinations(2)
            .iter()
            .map(|x| Cell::And.eval(x)[0])
            .collect();
        assert_eq!(and, [false, false, false, true]);
        assert_eq!(Cell::Cswap.eval(&[true, true, false]), [true, false, true]);
        assert_eq!(
            Cell::Cswap.eval(&[false, true, false]),
            [false, true, false]
        );
        assert_eq!(Cell::Inverter.eval(&[true]), [false]);
    }

    #[test]
    fn inverter_swaps_symbols_and_latch_uses_four_phases() {
        let inv = netlist(Cell::Inverter);
        assert!(inv.text().contains("N0 ph1 a1h q0h 0 "));
        let latch = netlist(Cell::Latch);
        for ph in ["ph0", "ph1", "ph3", "ph4", "ph5", "ph7"] {
            assert!(latch.text().contains(&format!(" {ph} ")), "{ph}");
        }
        assert!(!latch.text().contains(" ph2 ") && !latch.text().contains(" ph6 "));
    }
}
