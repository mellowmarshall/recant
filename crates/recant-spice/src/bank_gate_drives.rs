//! Issue #514's figures on the picks' own cell bench and the 8-phase
//! block, in points of `D` (the trapezoid's power-clock delivered energy
//! per op, `122.03 aJ` at `10 MHz`, `89.50 aJ` at `1 MHz`); index 0 is
//! `10 MHz` (`SRAM 0.70 V`), 1 is `1 MHz` (`SRAM 0.60 V`).
//!
//! **Steady cycles** (the review's finding, [`crate::bank_steady`]): the
//! bench's old window ends with the run, whose last cycle holds an
//! off-period helper clamp on the bank's wave. The `OLD_*` figures are
//! that window's (the end effect inside); the `STEADY_*` figures are the
//! steady window's. Each is asserted by the replays of `tests/bank_step.rs`,
//! `tests/bank_steady.rs` and `tests/bank_end_effect.rs`.

use crate::bank_step::Step;

/// The converged step of the old window's study (`tests/bank_step.rs`),
/// kept by the steady study (`tests/bank_steady.rs`).
pub const STEP: Step = Step::trap(3200);

/// The steps of [`OLD_STEP_SERIES`], steps per tick.
pub const SERIES_STEPS: [u32; 5] = [400, 800, 1600, 3200, 6400];

/// The old window's nominal bank extra loss over the trapezoid (both at
/// `tick / N`) at [`SERIES_STEPS`], points of `D` (the end effect inside).
pub const OLD_STEP_SERIES: [[f64; 5]; 2] = [
    [1.2331, 1.2002, 1.1859, 1.1797, 1.1770],
    [1.1496, 1.1096, 1.0908, 1.0820, 1.0782],
];

/// #510's figures (`tick/400`, the old window) that the old window's step
/// study reproduces (`tests/bank_step.rs`): name, `10 MHz`, `1 MHz`, points.
/// The first is nominal over the stored trapezoid (`ramp / 40`).
pub const KEPT_510: [(&str, f64, f64); 3] = [
    (
        "nominal over the stored trapezoid (ramp/40)",
        1.2331,
        1.1491,
    ),
    ("trapezoid gate drives alone", -1.1720, -1.0558),
    ("trapezoid rail alone", -0.0278, -0.0393),
];

/// The old window's figures at `tick/6400` (points) and the coarsest step
/// that meets the rule: name, step, `10 MHz`, `1 MHz`.
pub const OLD_CONVERGED: [(&str, u32, f64, f64); 4] = [
    ("nominal over the trapezoid", 3200, 1.1770, 1.0782),
    ("nominal net", 3200, 1.8817, 5.4935),
    ("trapezoid gate drives alone", 3200, -1.1412, -1.0255),
    ("trapezoid net", 400, 0.7046, 4.4153),
];

/// The old window's nets of the four decks at [`STEP`], points of `D`:
/// (a) rails and gate drives on the bank, (b) rails on the bank and gate
/// drives on the trapezoid, (c) the reverse, (d) both on the trapezoid.
pub const OLD_FOUR: [[f64; 4]; 2] = [
    [1.8845, 0.7414, 1.8523, 0.7047],
    [5.4974, 4.4699, 5.4529, 4.4153],
];

/// The terms of four nets `[a, b, c, d]`: the rail `b − d`, the gate
/// drives `c − d`, both `a − d`, the interaction `a − b − c + d`.
pub fn terms(n: [f64; 4]) -> [f64; 4] {
    let [a, b, c, d] = n;
    [b - d, c - d, a - d, a - b - c + d]
}

/// [`terms`] of [`OLD_FOUR`] as the test printed them (from the unrounded
/// nets), points of `D`.
pub const OLD_TERMS: [[f64; 4]; 2] = [
    [0.0367, 1.1476, 1.1797, -0.0046],
    [0.0546, 1.0376, 1.0820, -0.0101],
];

/// The old window's real `č`, per op (the cell and one gate's share of the
/// ring), points of `D`: `[trapezoid, bank]`; and the bank's extra loss over
/// the trapezoid split into `[cell, generator]`.
pub const OLD_REAL: [([f64; 2], [f64; 2]); 2] = [
    ([2.3197, 2.4457], [0.0167, 0.1092]),
    ([6.2627, 6.4188], [-0.0033, 0.1594]),
];

/// The 8-phase block at `1 MHz` (`ramp/40`), kept energy on the 8 rails
/// against the nominal block, points of `D`, per pattern (seeds 1, 2, 3,
/// `Random`): the gate drives on the trapezoid's wave (b − a), the
/// trapezoid block (d − a), the rails on the trapezoid with the gate drives
/// on the bank (c − a).
pub const BLOCK: [[f64; 4]; 3] = [
    [0.0120, 0.0119, 0.0111, 0.0108],
    [0.0831, 0.0840, 0.0828, 0.0815],
    [-0.0282, -0.0274, -0.0278, -0.0288],
];

/// #142's block `G` (`Random`, ideal traps; `[Each, Shared]` × `[low,
/// high]`): nominal, and with the gate drives on the trapezoid's wave (`η`
/// from its own coupled deck).
pub const BLOCK_G: [[[f64; 2]; 2]; 2] = [
    [[0.9664, 0.9765], [0.9630, 0.9655]],
    [[0.9647, 0.9751], [0.9612, 0.9637]],
];

/// The block's step (`1 MHz`, `Random`): the kept energy's move from
/// `ramp/40` to `ramp/80` on the bank and on the trapezoid, and the bank's
/// extra kept over the trapezoid at `ramp/40` and `ramp/80`, points of `D`.
pub const BLOCK_HALF: ([f64; 2], [f64; 2]) = ([-0.1984, -0.2377], [-0.0815, -0.0422]);

/// The rule of the run notes on [`BLOCK`]: whether the gate drives carry
/// the block's extra loss (`Some(true)`), do not (`Some(false)`), or
/// neither (`None`, mixed), with the floor `floor` (points).
pub fn carries(block: &[[f64; 4]; 3], floor: f64) -> Option<bool> {
    let (gates, trap) = (block[0], block[1]);
    if (0..4).all(|k| gates[k] <= -floor && gates[k] <= 0.5 * trap[k]) {
        Some(true)
    } else if gates.iter().all(|g| g.abs() < floor) {
        Some(false)
    } else {
        None
    }
}

/// The steady study's steps per pick: both reach `tick/6400` by the rule.
/// At `10 MHz` `tick/6400` deck (d) (the trapezoid) stops in ngspice
/// ("timestep too small", a stored failure row); decks a, b and c ran, and
/// (d) is taken from `tick/3200` ([`STEADY_BORROWED`]): it is `0.70471`
/// points at every step from `tick/400` to `tick/3200` (asserted).
pub const STEADY_STEPS: [&[u32]; 2] =
    [&[400, 800, 1600, 3200, 6400], &[400, 800, 1600, 3200, 6400]];

/// The steps whose deck (d) is the step before's, per pick.
pub const STEADY_BORROWED: [&[u32]; 2] = [&[6400], &[]];

/// The steady window's nets `[a, b, c, d]` per step of [`STEADY_STEPS`],
/// points of `D`.
pub const STEADY_NETS: [&[[f64; 4]]; 2] = [
    &[
        [0.7910, 0.7658, 0.7628, 0.7047],
        [0.7573, 0.7499, 0.7264, 0.7047],
        [0.7427, 0.7436, 0.7106, 0.7047],
        [0.7363, 0.7414, 0.7038, 0.7047],
        [0.7334, 0.7405, 0.7008, 0.7047],
    ],
    &[
        [4.4941, 4.5092, 4.4545, 4.4153],
        [4.4534, 4.4856, 4.4109, 4.4153],
        [4.4342, 4.4747, 4.3902, 4.4153],
        [4.4253, 4.4699, 4.3805, 4.4153],
        [4.4213, 4.4679, 4.3761, 4.4153],
    ],
];

/// The gate drives' term (c − d) at `tick/3200` by part, points of `D`:
/// the rails' net, T-gate NMOS, T-gate PMOS, clamp NMOS.
pub const STEADY_GATE_PARTS: [[f64; 4]; 2] = [
    [-0.0027, 0.0004, -0.0021, 0.0005],
    [-0.0373, -0.0001, -0.0357, -0.0012],
];

/// Within the 4-decimal rounding of a pinned figure (points).
fn near(got: f64, want: f64) -> bool {
    (got - want).abs() <= 5.1e-5
}

/// R3/R4: the steady study's steps and nets `[a, b, c, d]` (fractions of
/// `D`) at pick `pick`, the steps whose (d) is borrowed, and the gate
/// drives' parts at `tick/3200`, against the pinned figures.
pub fn check_steady(
    pick: usize,
    (steps, per): (&[u32], &[[f64; 4]]),
    (borrowed, parts): (&[u32], [f64; 4]),
) -> Result<(), String> {
    if steps != STEADY_STEPS[pick] || borrowed != STEADY_BORROWED[pick] {
        return Err(format!("steps {steps:?}, borrowed {borrowed:?}"));
    }
    for (x, w) in per.iter().zip(STEADY_NETS[pick]) {
        if !(0..4).all(|k| near(100.0 * x[k], w[k])) {
            return Err(format!("nets {x:?} against {w:?}"));
        }
    }
    if !(0..4).all(|k| near(100.0 * parts[k], STEADY_GATE_PARTS[pick][k])) {
        return Err(format!("gate parts {parts:?}"));
    }
    Ok(())
}

/// The old window against the steady one at [`STEP`], deck (a), points of
/// `D`: old window, its op 1 (steady), its op 2 (the run's end), the steady
/// window, the `č` sources' net in the old op 2 and in a steady op 2.
pub const OLD_PARTS: [[f64; 6]; 2] = [
    [1.8845, 0.7363, 3.0326, 0.7363, 2.3355, 0.0094],
    [5.4974, 4.4253, 6.5694, 4.4253, 2.2172, 0.0432],
];

/// R2: the old window's two ops against the steady window at [`STEP`].
pub fn check_old_parts(
    pick: usize,
    old: &[crate::bank_steady::Cycles],
    steady: &[crate::bank_steady::Cycles],
    d: f64,
) -> Result<(), String> {
    let (o, s) = (&old[0], &steady[0]);
    let got = [
        o.window().net(),
        o.per[2].net(),
        o.per[3].net(),
        s.window().net(),
        o.per[3].sources[2],
        s.per[3].sources[2],
    ]
    .map(|x| 100.0 * x / d);
    match (0..6).all(|k| near(got[k], OLD_PARTS[pick][k])) {
        true => Ok(()),
        false => Err(format!("{got:?}")),
    }
}

/// The real `č` on steady cycles at [`STEP`], points of `D` (helpers in
/// `%` of `Vdd`): the cell on the trapezoid and on the bank, one gate's
/// generator share (`SHARE = 10`) on each, the helpers' worst deviation on
/// each; and the ideal-`č` bank extra loss (a − d) beside it.
pub const STEADY_REAL: [([f64; 6], f64); 2] = [
    ([0.7038, 0.7354, 1.6159, 1.7251, 1.82, 2.14], 0.0316),
    ([4.4152, 4.4269, 1.8475, 2.0069, 0.80, 1.13], 0.0100),
];

/// R5: the real `č` on steady cycles.
pub fn check_real(
    pick: usize,
    r: &[crate::bank_clampgen_bench::Real],
    ideal_extra: f64,
    d: f64,
) -> Result<(), String> {
    let pt = |x: f64| 100.0 * x / d;
    let cell = |x: &crate::bank_clampgen_bench::Real| pt(x.split.devices() + x.split.loads);
    let (w, ideal) = STEADY_REAL[pick];
    let got = [
        cell(&r[0]),
        cell(&r[1]),
        pt(r[0].generator()),
        pt(r[1].generator()),
    ];
    let ok = (0..4).all(|k| near(got[k], w[k]))
        && (0..2).all(|k| (100.0 * r[k].helper_track - w[4 + k]).abs() <= 0.0051)
        && near(100.0 * ideal_extra, ideal)
        && r.iter().all(|x| x.valid() == [true, true]);
    match ok {
        true => Ok(()),
        false => Err(format!("{got:?} {ideal_extra}")),
    }
}

/// R6: the steady block pair (kept on the 8 rails over `D`, `[bank,
/// trapezoid] × [code's window, steady]`) and the [model] `G` of the nominal
/// block on each window.
pub fn check_block_steady(kept: [[f64; 2]; 2], g: [[[f64; 2]; 2]; 2]) -> Result<(), String> {
    let k_ok = (0..2).all(|w| (0..2).all(|x| near(100.0 * kept[w][x], BLOCK_STEADY[w][x])));
    let g_ok = (0..2).all(|x| {
        g[x].iter()
            .flatten()
            .zip(BLOCK_G[0].iter().flatten())
            .all(|(a, b)| (a - b).abs() <= 5.1e-5)
    });
    match k_ok && g_ok {
        true => Ok(()),
        false => Err(format!("{kept:?} {g:?}")),
    }
}

/// The steady block pair (`1 MHz`, `Random`, `ramp/40`): the 8 rails' kept
/// energy over `D`, points, `[bank, trapezoid] × [code's window, steady]`.
pub const BLOCK_STEADY: [[f64; 2]; 2] = [[4.4777, 4.4777], [4.5593, 4.5593]];

/// The share of the extra loss `both` that `part` carries.
pub fn share(part: f64, both: f64) -> f64 {
    part / both
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_old_window_series_converges_at_the_kept_step_about_first_order() {
        for s in OLD_STEP_SERIES {
            let fs: Vec<(u32, f64)> = SERIES_STEPS
                .iter()
                .copied()
                .zip(s.map(|x| x / 100.0))
                .collect();
            assert_eq!(
                crate::bank_step::converged_at(&fs, crate::bank_step::MOVE),
                Some(STEP.per_tick)
            );
            // each halving moves it less, by a factor 2.1–2.6 (order 1.1–1.4)
            for w in s.windows(3) {
                let p = crate::bank_step::order(w[0], w[1], w[2]).unwrap();
                assert!((1.0..1.5).contains(&p), "{s:?}: {p}");
                assert!(w[1] < w[0]);
            }
        }
        // the moves from tick/400: 0.0561 / 0.0714 points
        assert!((OLD_STEP_SERIES[0][0] - OLD_STEP_SERIES[0][4] - 0.0561).abs() < 1e-9);
        assert!((OLD_STEP_SERIES[1][0] - OLD_STEP_SERIES[1][4] - 0.0714).abs() < 1e-9);
        assert_eq!(STEP, Step::trap(3200));
    }

    #[test]
    fn the_old_window_puts_its_end_effect_in_the_gate_drive_term() {
        for (n, t) in OLD_FOUR.iter().zip(OLD_TERMS) {
            let got = terms(*n);
            // from 4-decimal nets: within the rounding
            for (g, w) in got.iter().zip(t) {
                assert!((g - w).abs() <= 2.5e-4, "{got:?} {t:?}");
            }
            // both = the extra loss of the bank (a − d); the column in the
            // step series at the kept step
            let rail = share(t[0], t[2]);
            let gates = share(t[1], t[2]);
            assert!(rail > 0.0 && rail < 0.06, "{rail}");
            assert!(gates > 0.95, "{gates}");
            assert!(t[3].abs() < 0.01 * t[2]);
        }
        assert_eq!(OLD_TERMS[0][2], OLD_STEP_SERIES[0][3]);
        assert_eq!(OLD_TERMS[1][2], OLD_STEP_SERIES[1][3]);
        assert_eq!(terms([4.0, 3.0, 2.0, 1.0]), [2.0, 1.0, 3.0, 0.0]);
    }

    #[test]
    fn the_block_gate_drives_move_its_kept_energy_below_the_floor() {
        let floor = 100.0 * crate::bank_block_control::FLOOR;
        assert_eq!(carries(&BLOCK, floor), Some(false));
        // the rule's other two verdicts
        let mut carry = BLOCK;
        carry[0] = [-0.06; 4];
        carry[1] = [-0.1; 4];
        assert_eq!(carries(&carry, floor), Some(true));
        carry[0][2] = 0.01;
        assert_eq!(carries(&carry, floor), None);
        // the trapezoid block keeps more than the bank's on every pattern
        assert!(BLOCK[1].iter().all(|x| *x > 0.08));
        // G falls by under 0.002 at every end with the gate drives moved
        for (nominal, moved) in BLOCK_G[0].iter().flatten().zip(BLOCK_G[1].iter().flatten()) {
            let fall = nominal - moved;
            assert!(fall > 0.001 && fall < 0.002, "{fall}");
        }
        // the half step: Random's ramp/40 extra is BLOCK's (d − a), and the
        // extra moves by the bank's kept move less the trapezoid's
        let (moved, extra) = BLOCK_HALF;
        assert_eq!(extra[0], -BLOCK[1][3]);
        assert!((extra[1] - extra[0] - (moved[0] - moved[1])).abs() <= 1e-4);
    }

    #[test]
    fn the_old_window_real_clamp_against_the_old_ideal_figure() {
        for ((per_op, split), t) in OLD_REAL.iter().zip(OLD_TERMS) {
            let extra = per_op[1] - per_op[0];
            // the cell and the generator add up to it (4-decimal rounding)
            assert!(
                (split[0] + split[1] - extra).abs() <= 2e-4,
                "{extra} {split:?}"
            );
            // at most 15 % of the ideal-č extra loss, and above 0
            assert!(extra > 0.0 && extra < 0.15 * t[2], "{extra}");
            // most of it is the generator's
            assert!(split[1] > 0.85 * extra);
        }
    }

    /// The steady terms (points) of `STEADY_NETS[pick]`, per step.
    fn steady_terms(pick: usize) -> Vec<[f64; 4]> {
        STEADY_NETS[pick].iter().map(|n| terms(*n)).collect()
    }

    #[test]
    fn on_steady_cycles_the_rails_term_exceeds_the_small_extra_loss() {
        for pick in 0..2 {
            let t = steady_terms(pick);
            let last = t[t.len() - 1];
            // the bank's extra loss over the trapezoid: above 0, under 0.05
            assert!(last[2] > 0.0 && last[2] < 0.05, "{last:?}");
            // the rail's term exceeds all of it; the gate drives' term is at
            // most +0.001 points (it lowers the loss at 1 MHz)
            assert!(last[0] >= last[2] && last[1] <= 0.001, "{last:?}");
            assert!(last[3].abs() < 0.01, "{last:?}");
            // the trapezoid does not move with the step
            assert!(
                STEADY_NETS[pick]
                    .iter()
                    .all(|n| n[3] == STEADY_NETS[pick][0][3])
            );
            assert_eq!(STEADY_STEPS[pick].len(), STEADY_NETS[pick].len());
        }
        // 1 MHz: every term converges at tick/3200 under the rule
        let conv = |pick: usize, i: usize| {
            let fs: Vec<(u32, f64)> = STEADY_STEPS[pick]
                .iter()
                .zip(steady_terms(pick))
                .map(|(n, t)| (*n, t[i] / 100.0))
                .collect();
            crate::bank_step::converged_at(&fs, crate::bank_step::MOVE)
        };
        assert!((0..4).all(|i| conv(1, i) == Some(3200)));
        // 10 MHz (deck d at tick/6400 from tick/3200): the rail and the
        // interaction converge at tick/1600, the gate drives and both at
        // tick/3200
        assert_eq!(
            (0..4).map(|i| conv(0, i)).collect::<Vec<_>>(),
            [Some(1600), Some(3200), Some(3200), Some(1600)]
        );
        // Richardson from tick/800–3200 predicted tick/6400's "both" within
        // 0.0005 points
        let t = steady_terms(0);
        let p = crate::bank_step::order(t[1][2], t[2][2], t[3][2]).unwrap();
        let next = t[3][2] - (t[2][2] - t[3][2]) / 2f64.powf(p);
        assert!(
            (1.0..1.4).contains(&p) && (next - t[4][2]).abs() < 5e-4,
            "{p} {next}"
        );
        // the 1 MHz gate drives' term is the T-gate PMOS's: the rails deliver
        // less, the clamp and the T-gate NMOS barely move
        let g = STEADY_GATE_PARTS[1];
        let t1 = steady_terms(1);
        assert!(g[2] < -0.03 && g[1].abs() < 0.001 && g[3].abs() < 0.002 && g[0] < -0.03);
        // the devices make the term with the loads' +0.0022 points
        assert!((g[1] + g[2] + g[3] - t1[3][1]).abs() < 0.0025, "{g:?}");
    }

    #[test]
    fn the_old_window_is_a_steady_op_and_the_runs_end_op() {
        for pick in 0..2 {
            let [window, op1, op2, steady, c_old, c_steady] = OLD_PARTS[pick];
            assert!((window - 0.5 * (op1 + op2)).abs() <= 1e-4);
            assert_eq!(op1, steady);
            // the end op's excess is the helper clamps' end step (98–99 %)
            let r = (op2 - op1) / (c_old - c_steady);
            assert!(r > 0.95 && r < 1.0, "{r}");
            assert_eq!(window, OLD_FOUR[pick][0]);
            let n = STEADY_NETS[pick];
            assert_eq!(steady, n[3][0]);
        }
    }

    #[test]
    fn a_real_clamp_on_steady_cycles_matches_the_ideal_cell_figure() {
        for (pick, (w, ideal)) in STEADY_REAL.iter().enumerate() {
            // the cell's part of the bank's extra loss is the ideal-č bench's
            // within 0.002 points
            assert!((w[1] - w[0] - ideal).abs() <= 0.002, "{w:?}");
            assert!((ideal - terms(STEADY_NETS[pick][3])[2]).abs() <= 1e-4);
            // every helper tracks within 3 % of Vdd (limit 10 %)
            assert!(w[4] < 3.0 && w[5] < 3.0);
            // one gate's share scales as 1 / SHARE with the ring held: at
            // SHARE = 1 it is ten times the SHARE = 10 figure
            let share_of = |share: f64| (w[3] - w[2]) * crate::lal2_clampgen::SHARE as f64 / share;
            assert!((share_of(1.0) - 10.0 * (w[3] - w[2])).abs() < 1e-12 && share_of(100.0) < 0.02);
        }
    }

    #[test]
    fn the_blocks_kept_energy_and_g_do_not_carry_the_end_effect() {
        // the steady window keeps what the code's window keeps, on both waves
        for w in BLOCK_STEADY {
            assert_eq!(w[0], w[1]);
        }
        // and its bank − trapezoid is the code's −0.0815 points on Random
        // (two 4-decimal figures: within 1.5e-4)
        let d = BLOCK_STEADY[0][1] - BLOCK_STEADY[1][1];
        assert!((d + BLOCK[1][3]).abs() <= 1.5e-4, "{d}");
        assert_eq!(BLOCK_STEADY[0][0], 4.4777);
    }

    /// Every pinned constant of this module flattened, by name.
    fn pinned() -> Vec<(&'static str, Vec<f64>)> {
        let f2 = |x: &[[f64; 2]]| x.iter().flatten().copied().collect::<Vec<_>>();
        let f4 = |x: &[[f64; 4]]| x.iter().flatten().copied().collect::<Vec<_>>();
        let mut end = Vec::new();
        for b in crate::bank_end_effect::END {
            end.extend(b.iter().flatten().copied());
        }
        let mut nets = Vec::new();
        for n in STEADY_NETS {
            nets.extend(f4(n));
        }
        vec![
            (
                "OLD_STEP_SERIES",
                OLD_STEP_SERIES.iter().flatten().copied().collect(),
            ),
            ("OLD_FOUR", f4(&OLD_FOUR)),
            ("OLD_TERMS", f4(&OLD_TERMS)),
            (
                "OLD_REAL",
                OLD_REAL
                    .iter()
                    .flat_map(|(a, b)| a.iter().chain(b).copied())
                    .collect(),
            ),
            ("BLOCK", f4(&BLOCK)),
            ("BLOCK_G", BLOCK_G.iter().flat_map(|g| f2(g)).collect()),
            (
                "BLOCK_HALF",
                BLOCK_HALF.0.iter().chain(&BLOCK_HALF.1).copied().collect(),
            ),
            ("STEADY_NETS", nets),
            ("STEADY_GATE_PARTS", f4(&STEADY_GATE_PARTS)),
            ("OLD_PARTS", OLD_PARTS.iter().flatten().copied().collect()),
            (
                "STEADY_REAL",
                STEADY_REAL
                    .iter()
                    .flat_map(|(a, b)| a.iter().copied().chain([*b]))
                    .collect(),
            ),
            ("END", end),
            ("BLOCK_STEADY", f2(&BLOCK_STEADY)),
            (
                "KEPT_510",
                KEPT_510.iter().flat_map(|k| [k.1, k.2]).collect(),
            ),
            (
                "OLD_CONVERGED",
                OLD_CONVERGED
                    .iter()
                    .flat_map(|k| [k.1 as f64, k.2, k.3])
                    .collect(),
            ),
            (
                "STEADY_STEPS",
                STEADY_STEPS
                    .iter()
                    .flat_map(|x| x.iter().map(|n| *n as f64))
                    .collect(),
            ),
            (
                "STEADY_BORROWED",
                STEADY_BORROWED
                    .iter()
                    .flat_map(|x| x.iter().map(|n| *n as f64))
                    .collect(),
            ),
        ]
    }

    #[test]
    fn every_pinned_figure_is_guarded_in_tier_1() {
        // the sum and the index-weighted sum of each constant (to 1e-6 /
        // 1e-5): a change of any one pinned value by 1e-4 or more moves them
        let mut off = Vec::new();
        // every guard has its constant, and every constant its guard
        let names: Vec<&str> = pinned().iter().map(|p| p.0).collect();
        assert_eq!(names.len(), GUARD.len());
        assert!(GUARD.iter().all(|g| names.contains(&g.0)));
        for (name, v) in pinned() {
            let sum: f64 = v.iter().sum();
            let weighted: f64 = v.iter().enumerate().map(|(i, x)| (i + 1) as f64 * x).sum();
            let want = GUARD.iter().find(|g| g.0 == name).expect(name);
            if (sum - want.1).abs() >= 1e-9
                || (weighted - want.2).abs() >= 1e-8
                || v.len() != want.3
            {
                off.push(format!(
                    "(\"{name}\", {sum:.6}, {weighted:.6}, {}),",
                    v.len()
                ));
            }
        }
        assert!(off.is_empty(), "{}", off.join("\n"));
    }

    /// The guard of [`every_pinned_figure_is_guarded_in_tier_1`]: name, sum,
    /// index-weighted sum, count.
    const GUARD: [(&str, f64, f64, usize); 17] = [
        ("OLD_STEP_SERIES", 11.486100, 61.706200, 10),
        ("OLD_FOUR", 25.018400, 139.542100, 8),
        ("OLD_TERMS", 4.523500, 19.844400, 8),
        ("OLD_REAL", 17.728900, 78.776400, 8),
        ("BLOCK", 0.265000, 1.084200, 12),
        ("BLOCK_G", 7.736100, 34.782500, 8),
        ("BLOCK_HALF", -0.559800, -1.087100, 4),
        ("STEADY_NETS", 103.354100, 2855.650200, 40),
        ("STEADY_GATE_PARTS", -0.078200, -0.452800, 8),
        ("OLD_PARTS", 31.912400, 229.303400, 12),
        ("STEADY_REAL", 23.408300, 176.228500, 14),
        ("END", 318.908200, 33597.165900, 130),
        ("BLOCK_STEADY", 18.074000, 45.348200, 4),
        ("KEPT_510", 0.087300, -4.582700, 6),
        ("OLD_CONVERGED", 10012.583600, 42490.333200, 12),
        ("STEADY_STEPS", 24800.0, 165200.0, 10),
        ("STEADY_BORROWED", 6400.0, 6400.0, 1),
    ];
}
