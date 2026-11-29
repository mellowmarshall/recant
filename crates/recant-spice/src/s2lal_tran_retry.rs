//! The `Timestep too small` retry policy of [`crate::s2lal_tran`]'s steered
//! runs (issues #805, #774): up to two initial-timepoint `uic` widens of
//! `tstep` (`1e-14 -> 5e-14 -> 1e-13`) and one independent mid-run halving of
//! `tmax`. The policy changes only the transient step controls, never a store
//! key.

/// Multiplier applied to `uic_tstep` when a `tran ... uic` run aborts with
/// `Timestep too small` at the initial timepoint (`t <= tstep`, `#805`).
const UIC_RETRY_MULT: f64 = 5.0;

/// Whether a `Timestep too small` error from a `uic` run occurred at the
/// initial timepoint (`initial timepoint` or `time = <t>` with `t <= tstep` on
/// a `Timestep too small` line).
fn is_initial_uic_abort(err: &str, tstep: f64) -> bool {
    for line in err.lines() {
        if !line.contains("Timestep too small") {
            continue;
        }
        if line.contains("initial timepoint") {
            return true;
        }
        if let Some((_, rest)) = line.split_once("time =") {
            let tok = rest
                .trim_start()
                .split(|c: char| c.is_whitespace() || c == ',' || c == ';' || c == ':')
                .next()
                .unwrap_or("");
            if let Ok(t) = tok.parse::<f64>()
                && t.is_finite()
                && t >= 0.0
                && t <= tstep * 1.001
            {
                return true;
            }
        }
    }
    false
}

/// Second-step multiplier applied to `uic_tstep` if a `5x` widen still aborts
/// at its initial timepoint (`1e-14 -> 5e-14 -> 1e-13`; bank `.ic` jump stays
/// `~5.9e-7 V`, well under the `1e-6 V` consumer jump gate).
const UIC_RETRY_MULT2: f64 = 2.0;

/// Next `(tmax, uic_tstep)` and updated `(widens, halved)` retry budget after
/// a `Timestep too small` failure.
///
/// Allows up to two initial-timepoint `uic` widens (`5x`, then `2x`, capped at
/// `tmax`) plus one independent mid-run `0.5 * tmax` halving so startup widens
/// never starve the normal mid-run `0.5 * tmax` fallback.
pub(crate) fn next_retry(
    (tmax, uic_tstep): (f64, Option<f64>),
    (widens, halved): (u8, bool),
    err: &str,
) -> Option<(f64, Option<f64>, u8, bool)> {
    if widens < 2
        && let Some(s) = uic_tstep
        && is_initial_uic_abort(err, s)
    {
        let mult = if widens == 0 {
            UIC_RETRY_MULT
        } else {
            UIC_RETRY_MULT2
        };
        let wider = (s * mult).min(tmax);
        if wider > s {
            return Some((tmax, Some(wider), widens + 1, halved));
        }
    }
    if !halved {
        let half = 0.5 * tmax;
        return Some((half, uic_tstep.map(|s| s.min(half)), widens, true));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const TMAX: f64 = 1.220703125e-11;
    const SEG2_ERR: &str = "doAnalyses: TRAN: Timestep too small; time = 1e-16, timestep = 1.52588e-23: trouble with node \"vr4_hn5_1h#branch\"\n";
    const INIT_ERR: &str = "doAnalyses: TRAN: Timestep too small; initial timepoint: trouble with node \"vhn5_1h#branch\"\n";
    const MID_ERR: &str = "doAnalyses: TRAN: Timestep too small; time = 5.3e-7, timestep = 1e-23: trouble with node \"n1\"\n";

    #[test]
    fn only_initial_timepoint_aborts_count_as_uic_startup_aborts() {
        let eq_err = "doAnalyses: TRAN: Timestep too small; time = 1e-14, timestep = 1e-23\n";
        let neg_err = "doAnalyses: TRAN: Timestep too small; time = -1e-16, timestep = 1e-23\n";
        let nan_err = "doAnalyses: TRAN: Timestep too small; time = NaN, timestep = 1e-23\n";
        let noise_err = "note: initial timepoint ok\nbreakpoint set to time = 0\ndoAnalyses: TRAN: Timestep too small; time = 5.3e-7, timestep = 1e-23\n";
        for err in [SEG2_ERR, eq_err, INIT_ERR] {
            assert!(is_initial_uic_abort(err, 1e-14), "{err}");
        }
        for err in [MID_ERR, neg_err, nan_err, noise_err] {
            assert!(!is_initial_uic_abort(err, 1e-14), "{err}");
        }
    }

    #[test]
    fn startup_aborts_widen_1e14_to_5e14_to_1e13_then_stop_widening() {
        let r1 = next_retry((TMAX, Some(1e-14)), (0, false), SEG2_ERR);
        assert_eq!(r1, Some((TMAX, Some(5e-14), 1, false)));
        let r2 = next_retry((TMAX, Some(5e-14)), (1, false), INIT_ERR);
        assert_eq!(r2, Some((TMAX, Some(1e-13), 2, false)));
        let r3 = next_retry((TMAX, Some(1e-13)), (2, false), INIT_ERR);
        assert_eq!(r3, Some((0.5 * TMAX, Some(1e-13), 2, true)));
        assert_eq!(
            next_retry((0.5 * TMAX, Some(1e-13)), (2, true), INIT_ERR),
            None
        );
    }

    #[test]
    fn mid_run_halving_stays_available_after_both_startup_widens() {
        let r = next_retry((TMAX, Some(1e-13)), (2, false), MID_ERR);
        assert_eq!(r, Some((0.5 * TMAX, Some(1e-13), 2, true)));
        assert_eq!(
            next_retry((0.5 * TMAX, Some(1e-13)), (2, true), MID_ERR),
            None
        );
        let r = next_retry((TMAX, Some(5e-14)), (1, false), MID_ERR);
        assert_eq!(r, Some((0.5 * TMAX, Some(5e-14), 1, true)));
    }

    #[test]
    fn non_startup_aborts_halve_tmax_once_and_clamp_tstep() {
        assert_eq!(
            next_retry((TMAX, Some(TMAX)), (0, false), INIT_ERR),
            Some((0.5 * TMAX, Some(0.5 * TMAX), 0, true))
        );
        assert_eq!(
            next_retry((TMAX, Some(1e-14)), (0, false), MID_ERR),
            Some((0.5 * TMAX, Some(1e-14), 0, true))
        );
        assert_eq!(
            next_retry((TMAX, Some(0.8 * TMAX)), (0, false), MID_ERR),
            Some((0.5 * TMAX, Some(0.5 * TMAX), 0, true))
        );
        assert_eq!(
            next_retry((TMAX, None), (0, false), SEG2_ERR),
            Some((0.5 * TMAX, None, 0, true))
        );
        assert_eq!(next_retry((0.5 * TMAX, None), (0, true), MID_ERR), None);
    }
}
