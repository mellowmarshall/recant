//! Pinned live `ngspice 45.2` BSIM-CMG OSDI tables for issue #1537 (Refs #586)
//! Parts 1 and 2:
//! - Part 1: Steady corner harmonic margins (`cell_steady`, `tick/3200`, `AFTER = 1`)
//!   across `EXTREME_CORNERS = [SS −40 °C, SS 125 °C, FF −40 °C, FF 125 °C]` ×
//!   `[10 MHz SRAM 0.70 V, 1 MHz SRAM 0.60 V]`. All 8 nominal cell runs pass
//!   `functional()` (`used = 0.0354..0.0602`). Compared against `TT 25 °C`
//!   (`0.0389 / 0.0766 pt`), corner `2°` cost drops `0.088–0.354×` at `−40 °C`
//!   and rises `1.84–4.63×` at `125 °C`. Hot `125 °C` shrinks `k3` amplitude margin sharply (`0.6% / 0.8%` at
//!   `10 MHz`, `0.2%` at `1 MHz`) while `k9` hits the `45.0°` phase ceiling
//!   and `20.0%` (`-20%` probe) amplitude ceiling; worst joint sign pattern
//!   shifts from `(3, 9)` (`−40 °C`, `0.725–0.806×`) to `(5, 10)` (`125 °C`,
//!   `0.408–0.466×`). Single-cell `FROZEN_EVEN_BUDGET` applies frozen `TT
//!   25 °C` even vectors (`frozen_even_vectors`, TT block + TT switch `.ac`,
//!   not re-derived corner trap physics) to corner cells; ratios exceed
//!   `[0.50, 0.45]×` on `10 MHz 125 °C` (`0.876× / 0.773×`) and all 4 corners
//!   at `1 MHz` (`0.653× / 1.351× / 0.701× / 1.051×`), exceeding `1.0×` own
//!   `2°` cost on `1 MHz SS/FF 125 °C`.
//! - Part 2: Real 8-phase block admissibility (`Ctx::new_at`, `ramp/40`,
//!   `Pattern::Random`, `after_waves = 1`, `32` live runs = `24` core + `8`
//!   corner-margin `joint_corner` because Part 1 `Set` differs from `TT` on all
//!   8 corner-pick pairs). All 32 runs pass `functional()` (`used = 0.3722..0.4498`);
//!   evens `used` (`0.4427` at `10 MHz`, `0.4146` at `1 MHz`) is constant across
//!   corners (set by the injected drive shape, not a corner discriminator).
//!   `#142 G_rel` stays `>= 0.996696` on `evens` (`<= 0.330%` drop; slight
//!   `G_rel > 1.0` on cold evens up to `1.001294` is single-seed `ramp/40`
//!   `Random` noise, not a real gain) and `>= 0.975608` on `joint` (`pat(12, 8)`
//!   at `0.15×`, max drop `2.44%` at `1 MHz FF 125 °C`, `<= 5%` limit).
//!   Caveats: `1 MHz 125 °C` nominal `kept0` is already `51.31–63.72 pt`
//!   (subthreshold leakage), so `G_rel` is relative to that high-leakage
//!   trapped baseline; `Each == Shared` on `1 MHz 125 °C` comes from the
//!   identical inherited trapped `η` on rescued corners (`bank_corner_g.rs`
//!   `[1][2]` and `[1][4]`), not from high `kept0`.

use crate::bank_corner_block::{BlockCaseMetrics, CornerBlockRow};
use crate::bank_corner_margins::CornerMarginRow;
use crate::bank_margins::Set;

/// Pinned live `ngspice 45.2` Part 1 corner margin `Set`s, `[pick][extreme_corner]`.
pub const PINNED_CORNER_SETS: [[Set; 4]; 2] = [
    [
        [
            (3, 2.0, 0.010),
            (5, 4.2, 0.017),
            (7, 12.6, 0.034),
            (9, 33.7, 0.200),
        ],
        [
            (3, 2.0, 0.006),
            (5, 2.9, 0.032),
            (7, 14.8, 0.068),
            (9, 45.0, 0.200),
        ],
        [
            (3, 2.0, 0.014),
            (5, 4.3, 0.027),
            (7, 11.1, 0.062),
            (9, 34.1, 0.200),
        ],
        [
            (3, 2.0, 0.008),
            (5, 3.1, 0.040),
            (7, 13.8, 0.072),
            (9, 45.0, 0.200),
        ],
    ],
    [
        [
            (3, 2.0, 0.019),
            (5, 4.0, 0.018),
            (7, 12.3, 0.038),
            (9, 33.0, 0.200),
        ],
        [
            (3, 2.0, 0.002),
            (5, 2.3, 0.009),
            (7, 22.9, 0.034),
            (9, 45.0, 0.183),
        ],
        [
            (3, 2.0, 0.024),
            (5, 4.2, 0.027),
            (7, 11.1, 0.064),
            (9, 34.0, 0.200),
        ],
        [
            (3, 2.0, 0.002),
            (5, 2.4, 0.012),
            (7, 21.0, 0.041),
            (9, 45.0, 0.200),
        ],
    ],
];

/// Pinned Part 1 nominal `[used, two_deg_pt, neg_two_deg_pt]`, `[pick][extreme_corner]`.
pub const PINNED_PART1_NOM_COSTS: [[[f64; 3]; 4]; 2] = [
    [
        [0.0602, 0.006291, 0.006413],
        [0.0355, 0.103032, 0.103141],
        [0.0387, 0.013752, 0.014047],
        [0.0354, 0.180071, 0.180153],
    ],
    [
        [0.0553, 0.006705, 0.006828],
        [0.0359, 0.140923, 0.140969],
        [0.0379, 0.015064, 0.015341],
        [0.0358, 0.207890, 0.207914],
    ],
];

/// Pinned Part 1 joint worst `(screen_x, screen_pat, confirm_x, confirm_pat)` at
/// `PRIMARY_JOINT_SHARE = 0.15`.
pub type JointPin = (f64, (u8, u8), f64, (u8, u8));

/// Pinned Part 1 joint worst table, `[pick][extreme_corner]`.
pub const PINNED_PART1_JOINT: [[JointPin; 4]; 2] = [
    [
        (0.8121, (3, 9), 0.8063, (3, 9)),
        (0.4225, (5, 10), 0.4226, (5, 10)),
        (0.7827, (3, 9), 0.7765, (3, 9)),
        (0.4075, (5, 10), 0.4077, (5, 10)),
    ],
    [
        (0.7690, (3, 9), 0.7716, (3, 9)),
        (0.4657, (5, 10), 0.4657, (5, 10)),
        (0.7267, (3, 9), 0.7245, (3, 9)),
        (0.4339, (5, 10), 0.4339, (5, 10)),
    ],
];

/// Pinned Part 1 `FROZEN_EVEN_BUDGET` even-cost `(worst_ph, screen_x, cost_3200_x)`,
/// `[pick][extreme_corner]`.
pub const PINNED_PART1_EVENS: [[(usize, f64, f64); 4]; 2] = [
    [
        (1, 0.4011, 0.4109),
        (2, 0.8763, 0.8758),
        (2, 0.4944, 0.4896),
        (2, 0.7731, 0.7727),
    ],
    [
        (2, 0.6557, 0.6527),
        (2, 1.3510, 1.3510),
        (2, 0.7042, 0.7007),
        (6, 1.0507, 1.0507),
    ],
];

/// Pinned Part 2 nominal `[used, del0_j, kept0_pt]`, `[pick][extreme_corner]`.
pub const PINNED_PART2_NOM: [[[f64; 3]; 4]; 2] = [
    [
        [0.4095, 1.00877740e-14, 1.527415],
        [0.3986, 1.07068724e-14, 8.805760],
        [0.3897, 1.11911233e-14, 1.402786],
        [0.3936, 1.23131203e-14, 12.956619],
    ],
    [
        [0.4053, 7.26023615e-15, 3.062578],
        [0.3729, 1.32079384e-14, 51.307863],
        [0.3726, 8.00856672e-15, 4.466390],
        [0.3722, 1.87017618e-14, 63.719961],
    ],
];

/// Pinned Part 2 perturbed `(used, kept_pt, g_rel)` tuple.
pub type BlockCasePin = (f64, f64, [[f64; 2]; 2]);

/// Pinned Part 2 `joint_tt` (`pat(12, 8)` at `0.15×` frozen `TT` margins),
/// `[pick][extreme_corner]`.
pub const PINNED_PART2_JTT: [[BlockCasePin; 4]; 2] = [
    [
        (
            0.4336,
            1.539967,
            [[0.989218, 0.989858], [0.989691, 0.990055]],
        ),
        (
            0.4403,
            8.868154,
            [[0.987303, 0.989618], [0.987952, 0.989820]],
        ),
        (
            0.4311,
            1.416614,
            [[0.987048, 0.987780], [0.987563, 0.987995]],
        ),
        (
            0.4348,
            13.050914,
            [[0.986391, 0.989257], [0.986759, 0.989369]],
        ),
    ],
    [
        (
            0.4278,
            3.076008,
            [[0.989086, 0.990956], [0.990385, 0.991416]],
        ),
        (
            0.4277,
            51.626563,
            [[0.980345, 0.988653], [0.980345, 0.988653]],
        ),
        (
            0.4274,
            4.485725,
            [[0.988878, 0.991017], [0.990055, 0.991407]],
        ),
        (
            0.4269,
            64.108567,
            [[0.976059, 0.987499], [0.976059, 0.987499]],
        ),
    ],
];

/// Pinned Part 2 `joint_corner` (`pat(12, 8)` at `0.15×` Part 1 corner margins),
/// `[pick][extreme_corner]`.
pub const PINNED_PART2_JCOR: [[BlockCasePin; 4]; 2] = [
    [
        (
            0.4292,
            1.536232,
            [[0.990836, 0.991669], [0.991451, 0.991925]],
        ),
        (
            0.4498,
            8.849872,
            [[0.988580, 0.991211], [0.989317, 0.991439]],
        ),
        (
            0.4266,
            1.415344,
            [[0.987810, 0.988570], [0.988345, 0.988794]],
        ),
        (
            0.4440,
            13.030239,
            [[0.987287, 0.990457], [0.987694, 0.990580]],
        ),
    ],
    [
        (
            0.4179,
            3.072867,
            [[0.990546, 0.992290], [0.991758, 0.992719]],
        ),
        (
            0.4408,
            51.409865,
            [[0.980205, 0.991163], [0.980205, 0.991163]],
        ),
        (
            0.4180,
            4.483085,
            [[0.989693, 0.991761], [0.990830, 0.992138]],
        ),
        (
            0.4351,
            63.841175,
            [[0.975608, 0.989976], [0.975608, 0.989976]],
        ),
    ],
];

/// Pinned Part 2 scaled `#1367` `FROZEN_EVEN_BUDGET` (`[0.50, 0.45]×`) evens,
/// `[pick][extreme_corner]`.
pub const PINNED_PART2_EVENS: [[BlockCasePin; 4]; 2] = [
    [
        (
            0.4427,
            1.518621,
            [[1.000311, 1.001641], [1.001294, 1.002052]],
        ),
        (
            0.4427,
            8.822185,
            [[0.996929, 0.997425], [0.997068, 0.997468]],
        ),
        (
            0.4427,
            1.394504,
            [[0.999753, 1.001168], [1.000748, 1.001584]],
        ),
        (
            0.4427,
            12.983010,
            [[0.996800, 0.997325], [0.996867, 0.997346]],
        ),
    ],
    [
        (
            0.4146,
            3.057142,
            [[0.999567, 1.000200], [1.000007, 1.000356]],
        ),
        (
            0.4146,
            51.349629,
            [[0.997398, 0.998505], [0.997398, 0.998505]],
        ),
        (
            0.4146,
            4.461337,
            [[0.999284, 0.999866], [0.999604, 0.999972]],
        ),
        (
            0.4146,
            63.769086,
            [[0.996696, 0.998326], [0.996696, 0.998326]],
        ),
    ],
];

fn assert_mat_close(got: [[f64; 2]; 2], want: [[f64; 2]; 2], tol: f64, tag: &str) {
    for (gr, wr) in got.iter().zip(&want) {
        for (x, y) in gr.iter().zip(wr) {
            assert!((x - y).abs() < tol, "{tag}: got {got:?} != want {want:?}");
        }
    }
}

fn assert_case_close(got: &BlockCaseMetrics, want: BlockCasePin, tag: &str) {
    assert!(got.functional, "{tag}: expected functional");
    assert!(
        (got.used - want.0).abs() < 2e-4,
        "{tag} used {} != {}",
        got.used,
        want.0
    );
    assert!(
        (got.kept_pt - want.1).abs() < 2e-5,
        "{tag} kept_pt {} != {}",
        got.kept_pt,
        want.1
    );
    assert_mat_close(got.g_rel, want.2, 2e-6, tag);
}

/// Assert a Part 1 [`CornerMarginRow`] matches its pinned live `ngspice 45.2` values.
pub fn assert_part1_row(row: &CornerMarginRow) {
    let (p, ci) = (row.pick, row.corner_idx);
    let tag = format!(
        "part1 p={p} ci={ci} ({} {})",
        row.cond.corner, row.cond.temp
    );
    assert!(row.nom_functional, "{tag}: nominal cell_steady failed");
    let [u, c2, cn2] = PINNED_PART1_NOM_COSTS[p][ci];
    assert!((row.nom_used - u).abs() < 2e-4, "{tag} nom_used");
    assert!(
        (100.0 * row.two_deg_cost - c2).abs() < 5e-6,
        "{tag} two_deg_cost"
    );
    assert!(
        (100.0 * row.neg_two_deg_cost - cn2).abs() < 5e-6,
        "{tag} neg_two_deg_cost"
    );
    let want_set = PINNED_CORNER_SETS[p][ci];
    for (g, w) in row.set.iter().zip(&want_set) {
        assert_eq!(g.0, w.0, "{tag} harmonic");
        assert!(
            (g.1 - w.1).abs() < 1e-9,
            "{tag} k{} phase {} != {}",
            g.0,
            g.1,
            w.1
        );
        assert!(
            (g.2 - w.2).abs() < 1e-9,
            "{tag} k{} amp {} != {}",
            g.0,
            g.2,
            w.2
        );
    }
    let (jscr, jsp, jcon, jcp) = PINNED_PART1_JOINT[p][ci];
    assert_eq!(row.joint_screen_pat, jsp, "{tag} joint_screen_pat");
    assert!(
        (row.joint_screen_x - jscr).abs() < 2e-4,
        "{tag} joint_screen_x"
    );
    assert_eq!(row.joint_confirm_pat, jcp, "{tag} joint_confirm_pat");
    assert!(
        (row.joint_confirm_x - jcon).abs() < 2e-4,
        "{tag} joint_confirm_x"
    );
    let (eph, escr, ec3200) = PINNED_PART1_EVENS[p][ci];
    assert_eq!(row.even_worst_ph, eph, "{tag} even_worst_ph");
    assert!(
        (row.even_screen_x - escr).abs() < 2e-4,
        "{tag} even_screen_x"
    );
    assert!((row.even_cost_x - ec3200).abs() < 2e-4, "{tag} even_cost_x");
}

/// Assert a Part 2 [`CornerBlockRow`] matches its pinned live `ngspice 45.2` values.
pub fn assert_part2_row(row: &CornerBlockRow) {
    let (p, ci) = (row.pick, row.corner_idx);
    let tag = format!(
        "part2 p={p} ci={ci} ({} {})",
        row.cond.corner, row.cond.temp
    );
    assert!(
        row.corner_set_differs,
        "{tag}: expected corner set to differ from TT"
    );
    assert!(row.nominal.functional, "{tag}: nominal block failed");
    let [u0, d0, k0] = PINNED_PART2_NOM[p][ci];
    assert!((row.nominal.used - u0).abs() < 2e-4, "{tag} nom used");
    assert!((row.nominal.del_j - d0).abs() / d0 < 1e-6, "{tag} nom del0");
    assert!((row.nominal.kept_pt - k0).abs() < 2e-5, "{tag} nom kept0");
    assert_mat_close(
        row.nominal.g_rel,
        [[1.0; 2]; 2],
        1e-12,
        &format!("{tag} nom G"),
    );
    assert_case_close(
        &row.joint_tt,
        PINNED_PART2_JTT[p][ci],
        &format!("{tag} jTT"),
    );
    assert_case_close(
        &row.joint_corner,
        PINNED_PART2_JCOR[p][ci],
        &format!("{tag} jCor"),
    );
    assert_case_close(
        &row.evens,
        PINNED_PART2_EVENS[p][ci],
        &format!("{tag} evens"),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank_anchor as ba;
    use crate::bank_corner_block::sets_differ;
    use crate::bank_margins as ms;
    use crate::steady_margins as sm;

    #[test]
    fn part1_and_part2_pinned_physics_invariants() {
        let tt_sets = [ms::SRAM_070.set, ms::SRAM_060.set];
        for p in 0..2 {
            let tt_cost = sm::COST[p];
            for ci in 0..4 {
                assert!(sets_differ(&PINNED_CORNER_SETS[p][ci], &tt_sets[p]));
                let [u, c2, cn2] = PINNED_PART1_NOM_COSTS[p][ci];
                assert!(u < 0.1 && c2 > 0.0 && (c2 - cn2).abs() / c2 < 0.03);
                // Cold (-40 C: ci 0, 2) lowers 2 deg cost vs TT; hot (125 C: ci 1, 3) raises it.
                if ci == 0 || ci == 2 {
                    assert!(c2 < tt_cost);
                    assert_eq!(PINNED_PART1_JOINT[p][ci].3, (3, 9));
                } else {
                    assert!(c2 > tt_cost);
                    assert_eq!(PINNED_PART1_JOINT[p][ci].3, (5, 10));
                    // Hot 125 C shrinks k3 amplitude margin sharply vs TT.
                    assert!(PINNED_CORNER_SETS[p][ci][0].2 < 0.5 * tt_sets[p][0].2);
                }
                assert!(PINNED_PART1_JOINT[p][ci].2 < 1.0);
                // All Part 2 runs stay functional and inside #142's 5% G drop ceiling.
                assert!(PINNED_PART2_NOM[p][ci][0] < 0.5);
                for g in [
                    PINNED_PART2_JTT[p][ci].2,
                    PINNED_PART2_JCOR[p][ci].2,
                    PINNED_PART2_EVENS[p][ci].2,
                ] {
                    for r in g {
                        for v in r {
                            assert!(v >= 0.975, "p={p} ci={ci} G={v}");
                        }
                    }
                }
            }
            // 1 MHz 125 C single-cell evens exceed 1.0x own 2 deg cost yet block G_rel >= 0.9966.
            if p == 1 {
                assert!(PINNED_PART1_EVENS[1][1].2 > 1.0 && PINNED_PART1_EVENS[1][3].2 > 1.0);
                assert!(PINNED_PART1_EVENS[1][0].2 > ba::FROZEN_EVEN_BUDGET[1]);
                assert!(PINNED_PART2_EVENS[1][3].2[0][0] >= 0.9966);
            }
        }
    }
}
