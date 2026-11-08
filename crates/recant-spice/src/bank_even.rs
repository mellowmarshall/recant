//! The even harmonics a real block puts on its rail, and the knobs that
//! hold them (issue #383, item 1; the finding: #370).
//!
//! **Where they come from.** The bank drives the mean and the odd
//! harmonics only, so the even content on a rail is the block's own even
//! current through the rail's impedance at `kω` (`k` = 2, 4, 6):
//! `V_k = −R I_k / Y(kω)` ([`voltage`], [`rail_y`]; `R` the block copies on
//! the rail, `I_k` one copy's current drawn from the rail). A load whose
//! current is `C(V) dV/dt` with `C` the same at `V` and at `Vdd − V` draws
//! no even current: the rail's half-wave symmetry `V(θ + π) = Vdd − V(θ)`
//! makes its current half-wave antisymmetric. A 2LAL T-gate's NMOS draws
//! from `φ̂_p` and its PMOS from `φ̌_p = φ̂_{p+4}`; each sees the rail on one
//! side of `Vdd/2` only (its channel conducts below `Vdd − V_th`, or above
//! `V_th`), so each rail's current breaks the symmetry. Mirror loads (one
//! to ground, one to `Vdd`) cancel ([`paired`]).
//!
//! **The knobs.**
//! - [`Knob::Traps`]: one BVD resonator per even harmonic on each rail,
//!   not driven ([`trap`]): at `kω` its motional branch is `R_m`, which
//!   shorts the even current. Its static and motional capacitances load
//!   the rail at the odd harmonics ([`trap_cost`]).
//! - [`Knob::Paired`]: half the block copies start four phases later (half
//!   a cycle), so each rail carries copies of its own current and of the
//!   rail four phases away, time-shifted by half a cycle ([`paired`]). At
//!   an even harmonic half a cycle is a whole number of periods, so their
//!   even currents add in phase; they cancel as far as the NMOS and PMOS
//!   halves mirror each other.
//! - [`Knob::Balanced`]: #370's data-balanced cells (measured).

use crate::bank::{Cx, Design, Load, Resonator};
use crate::bank_cosim::{BlockCycle, Split};
use crate::harmonic::Even;

/// The even harmonics held.
pub const EVENS: [usize; 3] = Even::K;

/// A knob for the even harmonics.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Knob {
    /// No knob: #370's block.
    None,
    /// Undriven BVD resonators at 2ω, 4ω and 6ω on each rail, each of
    /// motional capacitance `cm`, F.
    Traps(f64),
    /// Half the copies four phases later.
    Paired,
    /// #370's data-balanced cells.
    Balanced,
}

/// The undriven BVD resonator at harmonic `k` of `d`'s pick with motional
/// capacitance `cm`: the bank's own static-to-motional ratio (its 1st
/// harmonic's) and Q model.
pub fn trap(d: &Design, k: usize, cm: f64) -> Resonator {
    let w = d.w(k);
    let lm = 1.0 / (w * w * cm);
    let r = d.res[0].c0 / d.res[0].cm;
    Resonator {
        k,
        c0: r * cm,
        cm,
        lm,
        rm: (lm / cm).sqrt() / d.qm.q(k, d.pick.f),
    }
}

/// The admittance of resonator `t` (static and motional) at `w`.
pub fn trap_y(t: &Resonator, w: f64) -> Cx {
    Cx::new(0.0, w * t.c0) + Cx::new(1.0, 0.0) / t.z(w)
}

/// The rail's admittance at harmonic `k`: the bank, the R–C rest, the
/// block copies at their equivalent capacitance (stage time `tau`), and
/// the traps `traps`.
pub fn rail_y(d: &Design, s: &Split, tau: f64, traps: &[Resonator], k: usize) -> Cx {
    let blk = Load {
        c: s.replicas as f64 * s.c_block,
        tau,
    };
    let w = d.w(k);
    traps
        .iter()
        .fold(d.node_y(w, (s.rest, blk)), |y, t| y + trap_y(t, w))
}

/// The rail voltage phasor from `replicas` copies each drawing `i` from a
/// rail of admittance `y`.
pub fn voltage(y: Cx, replicas: usize, i: Cx) -> Cx {
    Cx::default() - i.scale(replicas as f64) / y
}

/// The even content of the phasors `v` (V; harmonics 2, 4, 6) as a fraction
/// of `vdd`, in the rail's own reference.
pub fn even_of(v: [Cx; 3], vdd: f64) -> Even {
    Even {
        amp: v.map(|x| x.abs() / vdd),
        phase: v.map(Cx::arg),
    }
}

/// The largest even component of `e` and their sum, fractions.
pub fn size(e: &Even) -> (f64, f64) {
    (
        e.amp.iter().copied().fold(0.0, f64::max),
        e.amp.iter().sum(),
    )
}

/// Half the copies four phases later: per rail `p` and cycle, the mean of
/// rail `p`'s current and rail `p + 4`'s, each in its own rail's
/// reference (the later copies' current on rail `p` is the first copies'
/// on rail `p + 4`, half a cycle later). `rails`: per phase, per cycle.
pub fn paired(rails: &[Vec<BlockCycle>]) -> Vec<Vec<BlockCycle>> {
    let n = rails.len();
    (0..n)
        .map(|p| {
            let q = (p + n / 2) % n;
            rails[p]
                .iter()
                .zip(&rails[q])
                .map(|(a, b)| BlockCycle {
                    i: a.i
                        .iter()
                        .zip(&b.i)
                        .map(|(x, y)| (*x + *y).scale(0.5))
                        .collect(),
                    delivered: 0.5 * (a.delivered + b.delivered),
                    recovered: 0.5 * (a.recovered + b.recovered),
                })
                .collect()
        })
        .collect()
}

/// The three traps of motional capacitance `cm` on `d`.
pub fn traps(d: &Design, cm: f64) -> Vec<Resonator> {
    EVENS.iter().map(|&k| trap(d, k, cm)).collect()
}

/// What traps `ts` cost on a rail of `d` carrying the target wave and the
/// even currents `i_even` (all copies, A; the voltages left `v_even`): the
/// capacitance they add at the fundamental (static plus the motional
/// branch below its resonance, F), and their motional loss per cycle, J
/// (the odd harmonics of the target through each motional branch, and the
/// even currents each takes).
pub fn trap_cost(d: &Design, ts: &[Resonator], v_even: [Cx; 3]) -> (f64, f64) {
    let w1 = d.w(1);
    let c = ts
        .iter()
        .map(|t| t.c0 + (Cx::new(1.0, 0.0) / t.z(w1)).im / w1)
        .sum();
    let mut p = 0.0;
    for t in ts {
        for k in d.bank.harmonics() {
            let i = d.target(k) / t.z(d.w(k));
            p += 0.5 * t.rm * i.abs() * i.abs();
        }
        for (n, &k) in EVENS.iter().enumerate() {
            let i = v_even[n] / t.z(d.w(k));
            p += 0.5 * t.rm * i.abs() * i.abs();
        }
    }
    (c, p / d.pick.f)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank::{C_REF, PICKS, QModel};
    use std::f64::consts::PI;

    fn design() -> Design {
        let data = Load {
            c: C_REF,
            tau: 1e-11,
        };
        let none = Load { c: 0.0, tau: 1e-11 };
        Design::new(PICKS[0], (data, none), QModel::Equal)
    }

    #[test]
    fn a_trap_is_its_motional_resistance_at_its_harmonic() {
        let d = design();
        let t = trap(&d, 4, 1e-13);
        let w = 2.0 * PI * d.pick.f * 4.0;
        let z = t.z(w);
        assert!((z.re - t.rm).abs() < 1e-9 * t.rm);
        assert!(z.im.abs() < 1e-6 * t.rm, "{z:?}");
        // R_m = 1/(ω C_m Q), by hand
        let q = d.qm.q(4, d.pick.f);
        assert!((t.rm * w * 1e-13 * q - 1.0).abs() < 1e-9);
        // below its resonance (at ω) the motional branch is a capacitance
        // C_m / (1 − 1/16)
        let y = Cx::new(1.0, 0.0) / t.z(d.w(1));
        let c = y.im / d.w(1);
        assert!(
            (c / (1e-13 / (1.0 - 1.0 / 16.0)) - 1.0).abs() < 1e-3,
            "{c:e}"
        );
    }

    #[test]
    fn traps_cut_the_even_voltage_by_their_share_of_the_admittance() {
        let d = design();
        let s = Split {
            c_block: 1e-15,
            replicas: 10,
            rest: Load {
                c: C_REF - 1e-14,
                tau: 1e-11,
            },
        };
        let i = Cx::new(1e-6, -2e-6);
        let ts = traps(&d, 2e-13);
        for (n, &k) in EVENS.iter().enumerate() {
            let (y0, y1) = (rail_y(&d, &s, 1e-11, &[], k), rail_y(&d, &s, 1e-11, &ts, k));
            // without traps: no resonator is near an even harmonic, and
            // the node is capacitive there
            assert!(y0.im > 10.0 * y0.re.abs(), "k={k}: {y0:?}");
            // with them: 10 copies' current through the trap's R_m in
            // parallel with the node, by hand
            let zt = Cx::new(1.0, 0.0) / (Cx::new(1.0, 0.0) / ts[n].z(d.w(k)) + y0);
            let v = voltage(y1, 10, i);
            let want = Cx::default() - i.scale(10.0) * zt;
            assert!(
                (v - want).abs() < 0.02 * want.abs(),
                "k={k}: {v:?} {want:?}"
            );
            assert!(v.abs() < 0.1 * voltage(y0, 10, i).abs());
        }
    }

    #[test]
    fn pairing_cancels_mirror_currents_and_keeps_shared_ones() {
        // rail 1's even current is the negative of rail 5's (mirror
        // loads): the pairs cancel it; rail 2's equals rail 6's: kept
        let cyc = |x: f64| BlockCycle {
            i: (0..10).map(|k| Cx::new(x * k as f64, 0.5)).collect(),
            delivered: 1.0,
            recovered: x,
        };
        let mut rails: Vec<Vec<BlockCycle>> = (0..8).map(|_| vec![cyc(0.0)]).collect();
        rails[1] = vec![cyc(2.0)];
        rails[5] = vec![cyc(-2.0)];
        rails[2] = vec![cyc(3.0)];
        rails[6] = vec![cyc(3.0)];
        let p = paired(&rails);
        assert_eq!(p[1][0].i[2], Cx::new(0.0, 0.5));
        assert_eq!(p[5][0].i[4], Cx::new(0.0, 0.5));
        assert_eq!(p[2][0].i[2], Cx::new(6.0, 0.5));
        assert_eq!(p[6][0].i[6], Cx::new(18.0, 0.5));
        assert_eq!(p[1][0].recovered, 0.0);
    }

    #[test]
    fn the_even_content_reads_back_as_the_wave() {
        let v = [Cx::polar(7e-3, 1.0), Cx::polar(4e-3, -2.0), Cx::default()];
        let e = even_of(v, 0.7);
        for th in [0.0, 0.3, 2.0] {
            let want: f64 = v
                .iter()
                .zip(EVENS)
                .map(|(x, k)| (*x * Cx::polar(1.0, k as f64 * th)).re)
                .sum::<f64>()
                / 0.7;
            assert!((e.value(th) - want).abs() < 1e-15);
        }
        let (max, sum) = size(&e);
        assert!((max - 1e-2).abs() < 1e-15 && (sum - 11e-3 / 0.7).abs() < 1e-15);
    }
}
