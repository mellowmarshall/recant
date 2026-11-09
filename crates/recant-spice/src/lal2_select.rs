//! The one-hot select stage of issue #419 ([`Op::Select`]): a register
//! file's shared bit line, one arm per row.
//!
//! **Why not #20's gated clocks.** #20's row ([`crate::lal2_rf`]) reads by
//! a read stage whose clocks are ideal gated copies of `φ1`/`φ3`, one pair
//! per row. On a bit line shared by the rows of an array, an unselected
//! row whose ring node `S_0` is 1 would join the bit line to its own
//! resting clock rail through its read T-gate, fighting the selected row
//! that drives the line: the selection has to sit in the arm. This is a
//! design choice [I], not a cell of the paper.
//!
//! **The arm** (one wire `L`, active-high side, as the AND of
//! [`Netlist::and2`]): `φ –TG(s¹)– p –TG(x^L)– q`, the select gate on the
//! clock side so that an unselected arm loads the clock with one T-gate;
//! `p` tied to `q` by an NMOS on `š` (as the AND ties its internal node);
//! `q` held at 0 by `NMOS(s¹)–h–NMOS(x̌^L)` (only the selected arm may hold
//! the line: a pull-down per unselected arm would short the selected
//! one); the helper clamps on `p` and `h`.
//!
//! **The rest hold.** While no arm is selected nothing drives the line,
//! and the arms' T-gates, switched by their rows' ring nodes, inject their
//! channel charge into it: in the first runs (1a, 10 MHz TT) a floating
//! bit line rose to 11% of `Vdd` in every cycle without a read, beyond the
//! tracking tolerance. So the stage takes one more input, `rest` (the
//! port reads no row this cycle: the complement of its read enable, a
//! port-level signal), and holds each wire at 0 by an NMOS on `rest¹`.
//!
//! Every arm runs on the plain clock of its phase, which pulses every
//! cycle: the unselected arms' clock load is measured, not left out.

use crate::lal2_chain::{Op, control};
use crate::s2lal_gates::{Netlist, Rails};

impl Op {
    /// The value of the function on `x`, `None` for a select with no arm
    /// selected (or arms selected that disagree, or an arm selected while
    /// `rest` holds the line).
    pub fn value(self, x: &[bool]) -> Option<bool> {
        match self {
            Op::Select(r) => {
                if x[2 * r] {
                    return None;
                }
                let mut v = None;
                for k in 0..r {
                    if x[2 * k] {
                        if v.is_some_and(|y| y != x[2 * k + 1]) {
                            return None;
                        }
                        v = Some(x[2 * k + 1]);
                    }
                }
                v
            }
            _ => Some(self.eval(x)),
        }
    }
}

/// Add output wire `l` of a select gate on phase `ph` reading the arms
/// `ins` (`[s_0, x_0, …]`) to `n`, driving `q`.
pub fn build(n: &mut Netlist, ph: usize, ins: &[String], l: u8, q: &Rails) {
    let clk = Rails::clock(ph);
    let mut inner = Vec::new();
    let (arms, rest) = ins.split_at(ins.len() - 1);
    n.nfet(&q.hat, &control(&rest[0], 1).hat, "0");
    for (r, arm) in arms.chunks(2).enumerate() {
        let (s, x) = (control(&arm[0], 1), control(&arm[1], l));
        let (p, h) = (format!("{}_p{r}", q.hat), format!("{}_h{r}", q.hat));
        n.tg(&clk.hat, &p, &s);
        n.tg(&p, &q.hat, &x);
        n.nfet(&p, &s.cup, &q.hat);
        n.nfet(&q.hat, &s.hat, &h);
        n.nfet(&h, &x.cup, "0");
        inner.extend([p, h]);
    }
    let inner: Vec<&str> = inner.iter().map(String::as_str).collect();
    n.idle(ph, &q.hat, &inner);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::{Device, Pair};
    use crate::lal2::Family;

    #[test]
    fn select_values_and_devices() {
        let s = Op::Select(3);
        assert_eq!(s.arity(), 7);
        let v = |x: [bool; 7]| s.value(&x);
        assert_eq!(
            v([false, true, true, false, false, true, false]),
            Some(false)
        );
        assert_eq!(v([false, true, true, false, false, true, true]), None);
        assert_eq!(v([false, false, false, false, false, false, true]), None);
        assert_eq!(v([true, true, true, false, false, false, false]), None);
        assert_eq!(v([true, true, true, true, false, false, false]), Some(true));
        assert!(!s.eval(&[false; 7]));
        assert_eq!(Op::And.value(&[true, true]), Some(true));
        let d = |m: &str| Device {
            model: m.into(),
            l: 2e-8,
            nfin: 1,
        };
        let pair = Pair {
            nmos: d("nmos_sram"),
            pmos: d("pmos_sram"),
        };
        let mut n = Netlist::new(&pair, false).of_family(Family::Lal2);
        let ins: Vec<String> = ["s0", "x0", "s1", "x1", "z"].map(String::from).to_vec();
        let q = Rails {
            hat: "q1h".into(),
            cup: String::new(),
        };
        build(&mut n, 1, &ins, 1, &q);
        // the rest hold; per arm 2 T-gates, the tie, the hold pair and 2
        // clamps; the clamp on q
        assert_eq!(n.transistors(), 1 + 2 * (4 + 1 + 2 + 2) + 1);
        let text = n.text();
        assert!(text.contains(" q1h z1h 0 "), "{text}");
        assert!(
            text.lines()
                .any(|d| d.contains("ph1") && d.contains("q1h_p0"))
        );
        assert!(!text.lines().any(|d| d.contains("ph1") && d.contains("x0")));
    }
}
