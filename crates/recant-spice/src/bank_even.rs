//! The even harmonics a real block puts on its rail, and the knobs that
//! hold them (issue #383, item 1; the finding: #370).
//!
//! **Where they come from.** The bank drives the mean and the odd
//! harmonics only, so the even content on a rail is the block's own even
//! current through the rail's impedance at `kω` (`k` = 2, 4, 6):
//! `V_k = −R I_k / Y(kω)` ([`voltage`], [`rail_y`]; `R` the block copies on
//! the rail, `I_k` one copy's current drawn from the rail). A load that
//! takes its charge on a rail's rise and gives it back on the same rail's
//! fall draws no even current (the rail's half-wave symmetry
//! `V(θ + π) = Vdd − V(θ)` makes such a current half-wave antisymmetric).
//! A 2LAL stage at level `l` does not: its forward gate charges the output
//! from `φ̂_l` on that rail's rise, and its reverse gate returns the charge
//! to `φ̂_{l+2}` on that rail's fall ([`crate::bank_even_taps`]). So rail
//! `p` carries a rise-only current from the stages at level `p` and a
//! fall-only current from those at level `p − 2`, and its even current is
//! about their difference: static (the same for every data pattern), set
//! by how the block's load is spread over the levels.
//!
//! **The knobs.**
//! - [`Knob::Traps`]: one BVD resonator per even harmonic on each rail,
//!   not driven ([`trap`]): at `kω` its motional branch is `R_m`, which
//!   shorts the even current. Its static and motional capacitances load
//!   the rail at the odd harmonics ([`trap_cost`]).
//! - [`Knob::Rotated`]: the block copies start on different phases
//!   ([`rotated`]): with copies at 0, 2, 4 and 6 phases each rail carries
//!   the rise and the fall of every level of its parity, and the
//!   differences cancel. Copies at 0 and 4 phases (half a cycle) cancel
//!   only in part. The copies' inputs and outputs cross between offsets
//!   through more buffer stages.
//! - [`Knob::Balanced`]: #370's data-balanced cells (measured).
//!
//! **Traps on the coupled 8-phase deck** (issue #398, [`with_traps`],
//! `tests/bank_traps.rs`; random pattern, 7 cycles, 10 MHz). A trap's
//! envelope (Q 3500: 557, 279 and 186 cycles at 2ω, 4ω, 6ω) is far longer
//! than the run, so each trapped rail starts at the rail model's even
//! steady state, and a trap's current moves only about 1% in the run. The
//! trapped rails' even content (φ5: 1.15 / 0.60 / 0.27 mV at k = 2/4/6,
//! against 8.63 / 5.05 / 2.20 mV without traps) is therefore mostly that
//! start read back [model]: the deck checks the block's even current and
//! the rest of the node, not the trap (a mistuned or lower-Q trap would
//! read about the same). Cycle by cycle the 2nd harmonic spreads by up to
//! 0.79 mV about its mean with traps and 0.86 mV without (φ5): that part
//! is data-borne, and a Q 3500 trap cannot follow it.
//!
//! **The traps' first real test** (issue #426, [`crate::bank_trap_run`]):
//! on a reduced deck of φ5's rail with the block's measured even current,
//! the traps start empty, fill at their envelope (1/e at cycle 560) and
//! leave 1.20 / 0.63 / 0.25 mV, within 1.3 % of the rail model; under
//! −286 ppm of drift, 3.68 / 1.86 / 0.72 mV (one source order). Retuned
//! from the temperature reading (#453, [`crate::bank_trap_trim`]), they
//! leave 1.25–1.45 mV at k = 2 at −286 ppm with the reading 25 % off.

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
    /// The copies spread over these phase offsets.
    Rotated(&'static [usize]),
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

/// The copies spread evenly over the phase offsets `shifts`: per rail `p`
/// and cycle, the mean of the currents of rails `p − s`, each in its own
/// rail's reference (a copy that starts `s` phases later draws on rail `p`
/// what the first draws on rail `p − s`, `s` ticks later). `rails`: per
/// phase, per cycle.
pub fn rotated(rails: &[Vec<BlockCycle>], shifts: &[usize]) -> Vec<Vec<BlockCycle>> {
    let n = rails.len();
    let w = 1.0 / shifts.len() as f64;
    (0..n)
        .map(|p| {
            (0..rails[p].len())
                .map(|c| {
                    let mut y = BlockCycle {
                        i: vec![Cx::default(); rails[p][c].i.len()],
                        delivered: 0.0,
                        recovered: 0.0,
                    };
                    for s in shifts {
                        let x = &rails[(p + n - s % n) % n][c];
                        for (a, b) in y.i.iter_mut().zip(&x.i) {
                            *a = *a + b.scale(w);
                        }
                        y.delivered += w * x.delivered;
                        y.recovered += w * x.recovered;
                    }
                    y
                })
                .collect()
        })
        .collect()
}

/// The three traps of motional capacitance `cm` on `d`.
pub fn traps(d: &Design, cm: f64) -> Vec<Resonator> {
    EVENS.iter().map(|&k| trap(d, k, cm)).collect()
}

/// The bank `d` with the traps of motional capacitance `cm` on its node,
/// its odd resonators trimmed again for them (issue #398, item 3): the
/// traps' static and motional capacitance at the odd harmonics is in the
/// node's admittance the bank is trimmed against.
pub fn with_traps(d: &Design, cm: f64) -> Design {
    let mut out = d.clone();
    out.res.extend(traps(d, cm));
    out.trim(d.trim);
    out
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
    fn a_traps_cost_is_its_capacitance_at_the_fundamental_and_its_loss() {
        let d = design();
        let ts = traps(&d, 1e-13);
        let (c, loss) = trap_cost(&d, &ts, [Cx::default(); 3]);
        // by hand: each trap adds c0 + C_m / (1 − 1/k²) at ω
        let want: f64 = ts
            .iter()
            .map(|t| t.c0 + t.cm / (1.0 - 1.0 / (t.k * t.k) as f64))
            .sum();
        assert!((c / want - 1.0).abs() < 1e-6, "{c:e} {want:e}");
        // with no even voltage, the loss is the odd target through each
        // motional branch: Σ R_m |V_k / Z|² / 2 per second, over f
        let mut p = 0.0;
        for t in &ts {
            for k in d.bank.harmonics() {
                let w = d.w(k);
                let x = w * t.lm - 1.0 / (w * t.cm);
                let v = d.target(k).abs();
                p += 0.5 * t.rm * v * v / (t.rm * t.rm + x * x);
            }
        }
        assert!((loss * d.pick.f / p - 1.0).abs() < 1e-9, "{loss:e}");
        // an even voltage adds R_m |V / R_m|² / 2 at the trap's own
        // harmonic (its branch is R_m there)
        let v = [Cx::new(1e-3, 0.0), Cx::default(), Cx::default()];
        let (_, more) = trap_cost(&d, &ts, v);
        let at2 = 0.5 * 1e-6 / ts[0].rm;
        assert!(
            ((more - loss) * d.pick.f / at2 - 1.0).abs() < 1e-3,
            "{more:e}"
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
    fn rotation_cancels_a_rise_against_the_fall_two_phases_on() {
        // rail p draws +x(p) on its rise for level p and −x(p − 2) on its
        // fall for level p − 2: the even current x(p) − x(p − 2)
        let x = [3.0, 1.0, 4.0, 1.0, 5.0, 9.0, 2.0, 6.0];
        let rails: Vec<Vec<BlockCycle>> = (0..8)
            .map(|p| {
                let e = x[p] - x[(p + 6) % 8];
                vec![BlockCycle {
                    i: (0..10).map(|k| Cx::new(e * k as f64, 0.5)).collect(),
                    delivered: x[p],
                    recovered: 0.5 * x[p],
                }]
            })
            .collect();
        // four copies at 0, 2, 4, 6: every difference cancels
        let q = rotated(&rails, &[0, 2, 4, 6]);
        for (p, r) in q.iter().enumerate() {
            assert!(r[0].i[2].re.abs() < 1e-12, "φ{p}: {:?}", r[0].i[2]);
            assert_eq!(r[0].i[2].im, 0.5);
        }
        // two copies at 0 and 4, by hand: rail 1 is the mean of rails 1 and
        // 5: ((1 − 6) + (9 − 1)) / 2 = 1.5, times k
        let h = rotated(&rails, &[0, 4]);
        assert!((h[1][0].i[4].re - 1.5 * 4.0).abs() < 1e-12);
        assert!((h[1][0].delivered - 5.0).abs() < 1e-12);
        // (0.5 + 4.5) / 2
        assert!((h[1][0].recovered - 2.5).abs() < 1e-12);
        // a copy two phases later draws on rail 3 what the first draws on 1
        let s = rotated(&rails, &[2]);
        assert_eq!(s[3][0].i, rails[1][0].i);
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

    #[test]
    fn the_trapped_bank_is_trimmed_again_and_its_traps_are_not() {
        // the odd resonators move by the traps' load; the traps keep their
        // series resonance; the node's susceptance at every odd harmonic is
        // zero again
        let d = design();
        let t = with_traps(&d, 100e-15);
        assert_eq!(t.res.len(), d.res.len() + 3);
        for (a, b) in t.res[d.res.len()..].iter().zip(traps(&d, 100e-15)) {
            assert_eq!(*a, b);
        }
        for k in d.bank.harmonics() {
            let y = t.node_y(t.w(k), t.trim);
            assert!(
                y.im.abs() < 1e-9 * y.abs().max(1e-12) + 1e-15,
                "k={k}: {y:?}"
            );
            // without the trim the traps' capacitance detunes the bank
            let mut u = d.clone();
            u.res.extend(traps(&d, 100e-15));
            let y = u.node_y(u.w(k), u.trim);
            assert!(y.im.abs() > 1e-3 * y.re.abs(), "k={k}: {y:?}");
        }
        // the 1st's motional inductance moves down by about the traps'
        // share of the node's capacitance at ω (+1.77% C_T [model], #383)
        let r = t.res[0].lm / d.res[0].lm - 1.0;
        assert!(r < 0.0 && r > -0.05, "{r}");
    }
}
