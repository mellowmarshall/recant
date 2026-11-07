//! The enable switches of a stopped 2LAL domain (issue #301): the
//! per-phase clock and helper enables that the deck of
//! [`crate::lal2_restart`] makes ideal. This module gives an **estimate**
//! (tagged [I] where it is used) of their gate energy per stop.
//!
//! **Sizing [I].** Each domain rail (8 clocks, one helper per gate phase)
//! joins its source through one T-gate. Its width in fins equals the
//! device terminals on the rail ([`rail_loads`]), so its conductance
//! matches that of the 1-fin devices it feeds.
//!
//! **Energy [I].** A CMOS driver at `Vdd` switches each enable off and on
//! once per stop, non-adiabatically: `C·V²` per gate per stop, for the
//! NMOS and the PMOS gate of every fin ([`gate_energy`]).
//!
//! **Not modelled:** the switch's series resistance (an added loss in every
//! clocked cycle), its off-state leakage while stopped, and the energy of
//! the control that sequences the enables.

use crate::devices::Pair;
use crate::lal2_chain::Chain;

/// The device terminals on each rail the units of `chain` draw from,
/// `(rail, count)`.
pub fn rail_loads(chain: &Chain, pair: &Pair) -> Vec<(String, usize)> {
    let b = chain.build(pair, None);
    let mut out: Vec<(String, usize)> = Vec::new();
    for (unit, src, _) in &b.taps {
        let tap = format!("{}_{unit}", &src[..src.len() - chain.domain.len()]);
        let n: usize = b
            .netlist
            .devices()
            .iter()
            .map(|d| d[..3].iter().filter(|x| **x == tap).count())
            .sum();
        match out.iter_mut().find(|r| r.0 == *src) {
            Some(r) => r.1 += n,
            None => out.push((src.clone(), n)),
        }
    }
    out.sort();
    out
}

/// The gate energy of switching every enable of `chain`'s rails off and on
/// once, joules: `2 · fins · c_fin · vdd²` per rail, with `c_fin` the gate
/// capacitance of one fin (farads).
pub fn gate_energy(chain: &Chain, pair: &Pair, c_fin: f64, vdd: f64) -> f64 {
    let fins: usize = rail_loads(chain, pair).iter().map(|r| r.1).sum();
    2.0 * fins as f64 * c_fin * vdd * vdd
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clocks::Timing;
    use crate::devices::Device;
    use crate::lal2_restart::Plan;

    #[test]
    fn every_rail_terminal_is_counted() {
        let d = |m: &str| Device {
            model: m.into(),
            l: 2e-8,
            nfin: 1,
        };
        let pair = Pair {
            nmos: d("nmos_sram"),
            pmos: d("pmos_sram"),
        };
        let c = Plan::CHOSEN.chain(&Timing::new(0.6, 100e-9));
        let r = rail_loads(&c, &pair);
        // per stage: the two gates' T-gates on their clocks (2 wires × 2
        // devices × 2 gates) and the two enables' gates (2 × 2 × 2) = 16;
        // the helper clamps, one per gate wire = 4; 8 stages
        let n = |p: &str| {
            r.iter()
                .filter(|x| x.0.starts_with(p))
                .map(|x| x.1)
                .sum::<usize>()
        };
        assert_eq!((n("ph"), n("cl")), (128, 32));
        // φ3 per chain: stage 3's forward gate (4), stage 1's reverse gate
        // (4), stage 4's forward enable (2) and its reverse enable's PMOS (2)
        let ph: Vec<usize> = r
            .iter()
            .filter(|x| x.0.starts_with("ph"))
            .map(|x| x.1)
            .collect();
        assert_eq!(ph, [8, 16, 16, 24, 24, 16, 16, 8]);
        assert!(r.iter().all(|x| x.0.ends_with('d')));
        let e = gate_energy(&c, &pair, 1e-16, 0.5);
        assert!((e - 2.0 * 160.0 * 1e-16 * 0.25).abs() < 1e-24);
    }
}
