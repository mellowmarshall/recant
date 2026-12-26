//! Dual-rail S2LAL gate networks built from T-gates and single FETs
//! (Frank et al., arXiv:2009.00448, §III.B–F), as ngspice netlist text.
//!
//! A dual-rail signal ([`Rails`]) is one logic symbol's complementary pair
//! `(Ŝ, Š)`; a clock pair is `(φ̂_a, φ̌_a)`. A T-gate controlled by a pair
//! has its NMOS gate on the active-high rail and its PMOS gate on the
//! active-low rail, so it conducts while the pair is active (Fig. 3). Every
//! NMOS body is at ground and every PMOS body at `vdd` (§III.B). Each gate
//! has an *activation network* from the clock to the output (T-gates) and a
//! *hold-inactive network* from the output to the constant rail (single
//! FETs on the complementary rails), and no internal node ever floats
//! (§III.F).
//!
//! - [`Netlist::buffer`]: Fig. 4, 6 transistors.
//! - [`Netlist::and2`]: Fig. 8, 14 transistors.
//! - [`Netlist::or2`]: Fig. 9, 16 transistors.
//! - [`Netlist::enable`]: the output T-gates of the latching buffer (Fig. 5).
//! - [`Netlist::mux`]: `(S0 ∧ X) ∨ (S1 ∧ Y)` for the CSWAP, which the paper
//!   does not draw; see its notes for the construction (36 transistors).
//!
//! **2LAL** ([`Family::Lal2`], issue #269; see [`crate::lal2`]): the same
//! builders keep only the active-high side, take the control pairs of
//! [`Family::control`] (the other symbol's wire in place of `Š`), and add
//! the helper clamps ([`Netlist::idle`]): buffer 4, AND 9, OR 10, mux 22
//! transistors per output wire.
//!
//! With metering on, each device terminal connects through a 0 V source
//! `Vm<n><k>` (`k` = d, g, s, b), whose current is the current into the
//! device, so the power into every device can be summed for the energy
//! conservation check.

use crate::clocks;
use crate::devices::Pair;
use crate::lal2::{self, Family};

/// A dual-rail pair: active-high and active-low node names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rails {
    /// Active-high rail (`Ŝ`): high while active.
    pub hat: String,
    /// Active-low rail (`Š`): low while active.
    pub cup: String,
}

impl Rails {
    /// Symbol `l` of signal `s`: nodes `<s><l>h` and `<s><l>c`.
    pub fn of(s: &str, l: u8) -> Rails {
        Rails {
            hat: format!("{s}{l}h"),
            cup: format!("{s}{l}c"),
        }
    }

    /// The clock pair of phase `a`: `(φ̂_a, φ̌_a = φ̂_{a+4})`.
    pub fn clock(a: usize) -> Rails {
        Rails {
            hat: clocks::hat(a),
            cup: clocks::cup(a),
        }
    }

    /// The same nodes with the roles swapped: a T-gate on the result
    /// conducts while `self` is inactive.
    pub fn inactive(&self) -> Rails {
        Rails {
            hat: self.cup.clone(),
            cup: self.hat.clone(),
        }
    }
}

/// A netlist under construction.
#[derive(Debug, Clone)]
pub struct Netlist {
    pair: Pair,
    meter: bool,
    family: Family,
    text: String,
    devices: Vec<[String; 4]>,
}

/// The device terminal names of metering sources, in instance order.
pub const TERMINALS: [&str; 4] = ["d", "g", "s", "b"];

impl Netlist {
    /// An empty netlist of the devices `pair`; `meter` adds the 0 V
    /// terminal sources.
    pub fn new(pair: &Pair, meter: bool) -> Netlist {
        Netlist {
            pair: pair.clone(),
            meter,
            family: Family::S2lal,
            text: String::new(),
            devices: Vec::new(),
        }
    }

    /// The same (empty) netlist building cells of `family`.
    pub fn of_family(self, family: Family) -> Netlist {
        Netlist { family, ..self }
    }

    /// The family of the cells it builds.
    pub fn family(&self) -> Family {
        self.family
    }

    /// The netlist text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether the devices have metering sources.
    pub fn metered(&self) -> bool {
        self.meter
    }

    /// Number of transistors.
    pub fn transistors(&self) -> usize {
        self.devices.len()
    }

    /// Each device's terminal nodes `[d, g, s, b]`, in instance order (device
    /// `n` has metering sources `Vm<n>d` … `Vm<n>b`).
    pub fn devices(&self) -> &[[String; 4]] {
        &self.devices
    }

    fn device(&mut self, nmos: bool, d: &str, g: &str, s: &str) {
        let n = self.devices.len();
        let b = if nmos { "0" } else { "vdd" };
        let nodes = [d, g, s, b].map(String::from);
        let model = if nmos {
            &self.pair.nmos
        } else {
            &self.pair.pmos
        };
        let line = if self.meter {
            let m: Vec<String> = TERMINALS.iter().map(|k| format!("m{n}{k}")).collect();
            for (k, node) in TERMINALS.iter().zip(&nodes) {
                self.text += &format!("Vm{n}{k} {node} m{n}{k} 0\n");
            }
            model.instance(&n.to_string(), &m[0], &m[1], &m[2], &m[3])
        } else {
            model.instance(&n.to_string(), d, g, s, b)
        };
        self.text += &line;
        self.devices.push(nodes);
    }

    /// Rename the nodes of the devices from index `from` on by `map`
    /// (`None`: keep), e.g. a unit's rails to its own taps (issue #20).
    /// Only for netlists without metering sources (one line per device).
    pub fn retap(&mut self, from: usize, map: &dyn Fn(&str) -> Option<String>) {
        assert!(!self.meter, "retap needs an unmetered netlist");
        let mut out = String::with_capacity(self.text.len());
        let mut line_count = 0u64;
        for (k, line) in self.text.lines().enumerate() {
            line_count += 1;
            if k < from {
                out.push_str(line);
                out.push('\n');
                continue;
            }
            let mut words = line.split(' ');
            if let Some(inst) = words.next() {
                out.push_str(inst);
            }
            for dev in &mut self.devices[k] {
                let word = words.next().expect("retap device terminal");
                out.push(' ');
                if let Some(y) = map(word) {
                    out.push_str(&y);
                    *dev = y;
                } else {
                    out.push_str(word);
                    if dev.as_str() != word {
                        dev.clear();
                        dev.push_str(word);
                    }
                }
            }
            for rest in words {
                out.push(' ');
                out.push_str(rest);
            }
            out.push('\n');
        }
        self.text = out;
        recant_meter::charge(recant_meter::Unit::DeckScan, line_count);
    }

    /// An NMOS between `x` and `y`, gate `g`.
    pub fn nfet(&mut self, x: &str, g: &str, y: &str) {
        self.device(true, x, g, y);
    }

    /// A PMOS between `x` and `y`, gate `g`.
    pub fn pfet(&mut self, x: &str, g: &str, y: &str) {
        self.device(false, x, g, y);
    }

    /// A T-gate between `x` and `y` that conducts while `c` is active.
    pub fn tg(&mut self, x: &str, y: &str, c: &Rails) {
        self.nfet(x, &c.hat, y);
        self.pfet(x, &c.cup, y);
    }

    /// 2LAL only: the helper clamps of an output `q` of a stage on phase
    /// `a`, an NMOS on `č_{a−1}` ([`lal2::clamp`]) from `q` to ground and
    /// one from each internal node in `inner` to `q`, so that no node floats
    /// while both wires of every input rest at 0.
    pub fn idle(&mut self, a: usize, q: &str, inner: &[&str]) {
        if self.family.quad() {
            return;
        }
        let cl = lal2::clamp(a);
        for x in inner {
            self.nfet(x, &cl, q);
        }
        self.nfet(q, &cl, "0");
    }

    /// The unlatched static adiabatic buffer on phase `a` (Fig. 4): `Q̂ = φ̂`
    /// through a T-gate on `A`, else held at 0 by an NMOS on `Ǎ`; `Q̌ = φ̌`
    /// through a T-gate on `A`, else held at `vdd` by a PMOS on `Â`.
    pub fn buffer(&mut self, a_ph: usize, a: &Rails, q: &Rails) {
        self.buffer_with(&Rails::clock(a_ph), a_ph, a, q);
    }

    /// [`Netlist::buffer`] on the clock pair `clk` (the clock of phase
    /// `a_ph`, or a gated copy of it: issue #20's read port).
    pub fn buffer_with(&mut self, clk: &Rails, a_ph: usize, a: &Rails, q: &Rails) {
        self.tg(&clk.hat, &q.hat, a);
        self.nfet(&q.hat, &a.cup, "0");
        if self.family.quad() {
            self.pfet("vdd", &a.hat, &q.cup);
            self.tg(&q.cup, &clk.cup, a);
        }
        self.idle(a_ph, &q.hat, &[]);
    }

    /// The static AND (Fig. 8). Active-high side: `φ̂ –TG(A)– x –TG(B)– Q̂`,
    /// the internal node `x` tied to `Q̂` by an NMOS on `Ǎ`, and `Q̂` held at 0
    /// by NMOSes on `Ǎ` and `B̌` in parallel. Active-low side mirrored:
    /// PMOSes on `Â` and `B̂` from `vdd` to `Q̌`, `Q̌ –TG(B)– z –TG(A)– φ̌`, and
    /// `z` tied to `Q̌` by a PMOS on `Â`.
    pub fn and2(&mut self, a_ph: usize, a: &Rails, b: &Rails, q: &Rails) {
        let clk = Rails::clock(a_ph);
        let (x, z) = (format!("{}_x", q.hat), format!("{}_z", q.cup));
        self.tg(&clk.hat, &x, a);
        self.tg(&x, &q.hat, b);
        self.nfet(&x, &a.cup, &q.hat);
        self.nfet(&q.hat, &a.cup, "0");
        self.nfet(&q.hat, &b.cup, "0");
        self.idle(a_ph, &q.hat, &[&x]);
        if !self.family.quad() {
            return;
        }
        self.pfet("vdd", &a.hat, &q.cup);
        self.pfet("vdd", &b.hat, &q.cup);
        self.tg(&q.cup, &z, b);
        self.pfet(&q.cup, &a.hat, &z);
        self.tg(&z, &clk.cup, a);
    }

    /// The static OR (Fig. 9). Active-high side: T-gates on `A` and `B` in
    /// parallel from `φ̂` to `Q̂`; hold-inactive `Q̂ –[NMOS(Ǎ) ∥ TG(B)]– y
    /// –NMOS(B̌)– 0` (the T-gate keeps `y` from floating when both inputs are
    /// active). Active-low side mirrored: `vdd –PMOS(B̂)– w –[PMOS(Â) ∥
    /// TG(B)]– Q̌`, and T-gates on `A` and `B` from `Q̌` to `φ̌`.
    pub fn or2(&mut self, a_ph: usize, a: &Rails, b: &Rails, q: &Rails) {
        let clk = Rails::clock(a_ph);
        let (y, w) = (format!("{}_y", q.hat), format!("{}_w", q.cup));
        self.tg(&clk.hat, &q.hat, a);
        self.tg(&clk.hat, &q.hat, b);
        self.nfet(&q.hat, &a.cup, &y);
        self.tg(&q.hat, &y, b);
        self.nfet(&y, &b.cup, "0");
        self.idle(a_ph, &q.hat, &[&y]);
        if !self.family.quad() {
            return;
        }
        self.pfet("vdd", &b.hat, &w);
        self.pfet(&w, &a.hat, &q.cup);
        self.tg(&w, &q.cup, b);
        self.tg(&q.cup, &clk.cup, a);
        self.tg(&q.cup, &clk.cup, b);
    }

    /// The output T-gates of the latching buffer (Fig. 5): `q_int` to `q` on
    /// both rails (2LAL: the one wire), conducting while the enable clock
    /// pair `en` is active.
    pub fn enable(&mut self, en: &Rails, q_int: &Rails, q: &Rails) {
        self.tg(&q_int.hat, &q.hat, en);
        if self.family.quad() {
            self.tg(&q_int.cup, &q.cup, en);
        }
    }

    /// `Q = (S0 ∧ X) ∨ (S1 ∧ Y)` for select pairs `S0`, `S1` that are never
    /// active together (the two symbols of one quad-rail signal), in one
    /// level, as one gate with the paper's generalized activation and
    /// hold-inactive networks (§III.F). The paper gives no CSWAP circuit;
    /// this is the construction chosen for #88 (an open design point).
    ///
    /// Active-high side:
    /// - activation: `φ̂ –TG(S0)– p –TG(X)– Q̂` and `φ̂ –TG(S1)– r –TG(Y)– Q̂`;
    /// - tie-offs: `p` to `Q̂` by a T-gate conducting while `S0` is inactive,
    ///   `r` likewise on `S1` (as the AND ties its internal node to the
    ///   output, but with a full T-gate because here `Q̂` may be high through
    ///   the other branch while the node is tied to it);
    /// - hold-inactive: `Q̂ –[TG(S0 inactive) ∥ TG(X inactive)]– m
    ///   –[NMOS(Š1) ∥ NMOS(Y̌)]– 0`, the dual of the activation network,
    ///   with full T-gates where `m` may follow a high `Q̂` (as the OR does).
    ///
    /// `m` cannot float: it loses its path to 0 only while `S1 ∧ Y`, and its
    /// path to `Q̂` only while `S0 ∧ X`. No path joins `φ̂` and 0: each branch
    /// conducts only while its half of the hold network is off. The
    /// active-low side is the mirror (PMOSes on `Ŝ1`, `Ŷ` from `vdd`, and
    /// `φ̌`). 18 transistors per side.
    pub fn mux(&mut self, a_ph: usize, s0: &Rails, x: &Rails, s1: &Rails, y: &Rails, q: &Rails) {
        let clk = Rails::clock(a_ph);
        self.mux_side(&clk.hat, &q.hat, "0", true, [s0, x, s1, y]);
        let inner = ["p", "r", "m"].map(|k| format!("{}_{k}", q.hat));
        self.idle(a_ph, &q.hat, &inner.each_ref().map(String::as_str));
        if self.family.quad() {
            self.mux_side(&clk.cup, &q.cup, "vdd", false, [s0, x, s1, y]);
        }
    }

    fn mux_side(
        &mut self,
        clk: &str,
        q: &str,
        rail: &str,
        nmos: bool,
        [s0, x, s1, y]: [&Rails; 4],
    ) {
        let (p, r, m) = (format!("{q}_p"), format!("{q}_r"), format!("{q}_m"));
        self.tg(clk, &p, s0);
        self.tg(&p, q, x);
        self.tg(&p, q, &s0.inactive());
        self.tg(clk, &r, s1);
        self.tg(&r, q, y);
        self.tg(&r, q, &s1.inactive());
        self.tg(q, &m, &s0.inactive());
        self.tg(q, &m, &x.inactive());
        if nmos {
            self.nfet(&m, &s1.cup, rail);
            self.nfet(&m, &y.cup, rail);
        } else {
            self.pfet(rail, &s1.hat, &m);
            self.pfet(rail, &y.hat, &m);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::Device;

    fn pair() -> Pair {
        let d = |m: &str| Device {
            model: m.into(),
            l: 2e-8,
            nfin: 1,
        };
        Pair {
            nmos: d("nmos_lvt"),
            pmos: d("pmos_lvt"),
        }
    }

    #[test]
    fn transistor_counts_match_the_paper() {
        let (clk, a, b, q) = (1, Rails::of("a", 1), Rails::of("b", 1), Rails::of("q", 1));
        let count = |f: &dyn Fn(&mut Netlist)| {
            let mut n = Netlist::new(&pair(), false);
            f(&mut n);
            n.transistors()
        };
        assert_eq!(count(&|n| n.buffer(clk, &a, &q)), 6);
        assert_eq!(count(&|n| n.and2(clk, &a, &b, &q)), 14);
        assert_eq!(count(&|n| n.or2(clk, &a, &b, &q)), 16);
        assert_eq!(count(&|n| n.enable(&Rails::clock(0), &a, &q)), 4);
        let (s0, s1) = (Rails::of("c", 0), Rails::of("c", 1));
        assert_eq!(count(&|n| n.mux(clk, &s0, &a, &s1, &b, &q)), 36);
        // 2LAL: the active-high side and the helper clamps (ZF009: buffer
        // 4, AND 9, NAND/OR 10 per output wire)
        let count2 = |f: &dyn Fn(&mut Netlist)| {
            let mut n = Netlist::new(&pair(), false).of_family(Family::Lal2);
            f(&mut n);
            n.transistors()
        };
        let (a2, b2) = (Family::Lal2.control("a", 1), Family::Lal2.control("b", 1));
        assert_eq!(count2(&|n| n.buffer(clk, &a2, &q)), 4);
        assert_eq!(count2(&|n| n.and2(clk, &a2, &b2, &q)), 9);
        assert_eq!(count2(&|n| n.or2(clk, &a2, &b2, &q)), 10);
        assert_eq!(count2(&|n| n.enable(&Rails::clock(0), &a2, &q)), 2);
        let (t0, t1) = (Family::Lal2.control("c", 0), Family::Lal2.control("c", 1));
        assert_eq!(count2(&|n| n.mux(clk, &t0, &a2, &t1, &b2, &q)), 22);
    }

    #[test]
    fn lal2_buffer_text() {
        // ZF009's QAAmp, one output wire: pass T-gate (PMOS on the other
        // wire), clamp on the other wire, clamp on č_0
        let mut n = Netlist::new(&pair(), false).of_family(Family::Lal2);
        n.buffer(1, &Family::Lal2.control("a", 0), &Rails::of("q", 0));
        assert_eq!(
            n.text(),
            "N0 ph1 a0h q0h 0 nmos_lvt L=2e-8 nfin=1\n\
N1 ph1 a1h q0h vdd pmos_lvt L=2e-8 nfin=1\n\
N2 q0h a1h 0 0 nmos_lvt L=2e-8 nfin=1\n\
N3 q0h cl1 0 0 nmos_lvt L=2e-8 nfin=1\n"
        );
    }

    #[test]
    fn buffer_text() {
        let mut n = Netlist::new(&pair(), false);
        n.buffer(1, &Rails::of("a", 0), &Rails::of("q", 0));
        assert_eq!(
            n.text(),
            "N0 ph1 a0h q0h 0 nmos_lvt L=2e-8 nfin=1\n\
N1 ph1 a0c q0h vdd pmos_lvt L=2e-8 nfin=1\n\
N2 q0h a0c 0 0 nmos_lvt L=2e-8 nfin=1\n\
N3 vdd a0h q0c vdd pmos_lvt L=2e-8 nfin=1\n\
N4 q0c a0h ph5 0 nmos_lvt L=2e-8 nfin=1\n\
N5 q0c a0c ph5 vdd pmos_lvt L=2e-8 nfin=1\n"
        );
        let mut m = Netlist::new(&pair(), true);
        m.nfet("x", "g", "0");
        assert_eq!(
            m.text(),
            "Vm0d x m0d 0\nVm0g g m0g 0\nVm0s 0 m0s 0\nVm0b 0 m0b 0\n\
N0 m0d m0g m0s m0b nmos_lvt L=2e-8 nfin=1\n"
        );
        assert_eq!(m.devices()[0], ["x", "g", "0", "0"].map(String::from));
    }

    #[test]
    fn retap_renames_from_index_in_text_and_devices() {
        let mut n = Netlist::new(&pair(), false).of_family(Family::Lal2);
        n.buffer(1, &Family::Lal2.control("a", 0), &Rails::of("q", 0));
        n.retap(1, &|node| (node == "ph1").then(|| "ph1_t".into()));
        assert_eq!(
            n.text(),
            "N0 ph1 a0h q0h 0 nmos_lvt L=2e-8 nfin=1\n\
N1 ph1_t a1h q0h vdd pmos_lvt L=2e-8 nfin=1\n\
N2 q0h a1h 0 0 nmos_lvt L=2e-8 nfin=1\n\
N3 q0h cl1 0 0 nmos_lvt L=2e-8 nfin=1\n"
        );
        assert_eq!(n.devices()[0][0], "ph1");
        assert_eq!(n.devices()[1][0], "ph1_t");
    }
}
