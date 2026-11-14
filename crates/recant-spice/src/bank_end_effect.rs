//! How far the bench's end effect reaches into merged figures (issue
//! #514's review, item E; [`crate::bank_steady`]): the harmonic cell-bench
//! figures of #510 and #506 with the old window (the run's last cycle
//! inside it) against the steady window, at `tick/400` and `tick/3200`,
//! beside the stored merged row (`tests/bank_end_effect.rs`). Points of
//! `D`. Nothing merged changes here.

/// Within the 4-decimal rounding of a pinned figure (points).
fn near(got: f64, want: f64) -> bool {
    (got - want).abs() <= 5.1e-5
}

/// The merged figures' end effect (`tests/bank_end_effect.rs`): per bench
/// (`SRAM 0.70 V` at `10 MHz`, `SRAM 0.60 V` at `1 MHz`, `LVT 0.70 V` at
/// the `10 MHz` and the `1 MHz` ramp) and wave ([`END_WAVES`]), `ΔE/D` over
/// the trapezoid in points: the stored merged row (`tick/400`, old window),
/// old and steady window at `tick/400`, old and steady at `tick/3200`.
pub const END: [&[[f64; 5]]; 4] = [
    &[
        [1.2331, 1.2331, 0.0863, 1.1797, 0.0316],
        [1.2508, 1.2508, 0.1252, 1.1975, 0.0705],
        [1.1911, 1.1911, 0.1254, 1.1377, 0.0707],
        [0.9917, 0.9916, 0.2473, 0.9382, 0.1924],
        [1.0011, 1.0010, 0.2059, 0.9478, 0.1513],
        [0.9739, 0.9738, 0.1063, 0.9183, 0.0494],
        [1.1341, 1.1341, 0.1356, 1.0806, 0.0809],
        [1.1122, 1.1122, 0.0630, 1.0586, 0.0081],
        [0.5214, 0.5213, 0.1793, 0.4656, 0.1227],
    ],
    &[
        [1.1491, 1.1496, 0.0788, 1.0820, 0.0100],
        [1.2046, 1.2051, 0.1554, 1.1376, 0.0866],
        [1.1510, 1.1514, 0.1556, 1.0839, 0.0868],
        [1.0649, 1.0654, 0.3693, 0.9977, 0.3003],
        [1.0406, 1.0411, 0.2989, 0.9738, 0.2301],
        [1.0967, 1.0972, 0.2869, 1.0270, 0.2154],
        [1.1234, 1.1238, 0.1923, 1.0562, 0.1235],
        [1.0247, 1.0251, 0.0457, 0.9573, -0.0234],
        [0.4509, 0.4514, 0.0767, 0.3803, 0.0045],
    ],
    &[
        [1.4196, 1.4206, 0.5239, 1.3770, 0.4792],
        [2.6942, 2.6952, 1.8144, 2.6516, 1.7698],
        [2.6463, 2.6473, 1.8144, 2.6037, 1.7697],
        [6.5823, 6.5833, 6.0021, 6.5396, 5.9574],
    ],
    &[
        [2.2522, 2.2575, 1.9069, 2.2354, 1.8844],
        [7.2877, 7.2929, 6.9489, 7.2709, 6.9264],
        [7.2695, 7.2747, 6.9489, 7.2526, 6.9264],
        [23.5319, 23.5372, 23.3101, 23.5151, 23.2875],
    ],
];

/// The waves of [`END`]'s rows, in order (the `SRAM` benches have all 9;
/// the `LVT` benches the first 4): nominal, the 3rd's phase `+2°` and
/// `−2°`, the measured even harmonics (`bank_margin::EVEN`), #510's 4 single
/// errors (7th phase `+20°`, 3rd amplitude `+5 %`, 5th phase `−5°`, 9th
/// amplitude `+50 %`), #510's search target.
pub const END_WAVES: [&str; 9] = [
    "nominal",
    "3rd +2°",
    "3rd −2°",
    "even",
    "7th +20°",
    "3rd +5 %",
    "5th −5°",
    "9th +50 %",
    "target",
];

/// R7: one bench's rows (fractions of `D`, the trapezoid's first) against
/// [`END`].
pub fn check_end(bench: usize, rows: &[[f64; 5]]) -> Result<(), String> {
    let want = END[bench];
    if rows.len() != want.len() + 1 {
        return Err(format!("{} rows", rows.len()));
    }
    for (r, w) in rows[1..].iter().zip(want) {
        if !(0..5).all(|k| near(100.0 * r[k], w[k])) {
            return Err(format!("{r:?} against {w:?}"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rise over nominal of row `w` in column `k` of bench `b`.
    fn rise(b: usize, w: usize, k: usize) -> f64 {
        END[b][w][k] - END[b][0][k]
    }

    #[test]
    fn every_sram_bench_figure_carries_the_end_effect() {
        for (b, rows) in END.iter().enumerate().take(2) {
            for (w, r) in rows.iter().enumerate() {
                // R7: old against steady at tick/400 by more than 0.005 pt
                assert!((r[1] - r[2]).abs() > 0.005, "{b} {}", END_WAVES[w]);
                // the merged row is the old window (metered against not)
                assert!((r[0] - r[1]).abs() <= 6e-4, "{b} {}", END_WAVES[w]);
            }
            // the 3rd's ±2°: sign-dependent in the old window, even and
            // positive on a steady cycle
            let (p, m) = (rise(b, 1, 2), rise(b, 2, 2));
            assert!(p > 0.0 && (p - m).abs() <= 5e-4, "{p} {m}");
            assert!((rise(b, 1, 1) - rise(b, 2, 1)).abs() > 0.05);
            // #510's 4 single errors: all lower the old window; on a steady
            // cycle only the 9th's +50 % does
            for (w, name) in END_WAVES.iter().enumerate().take(8).skip(4) {
                assert!(rise(b, w, 1) < 0.0);
                assert_eq!(rise(b, w, 2) < 0.0, w == 7, "{name}");
            }
            // the search target: −0.70 points in the old window, no gain of
            // 0.005 points on a steady cycle
            assert!(rise(b, 8, 1) < -0.69 && rise(b, 8, 2) > -0.005);
            // the even harmonics cost on a steady cycle
            assert!(rise(b, 3, 1) < 0.0 && rise(b, 3, 2) > 0.15);
        }
    }

    #[test]
    fn the_lvt_bench_rises_move_less_than_its_absolute_figures() {
        for (b, rows) in END.iter().enumerate().skip(2) {
            // nominal over the trapezoid: 0.35 to 0.9 points of end effect
            let n = rows[0];
            assert!(n[1] - n[2] > 0.3 && n[1] - n[2] < 0.95, "{n:?}");
            // the 3rd's ±2° rise (the margin unit): at most 0.07 points
            for w in 1..3 {
                assert!((rise(b, w, 1) - rise(b, w, 2)).abs() < 0.07);
            }
            // steady: the same for both signs
            assert!((rise(b, 1, 2) - rise(b, 2, 2)).abs() <= 1e-4);
            // the even harmonics' rise moves by 0.12 to 0.32 points
            let e = rise(b, 3, 2) - rise(b, 3, 1);
            assert!(e > 0.12 && e < 0.32, "{e}");
        }
    }

    #[test]
    fn the_lvt_merged_rows_differ_from_the_metered_old_window_by_their_trapezoid() {
        // the merged LVT rows against the metered old window: 0.0010 and
        // 0.0053 points apart on nominal, the rises equal to 4 decimals
        for (b, tol) in [(2, 0.0011), (3, 0.0054)] {
            for (w, r) in END[b].iter().enumerate() {
                assert!((r[0] - r[1]).abs() <= tol, "{b} {w}");
                assert!(
                    ((r[0] - END[b][0][0]) - (r[1] - END[b][0][1])).abs() <= 1e-4,
                    "{b} {w}"
                );
            }
            assert!((END[b][0][1] - END[b][0][0]).abs() > tol - 0.0002);
        }
    }
}
