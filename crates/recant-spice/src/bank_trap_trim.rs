//! A trim for the traps under drift (issue #453, item 1; the traps:
//! [`crate::bank_even::with_traps`], their deck: [`crate::bank_trap_run`]).
//!
//! **Why.** A trap shorts its even harmonic only at its own series
//! resonance. The traps drift with the bank (every series resonance moves
//! by the same `ppm`), and #426 measured what that leaves on φ5's reduced
//! deck: ×1.63 at −143 ppm and ×3.06 at −286 ppm, where the mean residual
//! is over the even budget.
//!
//! **The trim** ([`retuned`]): the feed-forward the odd bank has. The
//! temperature reading gives the drift with an error (a fraction of the
//! drift, [`crate::bank_relock::READING_ERROR`]); each trap's `L_m` is set
//! so that its series resonance is back on its harmonic at the reading.
//! The trap is left detuned by the reading's error only ([`detune`]): at
//! −286 ppm with the reading 25 % off, ±71.5 ppm, against −286 ppm with no
//! trim. Every trap drifts by the same `ppm`, so one code from the odd
//! bank's reading serves the 24 traps (3 per rail, 8 rails).
//!
//! **The actuator** is idealized [I]: `L_m` set exactly. In practice it
//! is a capacitance `C_L` in series with the trap, which pulls its series
//! resonance up by about `C_m / (2 (C_0 + C_L))`: 357.5 ppm (−286 ppm read
//! 25 % high) needs `C_L` of about 140 pF at `C_m` 100 fF, and 0 ppm a
//! closed switch across it. Such a capacitance also loads the odd
//! harmonics a little differently from an `L_m` change (not modelled). Its
//! own resistance (the switches) is a series resistance in the trap's
//! motional branch ([`Trim::rs`]): it raises the trap's `R_m`, so the
//! residual and the trap's loss, both by the rail model
//! ([`crate::bank_even::rail_y`], [`crate::bank_even::trap_cost`]).
//!
//! **Results** (`tests/bank_trap_trim.rs`, #426's reduced deck of φ5, the
//! traps empty at cycle 0, 3072 cycles, the steady state the last 512, 3
//! source orders per case). The k = 2 / 4 / 6 mean residual at −286 ppm
//! is 1.248 / 0.657 / 0.258 mV with the reading 25 % high and 1.447 /
//! 0.755 / 0.299 mV with it 25 % low (no drift: 1.202 / 0.629 / 0.248;
//! untrimmed: 3.675 / 1.862 / 0.722), the rail model's within −0.9 to
//! +3.1 %. The worst k = 2 cycle is 1.60–1.70 mV (untrimmed 4.09). On
//! #269's bench every trimmed vector costs −0.03× to −0.12× the 3rd's 2°,
//! below the bench's resolution as with no drift (untrimmed −286 ppm:
//! +0.44× to +0.76×, over the 0.34× even budget), and G is no drift's.
//! The rail model's means with the reading 50 % off (the trap ±143 ppm
//! off) cost +0.02× at most [model vectors]. The actuator costs 1.03 fJ
//! per cycle per Ω on the 8 rails and raises the residual by 4.3 % per Ω
//! at k = 2 [model]. On φ2 (one source order under drift) the trim leaves
//! 1.171 and 1.358 mV at k = 2 at −286 ppm (no drift 1.129, untrimmed
//! 3.450); φ2's residual costs +0.14× with no drift and +0.15× to +0.19×
//! trimmed (φ5's no-drift residual, of about the same size: −0.11×), so φ2
//! sets the traps' G: ×0.89–0.92 with no drift, ×0.88–0.92 trimmed.

use crate::bank::Design;

/// A trim of the traps from the temperature reading.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Trim {
    /// The reading's error, fraction of the drift.
    pub err: f64,
    /// The actuator's series resistance in each trap's motional branch, Ω.
    pub rs: f64,
}

/// The trap's detune left by a reading with error `err` (fraction of the
/// drift) at drift `ppm`: the drift less the reading, ppm.
pub fn detune(ppm: f64, err: f64) -> f64 {
    ppm - ppm * (1.0 + err)
}

/// `d` after a drift of `ppm` (every series resonance, [`Design::shifted`]),
/// its traps (the resonators at even harmonics) retuned from a reading
/// with `t`'s error, and `t`'s series resistance in each trap.
pub fn retuned(d: &Design, ppm: f64, t: Trim) -> Design {
    let mut p = d.shifted(ppm);
    let s = 1.0 + ppm * (1.0 + t.err) * 1e-6;
    for r in p.res.iter_mut().filter(|r| r.k % 2 == 0) {
        r.lm *= s * s;
        r.rm = (r.lm / r.cm).sqrt() / d.qm.q(r.k, d.pick.f) + t.rs;
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank::{C_REF, Cx, Load, PICKS, QModel};
    use crate::bank_cosim::{Split, timing};
    use crate::bank_cosim_deck::GYRATOR;
    use crate::bank_even::with_traps;
    use crate::bank_trap_run::{Trapped, reduced, segment_deck};
    use crate::deck::Tools;

    fn design() -> Design {
        let data = Load {
            c: C_REF,
            tau: 1e-11,
        };
        let none = Load { c: 0.0, tau: 1e-11 };
        with_traps(&Design::new(PICKS[0], (data, none), QModel::Equal), 1e-13)
    }

    #[test]
    fn a_reading_with_no_error_puts_each_trap_back_on_its_harmonic() {
        let d = design();
        let p = retuned(&d, -286.0, Trim { err: 0.0, rs: 0.0 });
        let drifted = d.shifted(-286.0);
        for ((a, b), c) in p.res.iter().zip(&d.res).zip(&drifted.res) {
            if a.k % 2 == 0 {
                // the trap's series resonance and R_m are the design's
                assert!((a.fs() / b.fs() - 1.0).abs() < 1e-12, "k={}", a.k);
                assert!((a.rm / b.rm - 1.0).abs() < 1e-12, "k={}", a.k);
            } else {
                // the odd resonators keep the drift: the loop holds them
                assert_eq!(a, c);
            }
        }
    }

    #[test]
    fn a_reading_error_leaves_the_trap_detuned_by_that_error() {
        let d = design();
        for (ppm, err) in [(-286.0, 0.25), (-286.0, -0.25), (-143.0, 0.25)] {
            let p = retuned(&d, ppm, Trim { err, rs: 0.0 });
            let want = detune(ppm, err);
            for (a, b) in p.res.iter().zip(&d.res).filter(|x| x.0.k % 2 == 0) {
                let got = (a.fs() / b.fs() - 1.0) * 1e6;
                // the resonance moves by s/(1 + r): to first order the drift
                // less the reading
                assert!((got - want).abs() < 0.05, "{ppm} {err} k={}: {got}", a.k);
            }
        }
        // by hand: −286 ppm read 25 % high (−357.5) leaves the trap +71.5
        assert!((detune(-286.0, 0.25) - 71.5).abs() < 1e-9);
        assert!((detune(-286.0, -0.25) + 71.5).abs() < 1e-9);
        // with no trim the trap keeps the whole drift: a reading that is all
        // error (err −1) is no trim
        let p = retuned(&d, -286.0, Trim { err: -1.0, rs: 0.0 });
        assert_eq!(p, d.shifted(-286.0));
    }

    #[test]
    fn the_actuators_resistance_is_in_each_traps_motional_branch() {
        let d = design();
        let a = retuned(&d, -143.0, Trim { err: 0.25, rs: 0.0 });
        let b = retuned(&d, -143.0, Trim { err: 0.25, rs: 2.0 });
        for (x, y) in a.res.iter().zip(&b.res) {
            let add = if x.k % 2 == 0 { 2.0 } else { 0.0 };
            assert!((y.rm - x.rm - add).abs() < 1e-12, "k={}", x.k);
            assert_eq!((x.lm, x.cm, x.c0), (y.lm, y.cm, y.c0));
        }
    }

    #[test]
    fn a_trimmed_deck_holds_the_traps_retuned_at_the_reading() {
        let d = design();
        let t = timing(&crate::lal2_prefix::PICKS[0]);
        let s = reduced(&Split {
            c_block: 0.0,
            replicas: 1,
            rest: Load {
                c: C_REF,
                tau: 1e-11,
            },
        });
        let src = [[Cx::new(1e-5, 0.0), Cx::default(), Cx::default()]];
        let tl = Tools {
            ngspice: "ngspice".into(),
            lib_dir: "".into(),
            osdi: "".into(),
            models: "".into(),
        };
        let r = Trapped {
            tools: &tl,
            temp: 25.0,
            design: &d,
            timing: &t,
            ph: 5,
            split: &s,
            source: &src,
            trim: Some(Trim { err: 0.0, rs: 0.0 }),
        };
        // an exact reading: each trap at its design L_m, the odd resonators
        // drifted
        let p = r.plant(-286.0);
        let drifted = d.shifted(-286.0);
        let text = segment_deck(&r, -286.0, &[0], None);
        for (m, res) in d.res.iter().enumerate() {
            let (want, not) = if res.k % 2 == 0 {
                (res.lm, drifted.res[m].lm)
            } else {
                (drifted.res[m].lm, res.lm)
            };
            assert!((p.res[m].lm / want - 1.0).abs() < 1e-12, "{m}");
            assert!(
                text.contains(&format!("{:e}", want * GYRATOR * GYRATOR)),
                "{m}"
            );
            assert!(
                !text.contains(&format!("{:e}", not * GYRATOR * GYRATOR)),
                "{m}"
            );
        }
        // no trim: the plant is the drifted design
        let u = Trapped { trim: None, ..r };
        assert_eq!(u.plant(-286.0), drifted);
    }
}
