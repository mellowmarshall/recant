//! Drift relock for the slow loop (issue #383, item 2; the loop:
//! [`crate::bank_slow`], its runs: [`crate::bank_slow_run`]). With #370's
//! law, −286 ppm did not relock in 8192 cycles at M = 32, for any seed:
//! every harmonic's integral step is a tenth of #18's 2% of that
//! harmonic, and the 9th's drive needs 122–232 such steps.
//!
//! **A bounded larger step** ([`Law::scaled`]): each harmonic's step is
//! [`crate::bank_slow::Slow::step`] of its own derived margin
//! ([`crate::bank_margin::margin_of`]), not of #18's 2%. The bound is that
//! margin: the 9th's step is 10 times #370's, the 7th's 4.95 times, the
//! 5th's 2.1 times; the 1st's and the 3rd's do not change.
//!
//! **A drift feed-forward** ([`Law::ff`]): a temperature reading gives the
//! drift, with an error (a fraction of the drift); the loop's integral
//! drive starts at the drive that holds the plant at that reading
//! ([`crate::bank_slow_run::needed`], a table of the trimmed design [I]),
//! and the loop relocks only the reading's error. The reading cannot see a
//! trim offset, so the feed-forward's plant has none.
//!
//! **In ngspice** (`tests/bank_relock.rs`, 3 seeds, readings 25% high and
//! low, 2048 cycles): both together first lock −143 ppm at M = 32 at
//! cycles 442–720 (#370: 7873–8161 to its last cycle out), but 5 of the 6
//! runs leave the derived margins again for 44–131 cycles after it (the
//! 9th up to 26.8% against its 20%); −286 ppm first locks at 1120–1281
//! and leaves for 17–212 cycles. At M = 128 nothing locks, and the larger
//! step leaves a limit cycle even on the trim offset (the 9th at 17–24%).
//! The law trades the 9th's phase error for amplitude error. Idealized
//! [I]: [`needed`] is the exact inverse of the plant model that builds the
//! deck, the reading's error is one error common to every resonator, the
//! drift is a step and the feed-forward acts at once.

use crate::bank::Design;
use crate::bank_cosim::Drive;
use crate::bank_lock::AMP_MARGIN;
use crate::bank_margin::margin_of;
use crate::bank_slow::Slow;
use crate::bank_slow_run::{Case, needed, nominal};

/// How the loop steps and where it starts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Law {
    /// Each harmonic's step a fraction of its derived margin (else of
    /// #18's 2%).
    pub scaled: bool,
    /// A drift feed-forward with the temperature reading's error, fraction
    /// of the drift (none: the loop starts at the nominal drive).
    pub ff: Option<f64>,
}

/// #370's law: #18's 2% steps, no feed-forward.
pub const PLAIN: Law = Law {
    scaled: false,
    ff: None,
};

/// The temperature reading's error in the runs, fraction of the drift
/// (both signs) [I].
pub const READING_ERROR: f64 = 0.25;

impl Law {
    /// The drive steps of loop `s` on `d` under this law: the mean's, then
    /// per harmonic (bank order).
    pub fn deltas(&self, s: &Slow, d: &Design) -> (f64, Vec<f64>) {
        let (dc, h) = s.deltas(d);
        if !self.scaled {
            return (dc, h);
        }
        let h = d
            .bank
            .harmonics()
            .zip(h)
            .map(|(k, x)| x * margin_of(k).0 / AMP_MARGIN)
            .collect();
        (dc, h)
    }

    /// The loop's first drive on case `c` (stage time `tau`): the nominal
    /// drive, or the drive that holds the plant at the reading's drift.
    pub fn start(&self, d: &Design, tau: f64, c: &Case) -> Drive {
        match self.ff {
            None => nominal(d, tau),
            Some(e) => {
                let read = Case {
                    offset: 0.0,
                    drift_ppm: c.drift_ppm * (1.0 + e),
                    ..*c
                };
                needed(d, tau, &read)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank::{C_REF, Load, PICKS, QModel};
    use crate::bank_slow::SLOW;
    use crate::bank_slow_run::CASES;

    fn design() -> Design {
        let data = Load {
            c: C_REF,
            tau: 1e-11,
        };
        let none = Load { c: 0.0, tau: 1e-11 };
        Design::new(PICKS[0], (data, none), QModel::Equal)
    }

    #[test]
    fn the_scaled_step_is_a_tenth_of_each_derived_margin() {
        let d = design();
        let (dc0, h0) = PLAIN.deltas(&SLOW, &d);
        let law = Law {
            scaled: true,
            ff: None,
        };
        let (dc, h) = law.deltas(&SLOW, &d);
        assert_eq!(dc, dc0);
        // by hand: the derived amplitude margins over #18's 2%
        let want = [(1, 1.0), (3, 1.0), (5, 2.1), (7, 4.95), (9, 10.0)];
        for ((k, (a, b)), w) in d.bank.harmonics().zip(h.iter().zip(&h0)).zip(want) {
            assert_eq!(k, w.0);
            assert!((a / b - w.1).abs() < 1e-12, "k={k}: {}", a / b);
        }
    }

    #[test]
    fn the_feed_forward_starts_at_the_readings_drive() {
        let d = design();
        let tau = 1e-11;
        let c = CASES[2];
        assert_eq!(PLAIN.start(&d, tau, &c), nominal(&d, tau));
        // an exact reading starts at the case's own drive
        let exact = Law {
            scaled: false,
            ff: Some(0.0),
        };
        assert_eq!(exact.start(&d, tau, &c), needed(&d, tau, &c));
        // a reading 25% high: the drive of 1.25 times the drift; the 9th's
        // drive moves about 1.25 times as far from the nominal (1.22: at
        // one bandwidth of detuning the drive is not quite linear in it)
        let high = Law {
            scaled: false,
            ff: Some(READING_ERROR),
        }
        .start(&d, tau, &c);
        let (n, w) = (nominal(&d, tau), needed(&d, tau, &c));
        let i = d.bank.harmonics().position(|k| k == 9).unwrap();
        let r = (high.j[i] - n.j[i]).abs() / (w.j[i] - n.j[i]).abs();
        assert!((1.15..1.3).contains(&r), "{r}");
        // a reading 25% low: the drive of 0.75 times the drift, less far
        // from the nominal than the case's own drive
        let low = Law {
            scaled: false,
            ff: Some(-READING_ERROR),
        }
        .start(&d, tau, &c);
        let read = Case {
            drift_ppm: 0.75 * c.drift_ppm,
            ..c
        };
        assert_eq!(low, needed(&d, tau, &read));
        let r = (low.j[i] - n.j[i]).abs() / (w.j[i] - n.j[i]).abs();
        assert!((0.7..0.8).contains(&r), "{r}");
        // a trim offset is not read: no drift, the nominal plant's drive
        let trim = exact.start(&d, tau, &CASES[0]);
        assert_eq!(trim, nominal(&d, tau));
    }
}
