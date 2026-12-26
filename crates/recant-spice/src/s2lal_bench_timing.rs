use crate::clocks::{self, Shape, Timing};
use crate::harmonic::{Even, MAX_HARMONIC};

/// Simulator steps per ramp (the transient's largest step is
/// `ramp / STEPS_PER_RAMP`; a tick of the sinusoid counts as the ramp). The
/// trapezoid's corners also get [`clocks::settle_source`].
pub const STEPS_PER_RAMP: f64 = 40.0;

/// Largest step with the sinusoidal clocks, seconds: their PWL samples are
/// small corners, so the step stays at [`clocks::SETTLE_STEP`] scale
/// throughout instead of [`clocks::settle_source`].
pub const SINE_TMAX: f64 = 2e-12;

/// Simulator steps per tick with the harmonic clocks (issue #269). Unlike
/// the trapezoid, whose `v·i` is linear on each ramp and zero on the flats,
/// the smooth harmonic wave makes the step-mean integration of `v·i` err by
/// the step squared; the net (a small difference of the delivered and
/// returned energies) needs about this many steps per tick to stay within
/// 5e-4 of the circulated energy over the swept ramps (checked against the
/// closed form of an RC driven by the bank, [`crate::harmonic::rc_loss`]).
pub const HARMONIC_STEPS_PER_TICK: f64 = 400.0;

/// The largest step of all pre-#586 rows in `margin.tsv`, `split.tsv`, and
/// the `vf` cache: `ramp / 40`, `min(tick / 40, 2 ps)` on `FlatTopSine`, and
/// `tick / 400` on the harmonic waves.
pub fn stored_tmax(t: &Timing) -> f64 {
    match t.shape {
        Shape::Trapezoid => t.ramp / 40.0,
        Shape::FlatTopSine => (t.tick() / 40.0).min(2e-12),
        Shape::Harmonic(_) | Shape::Even(..) | Shape::Evens(..) => t.tick() / 400.0,
    }
}

/// A store-key suffix for `tmax` against `stored` (seconds): empty when both
/// are finite, positive and identical (key version 1), else
/// `" tmax {:e}"`.
pub fn tmax_suffix(stored: f64, tmax: f64) -> String {
    if stored.is_finite() && tmax > 0.0 && tmax == stored {
        String::new()
    } else {
        format!(" tmax {tmax:e}")
    }
}

/// The pre-#586 `Timing::new` flat fraction (`0.25 * ramp`) of version-1 keys.
pub const STORED_FLAT_FRACTION: f64 = 0.25;

const _: () = assert!(clocks::FLAT_FRACTION == STORED_FLAT_FRACTION);

/// A store-key suffix for `t.flat` when it differs from
/// [`STORED_FLAT_FRACTION`] of `t.ramp` (empty at [`Timing::new`]'s default,
/// rejecting non-finite `flat` or `ramp`; issues #586, #606).
pub fn flat_suffix(t: &Timing) -> String {
    if t.ramp.is_finite() && t.flat == STORED_FLAT_FRACTION * t.ramp {
        String::new()
    } else {
        format!(" flat {:e}", t.flat)
    }
}

/// The transient's largest step for the clocks `t`, seconds.
pub fn tmax(t: &Timing) -> f64 {
    match t.shape {
        Shape::Trapezoid => t.ramp / STEPS_PER_RAMP,
        Shape::FlatTopSine => (t.tick() / STEPS_PER_RAMP).min(SINE_TMAX),
        Shape::Harmonic(_) | Shape::Even(..) | Shape::Evens(..) => {
            t.tick() / HARMONIC_STEPS_PER_TICK
        }
    }
}

/// Reject invalid clocks before constructing a deck or consulting a store.
pub(crate) fn check_timing(t: &Timing) -> Result<(), String> {
    if !(t.vdd.is_finite() && t.vdd > 0.0 && t.ramp > 0.0 && t.flat >= 0.0 && t.cycle().is_finite())
    {
        return Err(format!("invalid clock timing {t:?}"));
    }
    let (bank, evens): (_, &[Even]) = match &t.shape {
        Shape::Trapezoid | Shape::FlatTopSine => return Ok(()),
        Shape::Harmonic(b) => (b, &[]),
        Shape::Even(b, e) => (b, std::slice::from_ref(e)),
        Shape::Evens(b, es) => (b, es),
    };
    if bank.n.is_multiple_of(2) || bank.n > MAX_HARMONIC {
        return Err(format!("invalid harmonic order {}", bank.n));
    }
    let odd = bank.phase_deg.iter().chain(&bank.amp_pct);
    let even = evens.iter().flat_map(|e| e.amp.iter().chain(&e.phase));
    if !odd.chain(even).all(|x| x.is_finite()) {
        return Err("non-finite harmonic coefficient".into());
    }
    Ok(())
}

/// A stored transient must have a usable maximum step, including for custom step rules.
pub(crate) fn check_step(step: f64) -> Result<(), String> {
    if !(step.is_finite() && step > 0.0) {
        return Err(format!("invalid simulator step {step}"));
    }
    Ok(())
}
