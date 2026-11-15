//! The other harmonic cell-bench callers on steady cycles (issue #520,
//! step 3; `tests/steady_callers.rs`, run notes R12–R13): old window
//! (`after 0`, which ends with the run) against the steady window (`after
//! 1`) through [`crate::cell_steady::measure_after`] at `tick/3200`.

/// #269's ramps measured here: the `10 MHz` and `1 MHz` picks' (s).
pub const RAMPS: [f64; 2] = [10e-9, 100e-9];

/// #269's plain-bank orders measured here ([`crate::harmonic::ORDERS`]).
pub const ORDERS: [usize; 4] = [5, 7, 9, 11];

/// One error of #269's sensitivity ([`crate::lal2_sweep::SENS`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Sens {
    /// The harmonic's phase, degrees.
    Phase(f64),
    /// The harmonic's amplitude, percent.
    Amp(f64),
}

/// #269's sensitivity errors ([`crate::lal2_sweep::PHASE_ERRORS`],
/// [`crate::lal2_sweep::AMP_ERRORS`]).
pub const SENS_ERRORS: [Sens; 6] = [
    Sens::Phase(2.0),
    Sens::Phase(5.0),
    Sens::Phase(10.0),
    Sens::Phase(20.0),
    Sens::Amp(2.0),
    Sens::Amp(5.0),
];

/// #105's flat-top sine ramps measured here (of [`crate::s2lal_sweep::RAMPS`]), s.
pub const SINE_RAMPS: [f64; 3] = [100e-12, 1e-9, 5e-9];

/// Whether every row of `a` is within `tol` of `b`'s (same length).
pub fn near_rows(a: &[[f64; 2]], b: &[[f64; 2]], tol: f64) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(x, y)| (x[0] - y[0]).abs() <= tol && (x[1] - y[1]).abs() <= tol)
}

/// #269's figures, old window → steady (`tick/3200`, `LVT 0.70 V` buffer,
/// points of `D`): rows `0 … 7` the plain banks' `ΔE/D` over the trapezoid
/// (`N = 5, 7, 9, 11` at `10 ns`, then at `100 ns`), rows `8 … 13` the
/// sensitivity's rises over `N = 7` nominal ([`SENS_ERRORS`]). Every bank
/// row carries the effect (`0.31 … 1.19` points); `N = 9` stays the lowest
/// at both ramps; the 3rd's `+2°` rise moves by `0.066` points.
pub const LAL2_SWEEP: [[f64; 2]; 14] = [
    [40.6906, 39.4993],
    [5.6383, 4.6989],
    [1.3770, 0.4792],
    [3.3841, 2.5943],
    [154.8263, 154.3637],
    [18.7390, 18.3719],
    [2.2355, 1.8845],
    [10.4565, 10.1478],
    [1.2767, 1.2109],
    [7.6815, 7.5953],
    [30.8275, 30.7826],
    [128.4506, 128.4570],
    [-1.4327, -1.3808],
    [-1.6763, -1.5459],
];

/// #105's flat-top sine, old window → steady (`tick/3200`, the S2LAL
/// buffer, `LVT 0.7 V`, energy per operation, aJ) at [`SINE_RAMPS`]: the old
/// window holds about `9.8 aJ` of end effect per operation at every ramp;
/// the trapezoid does not move (`20.6766`, `6.7217`, `23.7053` aJ).
pub const SINE: [[f64; 2]; 3] = [
    [37.4307, 27.7168],
    [182.7233, 172.9161],
    [869.2936, 859.5116],
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_callers_pins_are_guarded_and_say_what_the_runs_show() {
        let flat: Vec<f64> = LAL2_SWEEP.iter().chain(&SINE).flatten().copied().collect();
        let (a, b, n) = crate::steady_margins::sums(&flat);
        assert!(
            (a - 2949.2254).abs() < 1e-8 && (b - 82515.7578).abs() < 1e-6 && n == 34,
            "{a} {b}"
        );
        // every bank row moves by more than #514's 0.005 points; N = 9 lowest
        assert!(LAL2_SWEEP[..8].iter().all(|r| r[0] - r[1] > 0.3));
        for ramp in [&LAL2_SWEEP[..4], &LAL2_SWEEP[4..8]] {
            let low = |k: usize| {
                ramp.iter()
                    .enumerate()
                    .min_by(|x, y| x.1[k].total_cmp(&y.1[k]))
                    .unwrap()
                    .0
            };
            assert_eq!((low(0), low(1)), (2, 2));
        }
        // the sine's end effect: 9.7 … 9.8 aJ per op at every ramp
        assert!(SINE.iter().all(|r| (9.7..9.9).contains(&(r[0] - r[1]))));
        assert!(near_rows(&SINE, &SINE, 0.0) && !near_rows(&SINE[..2], &SINE, 1.0));
        assert_eq!(
            (RAMPS, ORDERS.len(), SENS_ERRORS.len(), SINE_RAMPS.len()),
            ([10e-9, 100e-9], 4, 6, 3)
        );
    }
}
